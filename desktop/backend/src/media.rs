//! A narrow bridge to libmpv. Each URL identifies exactly one resource
//! registered by the backend. The player cannot supply an upstream URL.
use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::sync_channel;
use std::sync::{OnceLock, Weak};
use std::thread;
use url::Url;

const RELAY_WORKERS: usize = 12;

#[derive(Default)]
pub(super) struct Relay(Mutex<Option<Arc<Server>>>);
struct Server {
    addr: String,
    files: Mutex<HashMap<String, (Instant, File)>>,
}
#[derive(Clone)]
enum File {
    Static(Arc<String>),
    Backup(Arc<BackupTrack>),
    Torrent(Weak<OnceLock<movie::Torrent>>),
    Episode(Arc<podcasts::Track>),
    Remote {
        url: String,
        referer: String,
        playlist: bool,
        movie: Option<Weak<MovieLinks>>,
    },
}
/// A catalogue URL (including any signed query) and all nested playlist
/// resources live only for this playback. The relay never owns the session.
#[derive(Default)]
pub(super) struct MovieLinks {
    server: OnceLock<Weak<Server>>,
    bytes: std::sync::atomic::AtomicUsize,
}
impl Drop for MovieLinks {
    fn drop(&mut self) {
        if let Some(server) = self.server.get().and_then(Weak::upgrade) {
            server.files.lock().unwrap().retain(|_, (_, f)| {
                !matches!(f, File::Remote { movie: Some(owner), .. } if owner.strong_count() == 0)
            });
        }
    }
}

// An API listing doesn't guarantee the media URL works. Try encodings on
// the first request only. Later byte ranges must refer to the same file.
struct BackupTrack {
    urls: Vec<String>,
    selected: Mutex<Option<usize>>,
}
impl BackupTrack {
    fn new<'a>(candidates: impl Iterator<Item = &'a str>) -> Result<Self> {
        let mut urls = Vec::new();
        for url in candidates {
            if !urls.iter().any(|u| u == url) {
                net::validate(url)?;
                urls.push(url.to_owned());
                if urls.len() == 3 {
                    break;
                }
            }
        }
        ensure!(!urls.is_empty(), "Missing backup track.");
        Ok(Self {
            urls,
            selected: Mutex::default(),
        })
    }

    fn open<T>(&self, mut fetch: impl FnMut(&str) -> Result<T>) -> Result<T> {
        let mut selected = self.selected.lock().unwrap();
        if let Some(index) = *selected {
            drop(selected);
            return fetch(&self.urls[index]);
        }
        for (index, url) in self.urls.iter().enumerate() {
            if let Ok(response) = fetch(url) {
                *selected = Some(index);
                return Ok(response);
            }
        }
        bail!("The backup source did not return a playable track.")
    }
}
impl Relay {
    fn start(&self) -> Result<Arc<Server>> {
        let mut slot = self.0.lock().unwrap();
        if let Some(server) = slot.as_ref() {
            return Ok(server.clone());
        }
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let server = Arc::new(Server {
            addr: listener.local_addr()?.to_string(),
            files: Default::default(),
        });
        let weak = Arc::downgrade(&server);
        listener.set_nonblocking(true)?;
        // A busy relay queues connections instead of closing them. Keep the
        // queue bounded so pending local requests can't exhaust memory.
        let (send, receive) = sync_channel::<TcpStream>(RELAY_WORKERS);
        let receive = Arc::new(Mutex::new(receive));
        for _ in 0..RELAY_WORKERS {
            let jobs = receive.clone();
            let weak = weak.clone();
            thread::Builder::new()
                .name("mpv-resource".into())
                .spawn(move || {
                    loop {
                        let job = jobs.lock().unwrap().recv();
                        let Ok(mut stream) = job else { break };
                        let Some(server) = weak.upgrade() else { break };
                        if let Ok(request) = request(&mut stream, &server.addr, false) {
                            let _ = server.serve(&mut stream, request);
                        } else {
                            let _ = reject(&mut stream);
                        }
                    }
                })?;
        }
        thread::Builder::new()
            .name("mpv-relay".into())
            .spawn(move || {
                while weak.strong_count() > 0 {
                    let Ok((stream, peer)) = listener.accept() else {
                        thread::sleep(Duration::from_millis(12));
                        continue;
                    };
                    if peer.ip().is_loopback() && send.send(stream).is_err() {
                        break;
                    }
                }
            })?;
        *slot = Some(server.clone());
        Ok(server)
    }
    pub fn register(&self, url: &str, referer: &str, playlist: bool) -> Result<String> {
        self.start()?.remote(url, referer, playlist, None)
    }
    pub fn movie(&self, url: &str, playlist: bool, links: &Arc<MovieLinks>) -> Result<String> {
        let server = self.start()?;
        links.server.get_or_init(|| Arc::downgrade(&server));
        server.remote(url, "", playlist, Some(links))
    }
    pub fn torrent(&self, slot: &Arc<OnceLock<movie::Torrent>>, ext: &str) -> Result<String> {
        self.start()?
            .store(File::Torrent(Arc::downgrade(slot)), ext)
    }
    pub fn backup_track<'a>(&self, urls: impl Iterator<Item = &'a str>) -> Result<String> {
        let track = BackupTrack::new(urls)?;
        self.start()?.store(File::Backup(Arc::new(track)), "media")
    }
    /// A podcast episode's audio. `home` is the feed's own host when the feed
    /// is one you added yourself.
    pub fn episode(&self, url: &str, home: Option<String>) -> Result<String> {
        let track = podcasts::Track::new(url, home);
        self.start()?.store(File::Episode(Arc::new(track)), "audio")
    }
    #[cfg(test)]
    pub fn backup_urls(&self, local: &str) -> Vec<String> {
        let server = self.start().unwrap();
        let files = server.files.lock().unwrap();
        let path = Url::parse(local).unwrap();
        let File::Backup(track) = &files[path.path()].1 else {
            panic!("Expected a backup track")
        };
        track.urls.clone()
    }
    pub fn master(&self, url: &str, referer: &str) -> Result<(String, String)> {
        let server = self.start()?;
        let text = server.rewrite(url, referer, None)?;
        Ok((
            server.store(File::Static(Arc::new(text.clone())), "m3u8")?,
            text,
        ))
    }
}
pub(super) struct Request {
    pub path: String,
    range: String,
    head: bool,
}
pub(super) fn request(stream: &mut TcpStream, addr: &str, oauth: bool) -> Result<Request> {
    let mut buf = [0; 16384];
    let mut used = 0;
    let start = Instant::now();
    // On Windows, accepted sockets inherit the listener's nonblocking mode.
    // The timeouts below only apply to blocking reads and writes.
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    loop {
        let left = Duration::from_secs(3)
            .checked_sub(start.elapsed())
            .ok_or_else(|| anyhow::anyhow!("Request timeout."))?;
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(&mut buf[used..])?;
        ensure!(n > 0, "Incomplete request.");
        used += n;
        let mut headers = [httparse::EMPTY_HEADER; 48];
        let mut req = httparse::Request::new(&mut headers);
        let httparse::Status::Complete(len) = req.parse(&buf[..used])? else {
            continue;
        };
        ensure!(
            len == used && (req.method == Some("GET") || !oauth && req.method == Some("HEAD")),
            "Unsupported request."
        );
        let mut host = false;
        let mut range = String::new();
        for h in req.headers.iter() {
            match h.name.to_ascii_lowercase().as_str() {
                "host" => {
                    ensure!(!host && h.value == addr.as_bytes(), "Bad host.");
                    host = true;
                }
                "origin" | "referer" | "sec-fetch-site" if !oauth => bail!("Browser request."),
                "transfer-encoding" | "content-length" => bail!("Unexpected body."),
                "range" => {
                    let s = std::str::from_utf8(h.value)?;
                    let (a, b) = s
                        .strip_prefix("bytes=")
                        .and_then(|s| s.split_once('-'))
                        .ok_or_else(|| anyhow::anyhow!("Invalid range."))?;
                    ensure!(
                        range.is_empty()
                            && a.parse::<u64>().is_ok()
                            && (b.is_empty() || b.parse::<u64>().is_ok()),
                        "Invalid range."
                    );
                    range = s.into();
                }
                _ => {}
            }
        }
        ensure!(host, "Missing host.");
        return Ok(Request {
            head: req.method == Some("HEAD"),
            path: req.path.unwrap_or_default().into(),
            range,
        });
    }
}
pub(super) fn reject(s: &mut TcpStream) -> std::io::Result<()> {
    s.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
}
const HEADERS: &str = "Connection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'\r\n";
impl Server {
    fn store(&self, file: File, ext: &str) -> Result<String> {
        let key = format!("/{}.{ext}", secret()?);
        let mut files = self.files.lock().unwrap();
        if files.len() >= 32768 {
            files.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(3600));
            ensure!(files.len() < 32768, "Too many media resources.");
        }
        files.insert(key.clone(), (Instant::now(), file));
        Ok(format!("http://{}{key}", self.addr))
    }
    fn remote(
        &self,
        url: &str,
        referer: &str,
        playlist: bool,
        movie: Option<&Arc<MovieLinks>>,
    ) -> Result<String> {
        let u = net::validate(url)?;
        if let Some(links) = movie {
            // A long base URL can otherwise be multiplied by every relative segment.
            let previous = links
                .bytes
                .fetch_add(url.len(), std::sync::atomic::Ordering::Relaxed);
            ensure!(
                previous + url.len() <= 32 * 1024 * 1024,
                "Playlist too large."
            );
        }
        let ext = if playlist {
            "m3u8"
        } else {
            match u.path().rsplit('.').next() {
                Some("vtt") => "vtt",
                Some("mp4" | "m4s") => "mp4",
                Some("aac") => "aac",
                _ => "ts",
            }
        };
        self.store(
            File::Remote {
                url: url.into(),
                referer: referer.into(),
                playlist,
                movie: movie.map(Arc::downgrade),
            },
            ext,
        )
    }
    fn rewrite(&self, url: &str, referer: &str, movie: Option<&Arc<MovieLinks>>) -> Result<String> {
        let (base, text) = net::playlist(url, referer)?;
        self.playlist(&base, &text, referer, movie)
    }
    fn playlist(
        &self,
        base: &Url,
        text: &str,
        referer: &str,
        movie: Option<&Arc<MovieLinks>>,
    ) -> Result<String> {
        ensure!(
            text.trim_start().starts_with("#EXTM3U"),
            "Invalid playlist."
        );
        let mut output = String::new();
        let mut variant = false;
        static URI: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)uri\s*=").unwrap());
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            ensure!(
                i < 16000 && !line.contains(['\r', '\0']),
                "Invalid playlist."
            );
            let local = |s: &str, pl| self.remote(base.join(s)?.as_str(), referer, pl, movie);
            if line.starts_with('#') {
                if line.starts_with("#EXT-X-STREAM-INF:") {
                    variant = true
                }
                if let Some((prefix, rest)) = line.split_once("URI=\"") {
                    let (uri, suffix) = rest
                        .split_once('"')
                        .ok_or_else(|| anyhow::anyhow!("Malformed playlist URL."))?;
                    ensure!(
                        !URI.is_match(suffix) && !URI.is_match(prefix) && !URI.is_match(uri),
                        "Ambiguous playlist."
                    );
                    let pl = line.starts_with("#EXT-X-MEDIA:")
                        || line.starts_with("#EXT-X-I-FRAME-STREAM-INF:");
                    output.push_str(&format!("{prefix}URI=\"{}\"{suffix}", local(uri, pl)?));
                } else {
                    ensure!(!URI.is_match(line), "Malformed playlist URL.");
                    output.push_str(line);
                }
            } else if !line.is_empty() {
                output.push_str(&local(line, variant)?);
                variant = false;
            }
            output.push('\n');
        }
        Ok(output)
    }
    fn serve(&self, s: &mut TcpStream, r: Request) -> Result<()> {
        let file = self
            .files
            .lock()
            .unwrap()
            .get(&r.path)
            // an episode can wait paused for days
            .filter(|(at, f)| {
                matches!(f, File::Episode(_)) || at.elapsed() < Duration::from_secs(6 * 3600)
            })
            .map(|(_, f)| f.clone());
        let Some(file) = file else {
            return Ok(reject(s)?);
        };
        let text = match file {
            File::Static(t) => t,
            File::Torrent(slot) => {
                let Some(slot) = slot.upgrade() else {
                    return Ok(reject(s)?);
                };
                let Some(movie) = slot.get() else {
                    return Ok(reject(s)?);
                };
                return movie.serve(s, &r.range, r.head, HEADERS);
            }
            File::Episode(track) => {
                let response = track.open(&r.range)?;
                return Self::send_media(s, r.head, response);
            }
            File::Backup(track) => {
                let range = if r.range.is_empty() {
                    "bytes=0-"
                } else {
                    &r.range
                };
                let resp = track.open(|url| {
                    let resp = net::get(url, "", Some(range))?;
                    let mime = resp
                        .headers()
                        .get("content-type")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default();
                    ensure!(
                        matches!(resp.status().as_u16(), 200 | 206)
                            && resp.body().content_length() != Some(0)
                            && (mime.starts_with("audio/")
                                || mime.starts_with("video/")
                                || mime.starts_with("application/octet-stream")),
                        "Unexpected media response."
                    );
                    Ok(resp)
                })?;
                return Self::send_media(s, r.head, resp);
            }
            File::Remote {
                url,
                referer,
                playlist,
                movie,
            } => {
                let owner = movie.as_ref().and_then(Weak::upgrade);
                if movie.is_some() && owner.is_none() {
                    return Ok(reject(s)?);
                }
                if playlist {
                    Arc::new(self.rewrite(&url, &referer, owner.as_ref())?)
                } else {
                    drop(owner);
                    let response = net::get(&url, &referer, Some(&r.range))?;
                    return Self::send_media(s, r.head, response);
                }
            }
        };
        write!(
            s,
            "HTTP/1.1 200 OK\r\n{HEADERS}Content-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\n\r\n",
            text.len()
        )?;
        if !r.head {
            s.write_all(text.as_bytes())?
        }
        Ok(())
    }
    fn send_media(
        s: &mut TcpStream,
        head: bool,
        mut resp: ureq::http::Response<ureq::Body>,
    ) -> Result<()> {
        let status = resp.status().as_u16();
        ensure!(matches!(status, 200 | 206), "Unexpected media response.");
        write!(
            s,
            "HTTP/1.1 {status} OK\r\n{HEADERS}Content-Type: application/octet-stream\r\n"
        )?;
        for name in ["content-length", "content-range", "accept-ranges"] {
            if let Some(v) = resp.headers().get(name) {
                write!(s, "{name}: {}\r\n", v.to_str()?)?
            }
        }
        write!(s, "\r\n")?;
        if !head {
            std::io::copy(&mut resp.body_mut().as_reader(), s)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_track_retries_distinct_urls_only_before_first_success() {
        let urls = [
            "https://example.org/first",
            "https://example.org/second",
            "https://example.org/third",
            "https://example.org/fourth",
        ];
        let track = BackupTrack::new(std::iter::once(urls[0]).chain(urls)).unwrap();
        assert_eq!(track.urls, urls[..3]);
        let mut attempts = vec![];
        track
            .open(|url| {
                attempts.push(url.to_string());
                ensure!(url == urls[2], "Unavailable");
                Ok(())
            })
            .unwrap();
        assert_eq!(attempts, urls[..3]);
        assert!(
            track
                .open::<()>(|url| {
                    assert_eq!(url, urls[2]);
                    bail!("A later range failed")
                })
                .is_err()
        );
    }
    #[test]
    fn nonblocking_stream_waits_for_the_rest_of_the_headers() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        // Reproduce Winsock's inherited listener mode on every platform.
        stream.set_nonblocking(true).unwrap();
        write!(client, "GET /test HTTP/1.1\r\nHost: {addr}\r\n").unwrap();
        let finish = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            client.write_all(b"\r\n").unwrap();
        });
        let result = request(&mut stream, &addr.to_string(), false);
        finish.join().unwrap();
        assert_eq!(result.unwrap().path, "/test");
    }

    #[test]
    fn pending_media_requests_are_served_when_workers_free_up() {
        let relay = Relay::default();
        let server = relay.start().unwrap();
        let link = server
            .store(File::Static(Arc::new("#EXTM3U\n".into())), "m3u8")
            .unwrap();
        let url = Url::parse(&link).unwrap();
        let mut sockets = Vec::new();
        for _ in 0..(RELAY_WORKERS * 2 + 1) {
            let mut socket = TcpStream::connect(&server.addr).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(
                socket,
                "GET {} HTTP/1.1\r\nHost: {}\r\n",
                url.path(),
                server.addr
            )
            .unwrap();
            sockets.push(socket);
        }
        // Submit all requests before finishing the first set of headers.
        for s in &mut sockets {
            s.write_all(b"\r\n").unwrap();
        }
        for mut s in sockets {
            let mut response = String::new();
            s.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 200") && response.ends_with("#EXTM3U\n"));
        }
    }

    #[test]
    fn only_registered_resources_and_exact_host() {
        let relay = Relay::default();
        let server = relay.start().unwrap();
        let url = server
            .store(File::Static(Arc::new("#EXTM3U\n".into())), "m3u8")
            .unwrap();
        let u = Url::parse(&url).unwrap();
        assert_eq!(u.host_str(), Some("127.0.0.1"));
        let send = |path: &str, host: &str, extra: &str| {
            let mut s = TcpStream::connect(&server.addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n").unwrap();
            let mut buf = String::new();
            s.read_to_string(&mut buf).unwrap();
            buf
        };
        let res = send(u.path(), &server.addr, "");
        assert!(res.starts_with("HTTP/1.1 200") && res.ends_with("#EXTM3U\n"));
        assert!(send("/api/settings", &server.addr, "").starts_with("HTTP/1.1 404"));
        assert!(send(u.path(), "example.org", "").starts_with("HTTP/1.1 404"));
        assert!(
            send(u.path(), &server.addr, "Origin: https://example.org\r\n")
                .starts_with("HTTP/1.1 404")
        );
        assert!(
            send(u.path(), &server.addr, "Range: bytes=0-4,9-20\r\n").starts_with("HTTP/1.1 404")
        );
    }
    #[test]
    fn closing_a_movie_also_revokes_its_playlist_children() {
        let relay = Relay::default();
        let server = relay.start().unwrap();
        let base = Url::parse("https://example.org/master.m3u8").unwrap();
        let links = Arc::new(MovieLinks::default());
        relay.movie(base.as_str(), true, &links).unwrap();
        relay
            .register("https://example.org/unrelated.mp4", "", false)
            .unwrap();
        let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=400\nvideo.m3u8\nfrag.ts\n";
        server.playlist(&base, text, "", Some(&links)).unwrap();
        assert_eq!(server.files.lock().unwrap().len(), 4);
        drop(links);
        assert_eq!(server.files.lock().unwrap().len(), 1);
    }

    #[test]
    fn playlist_keys_variants_and_private_network() {
        let server = Server {
            addr: "127.0.0.1:1234".into(),
            files: Default::default(),
        };
        let base = Url::parse("https://example.org/playlist.m3u8").unwrap();
        let rewritten=server.playlist(&base,"#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,URI=\"audio.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=400\nvideo.m3u8\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\nfrag.ts\n","",None).unwrap();
        assert_eq!(rewritten.matches("http://127.0.0.1:1234/").count(), 4);
        assert!(!rewritten.contains("example.org") && !rewritten.contains("key.bin"));
        for uri in [
            "http://localhost",
            "file:///tmp/x",
            "https://[::1]/",
            "https://169.254.169.254/",
        ] {
            assert!(
                server
                    .playlist(&base, &format!("#EXTM3U\n{uri}"), "", None)
                    .is_err()
            );
        }
    }
}

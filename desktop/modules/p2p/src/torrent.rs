//! The transfer itself. Only the player owns one, and relay addresses hold weak
//! references to it: closing the film stops the transfer and deletes its file.
use crate::storage;
use anyhow::Context;
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, Magnet, ManagedTorrent,
    Session, SessionOptions,
};
use std::io::{SeekFrom, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{OnceLock, Weak};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::runtime::Runtime;
use tokio::time::timeout;
use tokio_stream::StreamExt;
use tokio_util::sync::CancellationToken;
use tubcal_core::backend::kit::*;
use tubcal_core::backend::movie::{LIMIT, MovieSubtitle, Opener, PeerSource, Peers, Transfer, video};

/// A caption file that came with the film.
#[derive(Clone)]
struct Sidecar {
    index: usize,
    len: u64,
    label: String,
}

impl Sidecar {
    fn new(index: usize, path: &Path, len: u64) -> Self {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let label = name.rsplit('.').next().unwrap_or(name);
        Self {
            index,
            len,
            label: label.to_string(),
        }
    }
}

/// Why a film can't play, in words for whoever chose it. Any other error is only
/// "could not open".
#[derive(Debug)]
pub(crate) struct Because(pub String);
impl std::fmt::Display for Because {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Because {}

fn because(words: &str) -> Because {
    Because(words.into())
}

/// The module: every transfer's stop hangs from `all`.
pub struct Films {
    all: Mutex<CancellationToken>,
    /// Where a film is while it plays. Never the system's temporary folder: that's
    /// often in memory, and smaller than a film.
    folder: PathBuf,
}

/// One film's transfer, as the player holds it.
struct Hold {
    stop: CancellationToken,
    slot: Arc<OnceLock<Torrent>>,
}

impl Transfer for Hold {
    fn captions(&self) -> Vec<MovieSubtitle> {
        let Some(torrent) = self.slot.get() else {
            return Vec::new();
        };
        torrent
            .captions
            .iter()
            .map(|sub| {
                let (weak, sub) = (Arc::downgrade(&self.slot), sub.clone());
                let label = sub.label.clone();
                MovieSubtitle::carried(&label, Arc::new(move || caption(&weak, &sub)))
            })
            .collect()
    }
    fn close(&self) {
        self.stop.cancel();
    }
}

fn caption(slot: &Weak<OnceLock<Torrent>>, sidecar: &Sidecar) -> Result<Vec<u8>> {
    let slot = slot.upgrade().context("Film closed")?;
    let torrent = slot.get().context("Film closed")?;
    let read = async {
        let stream = torrent.handle.clone().stream(sidecar.index).await?;
        let mut data = Vec::new();
        stream.take(sidecar.len).read_to_end(&mut data).await?;
        ensure!(data.len() as u64 == sidecar.len, "Truncated subtitle");
        Ok::<_, anyhow::Error>(data)
    };
    let result = runtime()?.block_on(async {
        torrent
            .stop
            .run_until_cancelled(timeout(Duration::from_secs(20), read))
            .await
    });
    let completed = result.context("Film closed")?;
    completed.context("Subtitle timed out")?
}

struct Stream(Weak<OnceLock<Torrent>>);
impl media::Track for Stream {
    fn serve(&self, to: &mut TcpStream, asked: &media::Request) -> Result<()> {
        let slot = self.0.upgrade();
        match slot.as_ref().and_then(|s| s.get()) {
            Some(film) => film.serve(to, &asked.range, asked.head, media::HEADERS),
            None => Ok(media::reject(to)?),
        }
    }
}

impl Peers for Films {
    fn content_id(&self, hash: &str) -> Option<String> {
        let id = Magnet::parse(&format!("magnet:?xt=urn:btih:{hash}"))
            .ok()?
            .as_id20()?;
        Some(id.as_string())
    }

    fn open(&self, app: &Backend, source: PeerSource) -> (Arc<dyn Transfer>, Opener) {
        let (hold, open) = self.start(app, source, None);
        (hold, open)
    }

    /// Cancel active and queued transfers together. Allowing them again
    /// creates a fresh parent so cancelled workers stay cancelled.
    fn set_off(&self, off: bool) {
        let mut all = self.all.lock().unwrap();
        if off {
            all.cancel();
        } else if all.is_cancelled() {
            *all = CancellationToken::new();
        }
    }
}

impl Films {
    /// Films wait in `folder`, on a disk with room for them.
    pub fn new(folder: PathBuf) -> Self {
        // A film's own folder goes with it, unless Tubcal was ended first. A new one
        // can be another copy's, which is playing now.
        let old = |f: &std::fs::DirEntry| {
            let made = f.metadata().and_then(|m| m.modified()).ok();
            made.and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(24 * 60 * 60))
        };
        for f in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            if f.file_name().to_string_lossy().starts_with("tubcal-film-") && old(&f) {
                let _ = std::fs::remove_dir(f.path());
            }
        }
        Self {
            all: Default::default(),
            folder,
        }
    }

    fn start(
        &self,
        app: &Backend,
        source: PeerSource,
        local_peer: Option<SocketAddr>,
    ) -> (Arc<Hold>, Opener) {
        let app = app.clone();
        let folder = self.folder.clone();
        let stop = self.all.lock().unwrap().child_token();
        let slot = Arc::new(OnceLock::new());
        let hold = Arc::new(Hold {
            stop: stop.clone(),
            slot: slot.clone(),
        });
        let open = move || {
            if stop.is_cancelled() {
                return Err("Stream cancelled.".into());
            }
            let (input, file_index) = match source {
                PeerSource::Content(hash, index) => (AddTorrent::from_url(hash), index),
                PeerSource::Described(url) => (
                    AddTorrent::from_bytes(
                        net::bytes(&url, "", 8 * 1024 * 1024)
                            .map_err(|_| "Could not fetch the torrent file.")?,
                    ),
                    None,
                ),
            };
            let runtime = runtime().map_err(|_| "Could not start the streaming service.")?;
            let result = runtime.block_on(async {
                let open =
                    Torrent::open(&folder, input, file_index, stop.child_token(), local_peer);
                stop.run_until_cancelled(timeout(Duration::from_secs(60), open))
                    .await
            });
            let transfer = result.ok_or("Stream cancelled.")?
                .map_err(|_| "Timed out waiting for peers. Try another stream.")?
                .map_err(|e| match e.downcast::<Because>() {
                    Ok(Because(words)) => words,
                    Err(_) => "Could not open this torrent. Try another stream.".into(),
                })?;
            let ext = transfer.ext.clone();
            let _ = slot.set(transfer);
            app.media()
                .add(Arc::new(Stream(Arc::downgrade(&slot))), &ext)
                .map_err(|_| "Could not connect the stream to the player.".into())
        };
        (hold, Box::new(open))
    }
}

fn runtime() -> Result<&'static Runtime> {
    static RT: OnceLock<std::io::Result<Runtime>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("film-stream")
            .build()
    })
    .as_ref()
    .map_err(|_| anyhow::anyhow!("Stream worker unavailable"))
}

struct Torrent {
    handle: Arc<ManagedTorrent>,
    index: usize,
    ext: String,
    captions: Vec<Sidecar>,
    stop: CancellationToken,
    _session: Arc<Session>,
    _directory: tempfile::TempDir,
}

impl Torrent {
    // The session's blocklist applies to data peers. The magnet metadata
    // reader takes its own stream of addresses, so filter that stream before
    // giving a discovery-disabled reader any peers to connect to.
    async fn metadata(
        session: &Arc<Session>,
        input: AddTorrent<'_>,
        dir: &Path,
        stop: &CancellationToken,
        local_peer: Option<SocketAddr>,
    ) -> Result<librqbit::ListOnlyResponse> {
        let list = |peers| AddTorrentOptions {
            list_only: true,
            initial_peers: peers,
            sub_folder: Some(String::new()),
            ..Default::default()
        };
        let AddTorrent::Url(hash) = input else {
            let AddTorrentResponse::ListOnly(meta) =
                session.add_torrent(input, Some(list(None))).await?
            else {
                bail!("Missing metadata")
            };
            return Ok(meta);
        };
        let hash: librqbit::dht::Id20 = hash.parse()?;
        let reader = Session::new_with_opts(
            dir.into(),
            SessionOptions {
                dht: None,
                disable_trackers: true,
                disable_upload: true,
                disable_local_service_discovery: true,
                cancellation_token: Some(stop.child_token()),
                ..Default::default()
            },
        )
        .await?;
        let peers: std::pin::Pin<Box<dyn tokio_stream::Stream<Item = SocketAddr> + Send>> =
            match local_peer {
                Some(peer) => Box::pin(tokio_stream::once(peer)),
                None => Box::pin(
                    session
                        .get_dht()
                        .context("No discovery")?
                        .get_peers(hash, None),
                ),
            };
        let mut seen = std::collections::HashSet::new();
        let mut batches = Box::pin(
            peers
                .filter(|addr| {
                    (Some(*addr) == local_peer || (addr.port() != 0 && net::public(addr.ip())))
                        && seen.insert(*addr)
                })
                .take(256)
                .chunks_timeout(32, Duration::from_millis(500)),
        );
        while let Some(peers) = batches.next().await {
            let lookup = reader.add_torrent(
                AddTorrent::from_url(hash.as_string()),
                Some(list(Some(peers))),
            );
            if let Ok(Ok(AddTorrentResponse::ListOnly(meta))) =
                timeout(Duration::from_secs(10), lookup).await
            {
                ensure!(meta.info_hash == hash, "Unexpected metadata");
                return Ok(meta);
            }
        }
        bail!(because("No one sharing this answered. Try another stream."))
    }

    async fn open(
        folder: &Path,
        input: AddTorrent<'_>,
        file_index: Option<usize>,
        stop: CancellationToken,
        local_peer: Option<SocketAddr>,
    ) -> Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("tubcal-film-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        std::fs::create_dir_all(folder)?;
        let dir = builder.tempdir_in(folder)?;
        // librqbit takes its peer filter as a URL. Use only a bundled local
        // list and remove the file as soon as the session has read it.
        let list = tempfile::NamedTempFile::new_in(dir.path())?;
        for line in include_str!("peer-blocklist.txt").lines() {
            if local_peer.is_none() || !line.starts_with("loopback:") {
                writeln!(list.as_file(), "{line}")?;
            }
        }
        let blocklist = url::Url::from_file_path(list.path())
            .map_err(|_| anyhow::anyhow!("Temporary file unavailable"))?;
        let options = SessionOptions {
            blocklist_url: Some(blocklist.into()),
            dht: local_peer.is_none().then_some(DhtSessionConfig {
                persistence: None,
                ..Default::default()
            }),
            disable_upload: true,
            disable_trackers: true,
            disable_local_service_discovery: true,
            cancellation_token: Some(stop.clone()),
            peer_limit: Some(40),
            ..Default::default()
        };
        let session = Session::new_with_opts(dir.path().into(), options).await?;
        drop(list);
        let meta = Self::metadata(&session, input, dir.path(), &stop, local_peer).await?;
        ensure!(
            !meta.info.info().private,
            because("Private torrents don't play in Tubcal.")
        );
        ensure!(
            meta.info.lengths().total_length() <= 256 * 1024 * 1024 * 1024
                && (1..=64 * 1024 * 1024).contains(&meta.info.info().piece_length),
            "Invalid torrent size"
        );
        let mut chosen = None;
        let mut captions = Vec::new();
        let mut caption_budget = 64 * 1024 * 1024u64;
        for (i, file) in meta.info.iter_file_details().enumerate() {
            let path = file.filename.to_pathbuf();
            ensure!(
                i < 512
                    && !file.attrs().symlink
                    && path
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                    && !path.to_string_lossy().contains(':'),
                "Invalid file list"
            );
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !file.attrs().padding
                && captions.len() < 16
                && matches!(ext.as_str(), "srt" | "vtt")
                && (1..=LIMIT).contains(&file.len)
            {
                // Include both boundary pieces in the extra disk budget.
                let cost = file.len + 2 * u64::from(meta.info.info().piece_length);
                if cost <= caption_budget {
                    caption_budget -= cost;
                    captions.push(Sidecar::new(i, &path, file.len));
                }
            }
            if !file.attrs().padding
                && video(&ext)
                && file_index.is_none_or(|idx| idx == i)
                && file.len > chosen.as_ref().map_or(0, |&(_, len, _)| len)
            {
                chosen = Some((i, file.len, ext));
            }
        }
        let (index, len, ext) = chosen.ok_or_else(|| because("There's no video in this torrent that Tubcal can play."))?;
        // a 4K disc is up to 100 GB. Whether there's room for it is the storage's to say
        ensure!(
            len <= 128 * 1024 * 1024 * 1024,
            because("This video is too large for Tubcal. Try a smaller stream.")
        );
        let mut selected = vec![index];
        selected.extend(captions.iter().map(|s| s.index));
        selected.sort_unstable();
        let options = AddTorrentOptions {
            storage_factory: Some(
                storage::VideoStorage {
                    dir: folder.into(),
                    selected: selected.clone(),
                }
                .boxed(),
            ),
            only_files: Some(selected),
            initial_peers: Some(meta.seen_peers),
            sub_folder: Some(String::new()),
            ..Default::default()
        };
        let handle = session
            .add_torrent(AddTorrent::from_bytes(meta.torrent_bytes), Some(options))
            .await?
            .into_handle()
            .context("Missing stream")?;
        ensure!(handle.info_hash() == meta.info_hash, "Unexpected torrent");
        // A .torrent file provides metadata before we have any peers. Wait
        // for the first verified piece here, outside mpv's network timeout.
        let mut reader = handle.clone().stream(index).await?;
        reader.read_u8().await?;
        Ok(Self {
            handle,
            index,
            ext,
            captions,
            stop,
            _session: session,
            _directory: dir,
        })
    }

    // Each mpv range has its own cursor. Seeking reprioritizes the requested
    // pieces, including the index at the end of some MP4 files.
    fn serve(
        &self,
        socket: &mut TcpStream,
        range: &str,
        head: bool,
        headers: &str,
    ) -> Result<()> {
        let rt = runtime()?;
        let mut reader = rt
            .block_on(
                self.stop
                    .run_until_cancelled(self.handle.clone().stream(self.index)),
            )
            .context("Stopped")??;
        let size = reader.len();
        let (start, end) = if let Some((a, b)) =
            range.strip_prefix("bytes=").and_then(|r| r.split_once('-'))
        {
            let start = a.parse::<u64>()?;
            let end = if b.is_empty() {
                size - 1
            } else {
                b.parse::<u64>()?.min(size - 1)
            };
            if start > end {
                return Ok(write!(
                    socket,
                    "HTTP/1.1 416 Range Not Satisfiable\r\n{headers}Content-Range: bytes */{size}\r\nContent-Length: 0\r\n\r\n"
                )?);
            }
            rt.block_on(reader.seek(SeekFrom::Start(start)))?;
            write!(
                socket,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{size}\r\n"
            )?;
            (start, end)
        } else {
            write!(socket, "HTTP/1.1 200 OK\r\n")?;
            (0, size - 1)
        };
        let mut left = end - start + 1;
        write!(
            socket,
            "{headers}Accept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\nContent-Length: {left}\r\n\r\n"
        )?;
        if !head {
            let mut buf = vec![0; 128 * 1024];
            while left > 0 {
                let cap = left.min(buf.len() as u64) as usize;
                let result = rt.block_on(async {
                    let read = timeout(Duration::from_secs(25), reader.read(&mut buf[..cap]));
                    self.stop.run_until_cancelled(read).await
                });
                let n = result
                    .context("Stopped")?
                    .context("Timed out waiting for data")??;
                ensure!(n > 0, "Incomplete stream");
                socket.write_all(&buf[..n])?;
                left -= n as u64;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use librqbit::{CreateTorrentOptions, ListenerOptions};
    use std::io::Read;
    use std::process::Command;
    use tubcal_core::backend::MovieStream;
    use tubcal_core::backend::movie::set_peers;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("tubcal-{}", secret().unwrap())))
        }
        fn open(&self) -> Backend {
            Backend::open(&self.0, false).unwrap()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    /// The module as the app has it, for the parts only the core can start.
    fn installed() {
        set_peers(Some(Arc::new(films())));
    }
    fn films() -> Films {
        Films::new(folder())
    }
    fn folder() -> PathBuf {
        std::env::temp_dir().join("tubcal-p2p-test")
    }
    fn content(hash: &str) -> PeerSource {
        PeerSource::Content(hash.into(), None)
    }

    #[test]
    fn peer_policy_covers_private_and_special_networks() {
        for endpoint in [
            "127.0.0.1:5000",
            "10.1.1.1:80",
            "[::1]:5000",
            "[::ffff:192.168.1.1]:80",
            "169.254.1.1:80",
            "[fe80::1]:80",
        ] {
            assert!(!net::public(endpoint.parse::<SocketAddr>().unwrap().ip()));
        }
        assert!(net::public("1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn only_validated_content_identifiers() {
        installed();
        for bad in [
            "file:///tmp/film",
            "http://example.org/a",
            "https://127.0.0.1/a",
            "https://localhost/a",
            "magnet:?xt=urn:btih:bad",
        ] {
            assert!(MovieStream::parse(bad, true).is_none());
        }
        let hash = "0123456789012345678901234567890123456789";
        let link = format!("magnet:?xt=urn:btih:{hash}&tr=http://localhost&dn=other&so=1-999999");
        // nothing else in the link counts
        assert_eq!(
            MovieStream::parse(&link, true),
            MovieStream::parse(&format!("magnet:?xt=urn:btih:{hash}"), true)
        );
        assert_eq!(films().content_id(hash).as_deref(), Some(hash));
        assert!(
            MovieStream::parse("magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", true)
                .unwrap()
                .is_p2p()
        );
        let tmp = Temp::new();
        let backend = tmp.open();
        let (guard, open) = backend.prepare_movie(MovieStream::parse(&link, true).unwrap());
        drop(guard);
        assert!(open().is_err());
    }

    fn request(url: &str, headers: &str) -> (String, Vec<u8>) {
        let url = url::Url::parse(url).unwrap();
        let addr = format!("127.0.0.1:{}", url.port().unwrap());
        let mut client = TcpStream::connect(&addr).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        write!(
            client,
            "GET {} HTTP/1.1\r\nHost: {addr}\r\n{headers}\r\n",
            url.path()
        )
        .unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).unwrap();
        let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let body = response.split_off(end);
        (String::from_utf8(response).unwrap(), body)
    }

    // Serve only files created by the test. Both sessions have public peer
    // discovery, multicast and trackers disabled.
    fn local_peer(dir: &Path, requested: Option<&str>, check: impl FnOnce(&str)) {
        let stop = CancellationToken::new();
        let _cleanup = stop.clone().drop_guard();
        let options = SessionOptions {
            listen: Some(ListenerOptions {
                listen_addr: "127.0.0.1:0".parse().unwrap(),
                ipv4_only: true,
                ..Default::default()
            }),
            ipv4_only: true,
            dht: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            cancellation_token: Some(stop),
            ..Default::default()
        };
        let rt = runtime().unwrap();
        let seed = rt
            .block_on(Session::new_with_opts(dir.into(), options))
            .unwrap();
        let (torrent, handle) = rt
            .block_on(seed.create_and_serve_torrent(
                dir,
                CreateTorrentOptions {
                    piece_length: Some(16384),
                    ..Default::default()
                },
            ))
            .unwrap();
        rt.block_on(handle.wait_until_initialized()).unwrap();
        let tmp = Temp::new();
        let backend = tmp.open();
        let index = requested.map(|name| {
            handle
                .with_metadata(|m| {
                    m.info
                        .iter_file_details()
                        .position(|f| f.filename.to_pathbuf().ends_with(name))
                })
                .unwrap()
                .unwrap()
        });
        let source = PeerSource::Content(torrent.info_hash().as_string(), index);
        let (guard, open) =
            films().start(&backend, source, Some(seed.listen_addr().unwrap()));
        let url = open().unwrap();
        let transfer = guard.slot.get().unwrap();
        let selected = transfer.handle.only_files().unwrap();
        assert!(selected.contains(&transfer.index));
        assert_eq!(selected.len(), 1 + transfer.captions.len());
        if dir.join("film.en.srt").exists() {
            let tracks = guard.captions();
            assert_eq!(tracks.len(), 1);
            assert_eq!(tracks[0].lang, "en");
            assert_eq!(
                tracks[0].text().unwrap(),
                std::fs::read_to_string(dir.join("film.en.srt")).unwrap()
            );
        }
        let path = transfer._directory.path().to_owned();
        for name in [
            "film.mp4",
            "test.mp4",
            "notes.txt",
            "sample.mkv",
            "film.en.srt",
        ] {
            assert!(!path.join(name).exists());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        check(&url);
        // as the player's guard does when it's dropped
        guard.close();
        drop(guard);
        assert!(request(&url, "").0.starts_with("HTTP/1.1 404"));
        assert!(!path.exists());
    }

    #[test]
    fn switching_p2p_off_cancels_queued_transfers() {
        let tmp = Temp::new();
        let backend = tmp.open();
        let hash = "0123456789012345678901234567890123456789";
        let films = films();
        let (queued, open) = films.start(&backend, content(hash), None);
        films.set_off(true);
        assert!(queued.stop.is_cancelled());
        for source in [
            content(hash),
            PeerSource::Described("https://example.org/film.torrent".into()),
        ] {
            let (blocked, start) = films.start(&backend, source, None);
            assert!(blocked.stop.is_cancelled());
            assert_eq!(start().unwrap_err(), "Stream cancelled.");
        }
        films.set_off(false);
        assert_eq!(open().unwrap_err(), "Stream cancelled.");
        let (again, _) = films.start(&backend, content(hash), None);
        assert!(!again.stop.is_cancelled());
    }

    #[test]
    fn closing_while_waiting_for_a_peer_cancels_the_lookup() {
        waiting_for_peer(false);
        waiting_for_peer(true);
    }

    fn waiting_for_peer(disable: bool) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let tmp = Temp::new();
        let backend = tmp.open();
        let films = films();
        let (guard, open) = films.start(
            &backend,
            content("0123456789012345678901234567890123456789"),
            Some(listener.local_addr().unwrap()),
        );
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(open()).unwrap());
        let start = Instant::now();
        let _pending = loop {
            if let Ok(client) = listener.accept() {
                break client;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        };
        if disable {
            films.set_off(true);
        } else {
            guard.close();
        }
        assert_eq!(
            receive
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap_err(),
            "Stream cancelled."
        );
    }

    #[test]
    fn magnet_to_seekable_film_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let bytes: Vec<u8> = (0..256 * 1024).map(|i| (i % 251) as u8).collect();
        std::fs::write(dir.path().join("film.mp4"), &bytes).unwrap();
        std::fs::write(
            dir.path().join("film.en.srt"),
            "1\n00:00:00,000 --> 00:00:02,000\nHello\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("sample.mkv"), b"small").unwrap();
        std::fs::write(dir.path().join("notes.txt"), vec![1; bytes.len() + 1]).unwrap();
        local_peer(dir.path(), None, |url| {
            assert!(url.ends_with(".mp4"));
            let (header, end) = request(url, "Range: bytes=262140-\r\n");
            assert!(
                header.contains("206 Partial Content")
                    && header.contains("bytes 262140-262143/262144")
            );
            assert_eq!(end, bytes[262140..]);
            assert_eq!(request(url, "Range: bytes=1-3\r\n").1, bytes[1..4]);
            assert!(
                request(url, "Range: bytes=262144-\r\n")
                    .0
                    .starts_with("HTTP/1.1 416")
            );
            assert_eq!(request(url, "").1, bytes);
        });
    }

    #[test]
    fn stremio_index_selects_the_requested_video_in_a_collection() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("larger.mp4"), vec![1; 65536]).unwrap();
        std::fs::write(dir.path().join("chosen.mkv"), vec![2; 32768]).unwrap();
        local_peer(dir.path(), Some("chosen.mkv"), |url| {
            assert!(url.ends_with(".mkv"));
            assert_eq!(request(url, "").1, vec![2; 32768]);
        });
    }

    /// A torrent that says it holds one film of this size. Nobody has it.
    fn claims(len: u64) -> Vec<u8> {
        let piece = 64 * 1024 * 1024;
        let sums = len.div_ceil(piece) * 20;
        let mut file = format!(
            "d4:infod6:lengthi{len}e4:name8:film.mkv12:piece lengthi{piece}e6:pieces{sums}:"
        )
        .into_bytes();
        file.extend(vec![7; sums as usize]);
        file.extend(b"ee");
        file
    }

    #[test]
    fn a_film_without_room_says_how_much_it_needs() {
        let folder = folder();
        std::fs::create_dir_all(&folder).unwrap();
        let free = fs4::available_space(&folder).unwrap();
        let open = |len, wait| {
            let peer = "127.0.0.1:9".parse().unwrap();
            let film = AddTorrent::from_bytes(claims(len));
            let open = Torrent::open(&folder, film, None, CancellationToken::new(), Some(peer));
            runtime()
                .unwrap()
                .block_on(async { timeout(Duration::from_secs(wait), open).await })
        };
        let why = |len| {
            let error = open(len, 20).expect("refused at once").err().unwrap();
            error.downcast::<Because>().expect("in words").0
        };
        let limit = 128 * 1024 * 1024 * 1024;
        // one there's room for is taken, and waits for somebody who has it
        assert!(open(limit.min(free / 2), 2).is_err());
        if free < limit - 1_000_000_000 {
            let words = why(free + 1_000_000_000);
            assert!(words.contains("GB free") && words.contains("GB of disk"), "{words}");
        }
        assert!(why(limit + 1).contains("too large"));
    }

    #[test]
    #[cfg(unix)]
    fn folders_left_behind_go_at_a_later_start() {
        let at = tempfile::tempdir().unwrap();
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
        for (name, old) in [
            ("tubcal-film-left", true),
            ("tubcal-film-playing", false),
            ("other", true),
        ] {
            let dir = at.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            if old {
                let dir = std::fs::File::open(&dir).unwrap();
                dir.set_modified(long_ago).unwrap();
            }
        }
        Films::new(at.path().into());
        assert!(!at.path().join("tubcal-film-left").exists());
        assert!(at.path().join("tubcal-film-playing").exists());
        assert!(at.path().join("other").exists());
    }

    /// Sintel, by the Blender Foundation (CC BY 3.0), from the real network.
    #[test]
    #[ignore = "asks the internet"]
    fn live_a_free_film_from_the_swarm() {
        let start = Instant::now();
        let hash = "08ada5a7a6183aae1e09d831df6748d566095a10";
        let folder = folder();
        let open = Torrent::open(
            &folder,
            AddTorrent::from_url(hash),
            None,
            CancellationToken::new(),
            None,
        );
        let film = runtime().unwrap().block_on(open);
        println!("{:?}: {:?}", start.elapsed(), film.as_ref().err());
        assert_eq!(film.unwrap().ext, "mp4");
    }

    #[test]
    #[ignore = "requires ffmpeg and mpv"]
    fn mpv_decodes_local_movie_stream() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x240:rate=24",
                    "-t",
                    "3",
                    "-c:v",
                    "mpeg4"
                ])
                .arg(dir.path().join("test.mp4"))
                .status()
                .unwrap()
                .success()
        );
        local_peer(dir.path(), None, |url| {
            let output = Command::new("mpv")
                .args([
                    "--no-config",
                    "--vo=null",
                    "--access-references=no",
                    "--ao=null",
                    "--frames=3",
                    "--start=1",
                    "--network-timeout=10",
                    url,
                ])
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && log.contains("VO: [null]"),
                "{log}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        });
    }
}

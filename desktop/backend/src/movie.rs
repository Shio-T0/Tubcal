//! On-demand film playback. Catalogue data never goes straight to mpv.
//! Only the player owns a transfer. Relay URLs hold weak references to it.
use super::*;
use anyhow::Context;
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, Magnet, ManagedTorrent,
    Session, SessionOptions,
};
use std::io::{SeekFrom, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::OnceLock;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::runtime::Runtime;
use tokio::time::timeout;
use tokio_stream::StreamExt;
use tokio_util::sync::CancellationToken;
mod storage;
mod subtitles;
pub use subtitles::MovieSubtitle;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MovieStream(Source, Vec<subtitles::Remote>);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Source {
    Video(String, bool),
    Magnet(String, Option<usize>),
    Torrent(String),
}

fn video(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "m4v" | "mov" | "mkv" | "avi" | "webm" | "mpg" | "mpeg" | "ts" | "m2ts"
    )
}

impl MovieStream {
    pub fn parse(address: &str, torrent: bool) -> Option<Self> {
        if address.len() > 16384 {
            return None;
        }
        let url = url::Url::parse(address).ok()?;
        if url.scheme() == "magnet" {
            // Keep only the v1 content identifier. A catalogue cannot supply
            // trackers, web seeds, local filenames or arbitrary file ranges.
            let (_, xt) = url
                .query_pairs()
                .find(|(k, v)| k == "xt" && v.starts_with("urn:btih:"))?;
            let hash = xt.strip_prefix("urn:btih:")?;
            if !matches!(hash.len(), 32 | 40) || !hash.bytes().all(|c| c.is_ascii_alphanumeric()) {
                return None;
            }
            let id = Magnet::parse(&format!("magnet:?xt=urn:btih:{hash}"))
                .ok()?
                .as_id20()?;
            return Some(Self(Source::Magnet(id.as_string(), None), Vec::new()));
        }
        let mut url = net::validate(address).ok()?;
        url.set_fragment(None);
        let ext = url.path().rsplit('.').next()?.to_ascii_lowercase();
        let playlist = ext == "m3u8";
        if ext == "torrent" || (torrent && !video(&ext) && !playlist) {
            Some(Self(Source::Torrent(url.into()), Vec::new()))
        } else {
            Some(Self(Source::Video(url.into(), playlist), Vec::new()))
        }
    }

    pub fn is_p2p(&self) -> bool {
        !matches!(self.0, Source::Video(..))
    }

    /// A Stremio infoHash can point at a specific video in a collection.
    /// The file must still pass every metadata and storage check.
    pub fn with_file_index(mut self, index: u64) -> Option<Self> {
        let Source::Magnet(_, file) = &mut self.0 else {
            return None;
        };
        if index >= 512 {
            return None;
        }
        *file = Some(index as usize);
        Some(self)
    }
}

pub struct MoviePlayback {
    stop: CancellationToken,
    captions: Vec<subtitles::Remote>,
    _transfer: Arc<OnceLock<Torrent>>,
    _links: Arc<media::MovieLinks>,
}

impl Drop for MoviePlayback {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Backend {
    /// Cancel active and queued peer transfers together. Re-enabling creates
    /// a fresh parent so previously cancelled workers stay cancelled.
    pub fn set_p2p_disabled(&self, disabled: bool) {
        let mut peers = self.0.movie_peers.lock().unwrap();
        if disabled {
            peers.cancel();
        } else if peers.is_cancelled() {
            *peers = CancellationToken::new();
        }
    }

    /// Keep the guard in the player even while the worker is finding peers.
    pub fn prepare_movie(
        &self,
        stream: MovieStream,
    ) -> (
        MoviePlayback,
        impl FnOnce() -> Result<String, String> + Send + use<>,
    ) {
        self.movie_opener(stream, None)
    }

    fn movie_opener(
        &self,
        stream: MovieStream,
        local_peer: Option<SocketAddr>,
    ) -> (
        MoviePlayback,
        impl FnOnce() -> Result<String, String> + Send + use<>,
    ) {
        let backend = self.clone();
        let stop = if stream.is_p2p() {
            self.0.movie_peers.lock().unwrap().child_token()
        } else {
            CancellationToken::new()
        };
        let slot = Arc::new(OnceLock::new());
        let links = Arc::new(media::MovieLinks::default());
        let guard = MoviePlayback {
            captions: stream.1,
            _links: links.clone(),
            stop: stop.clone(),
            _transfer: slot.clone(),
        };
        let open = move || {
            if stop.is_cancelled() {
                return Err("Stream cancelled.".into());
            }
            let (input, file_index) = match stream.0 {
                Source::Video(url, playlist) => {
                    return backend
                        .0
                        .media
                        .movie(&url, playlist, &links)
                        .map_err(|_| "Could not open this film stream.".into());
                }
                Source::Magnet(hash, index) => (AddTorrent::from_url(hash), index),
                Source::Torrent(url) => (
                    AddTorrent::from_bytes(
                        net::bytes(&url, "", 8 * 1024 * 1024)
                            .map_err(|_| "Could not fetch the torrent file.")?,
                    ),
                    None,
                ),
            };
            let runtime = runtime().map_err(|_| "Could not start the streaming service.")?;
            let result = runtime.block_on(async {
                let open = Torrent::open(input, file_index, stop.child_token(), local_peer);
                stop.run_until_cancelled(timeout(Duration::from_secs(60), open))
                    .await
            });
            let transfer = result.ok_or("Stream cancelled.")?
                .map_err(|_| "Timed out waiting for peers. Try another stream.")?
                .map_err(|_| "Could not open this torrent. Check its availability and free disk space, or try another stream.")?;
            let ext = transfer.ext.clone();
            let _ = slot.set(transfer);
            backend
                .0
                .media
                .torrent(&slot, &ext)
                .map_err(|_| "Could not connect the film to the player.".into())
        };
        (guard, open)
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

pub(super) struct Torrent {
    handle: Arc<ManagedTorrent>,
    index: usize,
    ext: String,
    captions: Vec<subtitles::Sidecar>,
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
        bail!("No available metadata")
    }

    async fn open(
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
        let dir = builder.tempdir()?;
        // librqbit takes its peer filter as a URL. Use only a bundled local
        // list and remove the file as soon as the session has read it.
        let list = tempfile::NamedTempFile::new_in(dir.path())?;
        for line in include_str!("movie/peer-blocklist.txt").lines() {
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
        ensure!(!meta.info.info().private, "Private torrent");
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
                && (1..=subtitles::LIMIT).contains(&file.len)
            {
                // Include both boundary pieces in the extra disk budget.
                let cost = file.len + 2 * u64::from(meta.info.info().piece_length);
                if cost <= caption_budget {
                    caption_budget -= cost;
                    captions.push(subtitles::Sidecar::new(i, &path, file.len));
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
        let (index, len, ext) = chosen.context("No matching video")?;
        ensure!(len <= 64 * 1024 * 1024 * 1024, "Film too large");
        let mut selected = vec![index];
        selected.extend(captions.iter().map(|s| s.index));
        selected.sort_unstable();
        let options = AddTorrentOptions {
            storage_factory: Some(
                storage::VideoStorage {
                    dir: dir.path().into(),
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
    pub fn serve(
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
    fn only_validated_streams_and_content_identifiers() {
        for bad in [
            "file:///tmp/film",
            "http://example.org/a",
            "https://127.0.0.1/a",
            "https://localhost/a",
            "magnet:?xt=urn:btih:bad",
        ] {
            assert!(MovieStream::parse(bad, false).is_none());
        }
        let hash = "0123456789012345678901234567890123456789";
        let link = format!("magnet:?xt=urn:btih:{hash}&tr=http://localhost&dn=other&so=1-999999");
        assert_eq!(
            MovieStream::parse(&link, true).unwrap().0,
            Source::Magnet(hash.into(), None)
        );
        assert!(
            MovieStream::parse("magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", true)
                .unwrap()
                .is_p2p()
        );
        let tmp = crate::tests::Temp::new();
        let backend = tmp.open();
        for ext in ["mp4", "m3u8"] {
            let video =
                MovieStream::parse(&format!("https://example.org/film.{ext}"), true).unwrap();
            assert!(!video.is_p2p());
            let (guard, open) = backend.prepare_movie(video);
            let url = open().unwrap();
            assert!(url.starts_with("http://127.0.0.1:") && url.ends_with(ext));
            drop(guard);
            assert!(request(&url, "").0.starts_with("HTTP/1.1 404"));
        }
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
        let link = format!("magnet:?xt=urn:btih:{}", torrent.info_hash().as_string());
        let tmp = crate::tests::Temp::new();
        let backend = tmp.open();
        let mut source = MovieStream::parse(&link, true).unwrap();
        if let Some(name) = requested {
            let index = handle
                .with_metadata(|m| {
                    m.info
                        .iter_file_details()
                        .position(|f| f.filename.to_pathbuf().ends_with(name))
                })
                .unwrap()
                .unwrap();
            source = source.with_file_index(index as u64).unwrap();
        }
        let (guard, open) = backend.movie_opener(source, Some(seed.listen_addr().unwrap()));
        let url = open().unwrap();
        let transfer = guard._transfer.get().unwrap();
        let selected = transfer.handle.only_files().unwrap();
        assert!(selected.contains(&transfer.index));
        assert_eq!(selected.len(), 1 + transfer.captions.len());
        if dir.join("film.en.srt").exists() {
            let tracks = guard.subtitles();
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
        drop(guard);
        assert!(request(&url, "").0.starts_with("HTTP/1.1 404"));
        assert!(!path.exists());
    }

    #[test]
    fn disabling_p2p_cancels_queued_transfers_without_affecting_direct_video() {
        let tmp = crate::tests::Temp::new();
        let backend = tmp.open();
        let magnet = MovieStream::parse(
            "magnet:?xt=urn:btih:0123456789012345678901234567890123456789",
            true,
        )
        .unwrap();
        let (queued, open) = backend.prepare_movie(magnet.clone());
        let (direct, _) = backend
            .prepare_movie(MovieStream::parse("https://example.org/film.mp4", false).unwrap());
        backend.set_p2p_disabled(true);
        assert!(queued.stop.is_cancelled());
        assert!(!direct.stop.is_cancelled());
        for source in [
            magnet.clone(),
            MovieStream::parse("https://example.org/film.torrent", true).unwrap(),
        ] {
            let (blocked, start) = backend.prepare_movie(source);
            assert!(blocked.stop.is_cancelled());
            assert_eq!(start().unwrap_err(), "Stream cancelled.");
        }
        backend.set_p2p_disabled(false);
        assert_eq!(open().unwrap_err(), "Stream cancelled.");
        assert!(!backend.prepare_movie(magnet).0.stop.is_cancelled());
    }

    #[test]
    fn closing_while_waiting_for_a_peer_cancels_the_lookup() {
        waiting_for_peer(false);
        waiting_for_peer(true);
    }

    fn waiting_for_peer(disable: bool) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let tmp = crate::tests::Temp::new();
        let backend = tmp.open();
        let movie = MovieStream::parse(
            "magnet:?xt=urn:btih:0123456789012345678901234567890123456789",
            true,
        )
        .unwrap();
        let (guard, open) = backend.movie_opener(movie, Some(listener.local_addr().unwrap()));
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
            backend.set_p2p_disabled(true);
        } else {
            drop(guard);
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

//! A film stream, from the catalogue's word to the player. Catalogue data never
//! goes straight to mpv, and relay addresses live only as long as the playback.
//! Streams shared between peers are the P2P module's: without it (`Peers`)
//! there's no such stream, and nothing here knows how one works.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
mod subtitles;
pub use subtitles::{LIMIT, MovieSubtitle};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MovieStream(Source, Vec<subtitles::Remote>);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Source {
    Video(String, bool),
    Peer(PeerSource),
}

/// What a peer stream is known by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PeerSource {
    /// A content identifier, and which of its files.
    Content(String, Option<usize>),
    /// The address of a file that describes it.
    Described(String),
}

pub type Opener = Box<dyn FnOnce() -> Result<String, String> + Send>;

/// The P2P module.
pub trait Peers: Send + Sync {
    /// A magnet link's content identifier, checked and written out in full.
    fn content_id(&self, hash: &str) -> Option<String>;
    /// The transfer, and the work that starts it (off the interface thread).
    fn open(&self, app: &Backend, source: PeerSource) -> (Arc<dyn Transfer>, Opener);
    /// Stop every transfer and refuse new ones, or allow them again.
    fn set_off(&self, off: bool);
}

/// A transfer the player holds. It ends when the player lets go of it.
pub trait Transfer: Send + Sync {
    fn captions(&self) -> Vec<MovieSubtitle>;
    fn close(&self);
}

static PEERS: RwLock<Option<Arc<dyn Peers>>> = RwLock::new(None);

/// The P2P module arrives, or goes.
pub fn set_peers(peers: Option<Arc<dyn Peers>>) {
    *PEERS.write().unwrap() = peers;
}
pub fn peers() -> Option<Arc<dyn Peers>> {
    PEERS.read().unwrap().clone()
}

/// Whether a file of this kind is a film.
pub fn video(ext: &str) -> bool {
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
            let id = peers()?.content_id(hash)?;
            return Some(Self(
                Source::Peer(PeerSource::Content(id, None)),
                Vec::new(),
            ));
        }
        let mut url = net::validate(address).ok()?;
        url.set_fragment(None);
        let ext = url.path().rsplit('.').next()?.to_ascii_lowercase();
        let playlist = ext == "m3u8";
        if ext == "torrent" || (torrent && !video(&ext) && !playlist) {
            peers()?;
            Some(Self(
                Source::Peer(PeerSource::Described(url.into())),
                Vec::new(),
            ))
        } else {
            Some(Self(Source::Video(url.into(), playlist), Vec::new()))
        }
    }

    pub fn is_p2p(&self) -> bool {
        matches!(self.0, Source::Peer(_))
    }

    /// A Stremio infoHash can point at a specific video in a collection.
    /// The file must still pass every metadata and storage check.
    pub fn with_file_index(mut self, index: u64) -> Option<Self> {
        let Source::Peer(PeerSource::Content(_, file)) = &mut self.0 else {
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
    closed: Arc<AtomicBool>,
    captions: Vec<subtitles::Remote>,
    transfer: Option<Arc<dyn Transfer>>,
    _links: Arc<media::MovieLinks>,
}

impl Drop for MoviePlayback {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        if let Some(transfer) = &self.transfer {
            transfer.close();
        }
    }
}

impl Backend {
    /// Keep the guard in the player even while the worker is still opening it.
    pub fn prepare_movie(&self, stream: MovieStream) -> (MoviePlayback, Opener) {
        let closed = Arc::new(AtomicBool::new(false));
        let links = Arc::new(media::MovieLinks::default());
        let (transfer, open): (_, Opener) = match stream.0 {
            Source::Video(url, playlist) => {
                let (backend, closed, links) = (self.clone(), closed.clone(), links.clone());
                let open = Box::new(move || {
                    if closed.load(Ordering::Acquire) {
                        return Err("Stream cancelled.".into());
                    }
                    backend
                        .media()
                        .movie(&url, playlist, &links)
                        .map_err(|_| "Could not open this film stream.".into())
                });
                (None, open)
            }
            Source::Peer(source) => match peers() {
                Some(peers) => {
                    let (transfer, open) = peers.open(self, source);
                    (Some(transfer), open)
                }
                None => (
                    None,
                    Box::new(|| Err("P2P film streams aren't installed.".into())),
                ),
            },
        };
        let guard = MoviePlayback {
            closed,
            captions: stream.1,
            transfer,
            _links: links,
        };
        (guard, open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Temp;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn head(url: &str) -> String {
        let url = url::Url::parse(url).unwrap();
        let addr = format!("127.0.0.1:{}", url.port().unwrap());
        let mut client = TcpStream::connect(&addr).unwrap();
        write!(
            client,
            "GET {} HTTP/1.1\r\nHost: {addr}\r\n\r\n",
            url.path()
        )
        .unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn only_validated_streams_and_none_between_peers_without_the_module() {
        for bad in [
            "file:///tmp/film",
            "http://example.org/a",
            "https://127.0.0.1/a",
            "https://localhost/a",
            "magnet:?xt=urn:btih:0123456789012345678901234567890123456789",
            "https://example.org/film.torrent",
        ] {
            assert!(MovieStream::parse(bad, false).is_none(), "{bad}");
        }
        let tmp = Temp::new();
        let backend = tmp.open();
        for ext in ["mp4", "m3u8"] {
            let video =
                MovieStream::parse(&format!("https://example.org/film.{ext}"), true).unwrap();
            assert!(!video.is_p2p());
            let (guard, open) = backend.prepare_movie(video.clone());
            let url = open().unwrap();
            assert!(url.starts_with("http://127.0.0.1:") && url.ends_with(ext));
            drop(guard);
            assert!(head(&url).starts_with("HTTP/1.1 404"));
            let (guard, open) = backend.prepare_movie(video);
            drop(guard);
            assert_eq!(open().unwrap_err(), "Stream cancelled.");
        }
    }
}

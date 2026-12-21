//! Caption sources for a single movie. Only small, checked text reaches mpv.
//! No torrent filename or catalogue URL is passed to the player.
use super::*;
use std::sync::Weak;

pub(super) const LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Remote {
    url: String,
    label: String,
    lang: String,
}

#[derive(Clone)]
pub(super) struct Sidecar {
    pub index: usize,
    len: u64,
    label: String,
}

impl Sidecar {
    pub fn new(index: usize, path: &Path, len: u64) -> Self {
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

#[derive(Clone)]
enum Location {
    Peer(Weak<OnceLock<Torrent>>, Sidecar),
    Remote(String),
}

#[derive(Clone)]
pub struct MovieSubtitle {
    pub label: String,
    pub lang: String,
    location: Location,
}

impl MovieStream {
    pub fn add_subtitle(&mut self, url: &str, label: &str, lang: &str) {
        if self.1.len() >= 32 || self.1.iter().any(|s| s.url == url) || net::validate(url).is_err()
        {
            return;
        }
        self.1.push(Remote {
            url: url.into(),
            label: label.chars().take(80).collect(),
            lang: lang.chars().take(16).collect(),
        });
    }
}

impl MoviePlayback {
    pub fn subtitles(&self) -> Vec<MovieSubtitle> {
        let mut out = Vec::new();
        if let Some(torrent) = self._transfer.get() {
            for sub in &torrent.captions {
                let lang = sub.label.rsplit([' ', '_', '-']).next().unwrap_or_default();
                out.push(MovieSubtitle {
                    label: sub.label.clone(),
                    lang: lang.into(),
                    location: Location::Peer(Arc::downgrade(&self._transfer), sub.clone()),
                });
            }
        }
        out.extend(self.captions.iter().map(|s| MovieSubtitle {
            label: s.label.clone(),
            lang: s.lang.clone(),
            location: Location::Remote(s.url.clone()),
        }));
        out
    }
}

impl MovieSubtitle {
    pub fn remote(&self) -> bool {
        matches!(self.location, Location::Remote(_))
    }

    /// Run off the UI thread after selection. The playback guard cancels
    /// peer reads even if the transfer is waiting on a missing piece.
    pub fn text(&self) -> Result<String> {
        let data = match &self.location {
            Location::Remote(url) => net::bytes(url, "", LIMIT)?,
            Location::Peer(weak, sidecar) => {
                let slot = weak.upgrade().context("Film closed")?;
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
                let bytes = completed.context("Subtitle timed out")?;
                bytes?
            }
        };
        caption_text(data)
    }
}

fn caption_text(data: Vec<u8>) -> Result<String> {
    ensure!(
        data.len() as u64 <= LIMIT && !data.contains(&0),
        "Invalid subtitle"
    );
    let text = String::from_utf8(data)?;
    let mut lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let first = lines.next().context("Empty subtitle")?;
    let cue = if first.bytes().all(|c| c.is_ascii_digit()) {
        lines.next().unwrap_or_default()
    } else {
        first
    };
    let timed = cue.split_once("-->").is_some_and(|(start, end)| {
        [start, end].iter().all(|s| {
            let time = s.trim();
            time.contains(':')
                && time.len() <= 16
                && time
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b':' | b',' | b'.'))
        })
    });
    ensure!(
        first.split_whitespace().next() == Some("WEBVTT") || timed,
        "Expected WebVTT or SubRip"
    );
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_captions_require_public_https_and_are_not_fetched_on_open() {
        let mut source = MovieStream::parse("https://example.org/film.mp4", false).unwrap();
        for url in [
            "file:///etc/hosts",
            "http://example.org/file",
            "https://127.0.0.1/cc",
            "https://[::1]/cc",
            "https://example.org:8080/cc",
            "https://user:pass@example.org/cc",
        ] {
            source.add_subtitle(url, "Invalid", "en");
        }
        assert!(source.1.is_empty());
        source.add_subtitle("https://example.org/file.vtt", "English", "en");
        source.add_subtitle("https://example.org/file.vtt", "Duplicate", "en");
        let guard = MoviePlayback {
            captions: source.1,
            stop: CancellationToken::new(),
            _transfer: Default::default(),
            _links: Default::default(),
        };
        let tracks = guard.subtitles();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].label, "English");
        assert!(tracks[0].remote());
    }

    #[test]
    fn only_small_text_captions() {
        for s in [
            "1\r\n00:00:00,000 --> 00:00:02,100\r\nHello",
            "\u{feff}WEBVTT\n\n00:01.000 --> 00:03.000\nHello",
        ] {
            assert!(caption_text(s.as_bytes().to_vec()).is_ok());
        }
        for s in [
            "",
            "WEBVTT\0",
            "#EXTM3U\nhttps://example.org",
            "<html>error</html>",
            "1\nwrong --> cue",
        ] {
            assert!(caption_text(s.as_bytes().to_vec()).is_err());
        }
        assert!(caption_text(vec![b'x'; LIMIT as usize + 1]).is_err());
    }
}

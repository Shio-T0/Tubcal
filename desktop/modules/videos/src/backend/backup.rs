//! A track an optional public service offered. The relay serves it as one file.
use super::*;
use std::net::TcpStream;

// An API listing doesn't guarantee the media URL works. Try encodings on
// the first request only. Later byte ranges must refer to the same file.
pub struct BackupTrack {
    pub urls: Vec<String>,
    selected: Mutex<Option<usize>>,
}
impl BackupTrack {
    pub fn new<'a>(candidates: impl Iterator<Item = &'a str>) -> Result<Self> {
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
impl media::Track for BackupTrack {
    fn serve(&self, to: &mut TcpStream, asked: &media::Request) -> Result<()> {
        let range = if asked.range.is_empty() {
            "bytes=0-"
        } else {
            &asked.range
        };
        let response = self.open(|url| {
            let response = net::get(url, "", Some(range))?;
            let mime = response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            ensure!(
                matches!(response.status().as_u16(), 200 | 206)
                    && response.body().content_length() != Some(0)
                    && (mime.starts_with("audio/")
                        || mime.starts_with("video/")
                        || mime.starts_with("application/octet-stream")),
                "Unexpected media response."
            );
            Ok(response)
        })?;
        media::send_media(to, asked.head, response)
    }
}

#[cfg(test)]
thread_local! {
    static MADE: std::cell::RefCell<HashMap<String, Vec<String>>> = Default::default();
}
/// The address the player gets for the first of `urls` that plays.
pub fn track<'a>(relay: &media::Relay, urls: impl Iterator<Item = &'a str>) -> Result<String> {
    let track = Arc::new(BackupTrack::new(urls)?);
    let local = relay.add(track.clone(), "media")?;
    #[cfg(test)]
    MADE.with(|m| m.borrow_mut().insert(local.clone(), track.urls.clone()));
    Ok(local)
}
/// Which addresses a local one stands for.
#[cfg(test)]
pub fn urls_of(local: &str) -> Vec<String> {
    MADE.with(|m| m.borrow()[local].clone())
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
}

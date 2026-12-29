//! Asking podcast hosts for feeds, audio and the small files beside them.
//!
//! Audio usually sits behind a chain of measuring services, some of them plain
//! http, so this is roomier than `net`: http is allowed and up to twelve
//! redirects are followed. What it keeps is the rule about where a connection
//! may go. Every address a feed names is resolved and refused unless it's on
//! the open internet, on each hop. The one exception is the host of a feed you
//! added yourself: a podcast server at home may serve its own episodes.
use super::*;
use ureq::ResponseExt;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};
use url::Url;

const AGENT: &str = "Tubcal (podcast player)";
/// The Daily's feed is 20 MB; a few are bigger.
const FEED_MAX: u64 = 80 * 1024 * 1024;

#[derive(Debug, Default)]
struct Guard {
    inner: DefaultResolver,
    home: Option<String>,
}
impl Resolver for Guard {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.inner.resolve(uri, config, timeout)?;
        let at_home = self.home.is_some() && uri.host() == self.home.as_deref();
        if addrs.is_empty() || (!at_home && addrs.iter().any(|a| !net::public(a.ip()))) {
            return Err(ureq::Error::Io(std::io::ErrorKind::PermissionDenied.into()));
        }
        Ok(addrs)
    }
}

fn agent(home: Option<&str>) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .max_redirects(12)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(120)))
        .timeout_per_read(Some(Duration::from_secs(25)))
        .user_agent(AGENT)
        .build();
    ureq::Agent::with_parts(
        config,
        DefaultConnector::default(),
        Guard {
            inner: Default::default(),
            home: home.map(str::to_owned),
        },
    )
}

/// One agent for the open internet, so its connections are reused. A server at
/// home gets its own.
fn with_agent<T>(home: Option<&str>, f: impl FnOnce(&ureq::Agent) -> T) -> T {
    static OPEN: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| agent(None));
    match home {
        None => f(&OPEN),
        Some(_) => f(&agent(home)),
    }
}

/// A web address with no name and password in it.
pub fn web(address: &str) -> Option<Url> {
    let address = address.trim();
    if address.len() > 8192 {
        return None;
    }
    let u = Url::parse(address).ok()?;
    (matches!(u.scheme(), "http" | "https")
        && u.host_str().is_some_and(|h| !h.is_empty())
        && u.username().is_empty()
        && u.password().is_none())
    .then_some(u)
}

pub fn host(address: &str) -> Option<String> {
    web(address)?.host_str().map(str::to_owned)
}

fn trouble(e: ureq::Error) -> anyhow::Error {
    let words = match e {
        ureq::Error::Timeout(_) => "The podcast's host took too long to answer.",
        ureq::Error::HostNotFound => "No host answers to that name.",
        ureq::Error::TooManyRedirects => "The podcast's host sent the request in circles.",
        ureq::Error::Io(ref io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
            "That address isn't on the open internet."
        }
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
            "A secure connection to the podcast's host couldn't be made."
        }
        ureq::Error::BodyExceedsLimit(_) => "The file is too big.",
        _ => "The podcast's host couldn't be reached.",
    };
    anyhow::anyhow!(words)
}

fn refusal(status: u16) -> anyhow::Error {
    match status {
        401 | 403 => anyhow::anyhow!("The podcast's host won't let Tubcal in ({status})."),
        404 | 410 => anyhow::anyhow!("There's no longer anything at that address."),
        429 => anyhow::anyhow!("The podcast's host is limiting requests. Try again later."),
        500..=599 => anyhow::anyhow!("The podcast's host is having trouble ({status})."),
        _ => anyhow::anyhow!("The podcast's host answered {status}."),
    }
}

pub struct Feed {
    /// Nothing changed since the last look; `body` is empty.
    pub same: bool,
    pub url: String,
    pub etag: String,
    pub modified: String,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// A show's feed, unless it's still as `etag` and `modified` say.
pub fn feed(address: &str, home: Option<&str>, etag: &str, modified: &str) -> Result<Feed> {
    let u = web(address).ok_or_else(|| anyhow::anyhow!("That isn't a web address."))?;
    with_agent(home, |a| {
        let mut req = a.get(u.as_str()).header(
            "Accept",
            "application/rss+xml, application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.6, */*;q=0.5",
        );
        if !etag.is_empty() {
            req = req.header("If-None-Match", etag);
        }
        if !modified.is_empty() {
            req = req.header("If-Modified-Since", modified);
        }
        let mut r = req.call().map_err(trouble)?;
        let status = r.status().as_u16();
        let head = |name: &str| {
            let v = r.headers().get(name).and_then(|v| v.to_str().ok());
            v.unwrap_or_default().to_owned()
        };
        let mut out = Feed {
            same: status == 304,
            url: r.get_uri().to_string(),
            etag: head("etag"),
            modified: head("last-modified"),
            content_type: head("content-type"),
            body: Vec::new(),
        };
        if out.same {
            return Ok(out);
        }
        if !r.status().is_success() {
            return Err(refusal(status));
        }
        let body = r.body_mut().with_config().limit(FEED_MAX);
        out.body = body.read_to_vec().map_err(trouble)?;
        Ok(out)
    })
}

/// A transcript, a chapter list, the directory's answer.
pub fn small(address: &str, home: Option<&str>, max: u64) -> Result<(String, Vec<u8>)> {
    let u = web(address).ok_or_else(|| anyhow::anyhow!("That isn't a web address."))?;
    with_agent(home, |a| {
        let mut r = a.get(u.as_str()).call().map_err(trouble)?;
        if !r.status().is_success() {
            return Err(refusal(r.status().as_u16()));
        }
        let kind = r.headers().get("content-type");
        let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or_default();
        let kind = kind.to_owned();
        let body = r.body_mut().with_config().limit(max);
        Ok((kind, body.read_to_vec().map_err(trouble)?))
    })
}

/// An episode's audio, from `range` on. The answer can take as long as the
/// episode: only silence on the line ends it.
pub fn audio(
    address: &str,
    home: Option<&str>,
    range: &str,
) -> Result<ureq::http::Response<ureq::Body>> {
    let u = web(address).ok_or_else(|| anyhow::anyhow!("That isn't a web address."))?;
    with_agent(home, |a| {
        let mut req = a
            .get(u.as_str())
            .header("Accept", "audio/*, video/*;q=0.8, */*;q=0.5")
            .header("Accept-Encoding", "identity")
            .config()
            .timeout_global(Some(Duration::from_secs(12 * 3600)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build();
        if !range.is_empty() {
            req = req.header("Range", range);
        }
        let r = req.call().map_err(trouble)?;
        if !r.status().is_success() {
            return Err(refusal(r.status().as_u16()));
        }
        let kind = r.headers().get("content-type");
        let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or_default();
        ensure!(
            !kind.starts_with("text/html"),
            "The podcast's host sent a web page instead of the episode."
        );
        Ok(r)
    })
}

/// An episode as the player reads it, in parts. The redirects are followed
/// once: later parts come from the file the first one came from, since hosts
/// that put ads in make a new file for each visitor.
pub struct Track {
    url: String,
    home: Option<String>,
    settled: Mutex<Option<String>>,
}
impl Track {
    pub fn new(url: &str, home: Option<String>) -> Self {
        Self {
            url: url.into(),
            home,
            settled: Mutex::default(),
        }
    }
    pub fn open(&self, range: &str) -> Result<ureq::http::Response<ureq::Body>> {
        let home = self.home.as_deref();
        let settled = self.settled.lock().unwrap().clone();
        if let Some(at) = settled
            && let Ok(r) = audio(&at, home, range)
        {
            return Ok(r);
        }
        let r = audio(&self.url, home, range)?;
        *self.settled.lock().unwrap() = Some(r.get_uri().to_string());
        Ok(r)
    }
}

impl media::Track for Track {
    fn serve(&self, to: &mut std::net::TcpStream, asked: &media::Request) -> Result<()> {
        let response = self.open(&asked.range)?;
        media::send_media(to, asked.head, response)
    }
    fn lasting(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_without_credentials() {
        assert!(web("https://example.org/a.mp3").is_some());
        assert!(web(" http://example.org/a.mp3 ").is_some());
        for bad in [
            "file:///etc/passwd",
            "https://me:pw@example.org/",
            "feed.xml",
            "",
        ] {
            assert!(web(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_feed_can_only_name_the_open_internet_or_its_own_host() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0; 2048];
            let n = s.read(&mut buf).unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi")
                .unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        let address = format!("http://127.0.0.1:{port}/a.mp3");
        let refused = audio(&address, None, "").unwrap_err().to_string();
        assert!(refused.contains("open internet"), "{refused}");
        let other = audio(&address, Some("podcasts.example"), "").unwrap_err();
        assert!(other.to_string().contains("open internet"));
        let mut ok = audio(&address, Some("127.0.0.1"), "bytes=0-").unwrap();
        assert_eq!(ok.body_mut().read_to_string().unwrap(), "hi");
        let asked = server.join().unwrap().to_ascii_lowercase();
        assert!(asked.contains("range: bytes=0-") && asked.contains("identity"));
    }
}

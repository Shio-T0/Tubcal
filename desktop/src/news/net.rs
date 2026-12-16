//! The News room's way out. Everything else in the app talks only to the local
//! Tubcal server; the news is read by the app itself, straight from the sites.
//!
//! Two kinds of address:
//! - A feed you added: fetched wherever it is, your own network included (a
//!   feed on a box at home is a fine thing to read).
//! - An address a feed named (an article page to read): fetched only when
//!   every address its host resolves to is public, and then from the address
//!   that was checked, redirects included. A feed can't point the app at a
//!   printer or a router on your network.
//!
//! No cookies are kept or sent. A proxy in the environment is used as given
//! (what goes through it is the proxy's business).

use std::io::Read;
use ureq::ResponseExt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// Biggest feed and page the app reads.
const FEED_MAX: u64 = 12 * 1024 * 1024;
const PAGE_MAX: u64 = 8 * 1024 * 1024;

const FEED_AGENT: &str = concat!("Tubcal/", env!("CARGO_PKG_VERSION"), " (feed reader)");
// article pages are asked for as a common browser does: many sites answer
// anything else with a wall
const PAGE_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";

/// Whether an address is on the open internet: not this computer, not the
/// local network, not a reserved or shared range.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00          // unique local
                || (s[0] & 0xffc0) == 0xfe80          // link-local
                || (s[0] & 0xffc0) == 0xfec0          // site-local (old)
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                || (s[0] == 0x0064 && s[1] == 0xff9b) // NAT64: an IPv4 address inside
                || s[0] == 0x2002                     // 6to4: likewise
                || v6 == Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 1))
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64)  // shared (CGNAT)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] & 0xfe) == 18)  // benchmarking
        || o[0] >= 240)
}

/// Resolves as usual, then refuses a host with any address that isn't public.
/// ureq connects to the addresses returned here, so the check holds for the
/// connection itself (a name can't resolve one way for the check and another
/// for the connection).
#[derive(Debug, Default)]
struct PublicOnly {
    inner: DefaultResolver,
}

impl Resolver for PublicOnly {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.inner.resolve(uri, config, timeout)?;
        // through a proxy, the name resolved here is the proxy's own
        if config.proxy().is_some() {
            return Ok(addrs);
        }
        let all: Vec<SocketAddr> = addrs.iter().copied().collect();
        if all.is_empty() || all.iter().any(|a| !public(a.ip())) {
            return Err(ureq::Error::Io(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "not on the open internet")));
        }
        Ok(addrs)
    }
}

fn config(agent: &str, secs: u64) -> ureq::config::Config {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(secs)))
        .max_redirects(6)
        .user_agent(agent)
        .accept("*/*")
        .build()
}

fn feeds() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| config(FEED_AGENT, 25).into())
}

fn pages() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| ureq::Agent::with_parts(config(PAGE_AGENT, 25), DefaultConnector::default(), PublicOnly::default()))
}

pub struct Got {
    pub status: u16,
    /// Where it ended up, after redirects.
    pub url: String,
    pub content_type: String,
    pub etag: String,
    pub modified: String,
    pub body: Vec<u8>,
}

/// Only web addresses, and nothing with a name and password in it.
pub fn web_address(s: &str) -> Option<url::Url> {
    let u = url::Url::parse(s.trim()).ok()?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none_or(str::is_empty) || !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    Some(u)
}

fn words_for(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "The site took too long to answer.".into(),
        ureq::Error::HostNotFound => "No site answers to that name.".into(),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => "That address isn't on the open internet.".into(),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => "The site refused the connection.".into(),
        ureq::Error::TooManyRedirects => "The site sent the request round in circles.".into(),
        ureq::Error::Tls(_) => "The site's secure connection couldn't be set up.".into(),
        ureq::Error::BodyExceedsLimit(_) => "It's too big to read.".into(),
        _ => "The site couldn't be reached.".into(),
    }
}

fn status_words(status: u16) -> String {
    match status {
        401 | 403 => "The site won't let Tubcal in.".into(),
        404 | 410 => "There's nothing at that address any more.".into(),
        429 => "The site asks Tubcal to come back later.".into(),
        500..=599 => format!("The site is having trouble ({status})."),
        _ => format!("The site answered {status}."),
    }
}

fn get(agent: &ureq::Agent, url: &str, accept: &str, etag: &str, modified: &str, max: u64) -> Result<Got, String> {
    let u = web_address(url).ok_or("That isn't a web address.")?;
    let mut req = agent.get(u.as_str()).header("Accept", accept).header("Accept-Language", "en, *;q=0.5");
    if !etag.is_empty() {
        req = req.header("If-None-Match", etag);
    }
    if !modified.is_empty() {
        req = req.header("If-Modified-Since", modified);
    }
    let mut resp = req.call().map_err(|e| words_for(&e))?;
    let status = resp.status().as_u16();
    let head = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let content_type = head("content-type");
    let etag = head("etag");
    let modified = head("last-modified");
    let final_url = resp.get_uri().to_string();
    if status == 304 {
        return Ok(Got { status, url: final_url, content_type, etag, modified, body: Vec::new() });
    }
    if !(200..300).contains(&status) {
        return Err(status_words(status));
    }
    let mut body = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(max + 1)
        .read_to_end(&mut body)
        .map_err(|_| "The answer broke off.".to_string())?;
    if body.len() as u64 > max {
        return Err("It's too big to read.".into());
    }
    Ok(Got { status, url: final_url, content_type, etag, modified, body })
}

/// A feed (or a site's page, to find its feed), asking only for what changed
/// since `etag` / `modified`. A 304 comes back with an empty body.
pub fn feed(url: &str, etag: &str, modified: &str) -> Result<Got, String> {
    get(
        feeds(),
        url,
        "application/rss+xml, application/atom+xml, application/feed+json, application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.8, */*;q=0.5",
        etag,
        modified,
        FEED_MAX,
    )
}

/// An article's page: public addresses only.
pub fn page(url: &str) -> Result<Got, String> {
    get(pages(), url, "text/html, application/xhtml+xml;q=0.9, */*;q=0.5", "", "", PAGE_MAX)
}

/// A page's text, in whatever encoding it declares (the header, then a
/// `<meta charset>` near the top), UTF-8 otherwise.
pub fn html_text(got: &Got) -> String {
    let from_header = got
        .content_type
        .split(';')
        .filter_map(|p| p.trim().strip_prefix("charset="))
        .next()
        .map(|c| c.trim_matches('"').to_string());
    let sniffed = || {
        let head = String::from_utf8_lossy(&got.body[..got.body.len().min(4096)]).to_ascii_lowercase();
        let at = head.find("charset=")?;
        let rest = head[at + 8..].trim_start_matches(['"', '\'']);
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
        Some(rest[..end].to_string())
    };
    let label = from_header.or_else(sniffed).unwrap_or_default();
    let enc = encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    let (text, _, _) = enc.decode(&got.body);
    text.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_addresses() {
        for ip in ["8.8.8.8", "1.1.1.1", "2606:4700::1111", "151.101.1.69"] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "127.0.0.1", "10.0.0.1", "192.168.1.1", "172.16.5.4", "169.254.169.254", "100.64.0.1", "0.0.0.0", "255.255.255.255", "224.0.0.1",
            "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "::ffff:192.168.0.1", "64:ff9b::7f00:1", "2002:7f00:1::",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn web_addresses_only() {
        assert!(web_address("https://news.ycombinator.com/rss").is_some());
        assert!(web_address(" http://example.com/feed ").is_some());
        assert!(web_address("file:///etc/passwd").is_none());
        assert!(web_address("javascript:alert(1)").is_none());
        assert!(web_address("https://user:pw@example.com/").is_none());
        assert!(web_address("feed.xml").is_none());
    }
}

/// A mail's one-click unsubscribe (RFC 8058): one POST to the address the
/// mail named, only on the open internet. Returns the status.
pub fn post_one_click(url: &str) -> Result<u16, String> {
    let u = web_address(url).filter(|u| u.scheme() == "https").ok_or_else(|| "That unsubscribe address isn't a secure web address.".to_string())?;
    match pages().post(u.as_str()).send_form([("List-Unsubscribe", "One-Click")]) {
        Ok(r) => Ok(r.status().as_u16()),
        Err(ureq::Error::Io(e)) if e.kind() == std::io::ErrorKind::PermissionDenied => Err("That unsubscribe address isn't on the open internet.".into()),
        Err(_) => Err("The sender's site didn't answer.".into()),
    }
}

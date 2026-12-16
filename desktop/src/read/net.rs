//! The Read room's way out. Like News and Films, it reads its sources itself,
//! not through the Tubcal server: MANGA Plus, WEBTOON, Royal Road, Archive of
//! Our Own, Syosetu and Kakuyomu. Only AniList (your list) goes through the
//! server, which holds the account.
//!
//! Every request says what it is: `Tubcal/<version> (reader; <the project's
//! page>)`. That's also what lets it in where a site checks for browsers
//! (Royal Road answers a program that claims to be Firefox with a challenge
//! page, and a program that names itself with the chapter). No cookies are
//! kept; the few a site needs to show a page at all (WEBTOON's age gate) are
//! sent as they are.
//!
//! Each site gets its own pace: requests to one host start a set time apart
//! (Archive of Our Own, which asks for patience, 5 s; the rest about a
//! second), and when a site says "too many" (429, 503 with Retry-After)
//! nothing more goes to it until the pause it asked for is over. Pictures
//! (pages and covers) are fetched four at a time without the pause.
//!
//! Answers are kept on disk (`read/` in the cache folder) for as long as each
//! call says; when a site can't be reached, an older copy is used instead of
//! nothing.

use crate::local::cache_dir;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MINUTE: i64 = 60;
pub const HOUR: i64 = 3600;
pub const DAY: i64 = 86400;

const PAGE_MAX: u64 = 16 * 1024 * 1024;
const PICTURE_MAX: u64 = 24 * 1024 * 1024;

pub fn user_agent() -> String {
    format!("Tubcal/{} (reader; https://github.com/Shio-T0/Tubcal)", env!("CARGO_PKG_VERSION"))
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(60)))
            .max_redirects(5)
            .user_agent(user_agent())
            .build()
            .into()
    })
}

/// The hosts the room reads, and how far apart requests to each start.
fn spacing(host: &str) -> Option<Duration> {
    let ms = match host {
        "jumpg-webapi.tokyo-cdn.com" => 900,
        "www.webtoons.com" | "m.webtoons.com" => 700,
        "www.royalroad.com" => 1200,
        "archiveofourown.org" => 5000,
        "api.syosetu.com" | "ncode.syosetu.com" => 1000,
        "kakuyomu.jp" => 1000,
        _ => return None,
    };
    Some(Duration::from_millis(ms))
}

/// The picture hosts the room fetches from itself (the sources' own, which
/// want their own headers or aren't on the server's list).
pub fn is_picture_host(url: &str) -> bool {
    let host = host_of(url);
    host.ends_with(".tokyo-cdn.com")
        || host == "webtoon-phinf.pstatic.net"
        || host == "webtoons-static.pstatic.net"
        || host == "swebtoon-phinf.pstatic.net"
        || host == "www.royalroadcdn.com"
        || host.ends_with(".kakuyomu.jp")
        || url.starts_with("mplus:")
}

pub fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default()
}

// ── taking turns ────────────────────────────────────────────────────────────

#[derive(Default)]
struct Gates {
    last: HashMap<String, Instant>,
    paused: HashMap<String, Instant>,
    pictures: usize,
}

static GATES: Mutex<Option<Gates>> = Mutex::new(None);
static TURN: Condvar = Condvar::new();

fn site_name(host: &str) -> &'static str {
    match host {
        "jumpg-webapi.tokyo-cdn.com" => "MANGA Plus",
        "www.webtoons.com" | "m.webtoons.com" => "WEBTOON",
        "www.royalroad.com" => "Royal Road",
        "archiveofourown.org" => "Archive of Our Own",
        "api.syosetu.com" | "ncode.syosetu.com" => "Syosetu",
        "kakuyomu.jp" => "Kakuyomu",
        _ => "The site",
    }
}

/// Wait for this host's turn. Err while it has asked for a pause.
fn enter(host: &str) -> Result<(), String> {
    let Some(gap) = spacing(host) else { return Ok(()) };
    let mut g = GATES.lock().unwrap();
    loop {
        let gates = g.get_or_insert_with(Gates::default);
        if let Some(until) = gates.paused.get(host).copied() {
            if Instant::now() < until {
                let secs = until.saturating_duration_since(Instant::now()).as_secs() + 1;
                return Err(format!("{} asked Tubcal to slow down. Try again in {secs} s.", site_name(host)));
            }
        }
        let wait = gates.last.get(host).map(|t| gap.saturating_sub(t.elapsed())).unwrap_or_default();
        if wait.is_zero() {
            gates.last.insert(host.to_string(), Instant::now());
            return Ok(());
        }
        g = TURN.wait_timeout(g, wait).unwrap().0;
    }
}

fn pause(host: &str, secs: u64) {
    let mut g = GATES.lock().unwrap();
    g.get_or_insert_with(Gates::default).paused.insert(host.to_string(), Instant::now() + Duration::from_secs(secs.clamp(5, 300)));
}

fn picture_turn() {
    let mut g = GATES.lock().unwrap();
    loop {
        let gates = g.get_or_insert_with(Gates::default);
        if gates.pictures < 4 {
            gates.pictures += 1;
            return;
        }
        g = TURN.wait(g).unwrap();
    }
}

fn picture_done() {
    let mut g = GATES.lock().unwrap();
    if let Some(gates) = g.as_mut() {
        gates.pictures = gates.pictures.saturating_sub(1);
    }
    TURN.notify_all();
}

// ── one request ─────────────────────────────────────────────────────────────

pub struct Req<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub accept: &'a str,
}

impl<'a> Req<'a> {
    pub fn get(url: &'a str) -> Req<'a> {
        Req { url, headers: &[], accept: "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8" }
    }
}

fn words_for(e: &ureq::Error, site: &str) -> String {
    match e {
        ureq::Error::Timeout(_) => format!("{site} took too long to answer."),
        ureq::Error::HostNotFound => format!("{site} can't be reached: is this computer online?"),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => format!("{site} refused the connection."),
        ureq::Error::Tls(_) => format!("{site}'s secure connection couldn't be set up."),
        ureq::Error::BodyExceedsLimit(_) => "It's too big to read.".into(),
        _ => format!("{site} couldn't be reached."),
    }
}

fn status_words(status: u16, site: &str) -> String {
    match status {
        401 | 403 => format!("{site} won't let Tubcal in just now."),
        404 | 410 => format!("{site} has nothing at that address any more."),
        429 => format!("{site} asked Tubcal to slow down. Try again in a minute."),
        500..=599 => format!("{site} is having trouble ({status})."),
        _ => format!("{site} answered {status}."),
    }
}

/// The bytes at an address, waiting for the host's turn first.
pub fn fetch(req: &Req, max: u64) -> Result<Vec<u8>, String> {
    let host = host_of(req.url);
    if host.is_empty() || !req.url.starts_with("https://") {
        return Err("That isn't a web address the room reads.".into());
    }
    let site = site_name(&host);
    enter(&host)?;
    let mut r = agent().get(req.url).header("Accept", req.accept).header("Accept-Language", "en, ja;q=0.8, *;q=0.5");
    for (k, v) in req.headers {
        r = r.header(*k, *v);
    }
    let mut resp = r.call().map_err(|e| words_for(&e, site))?;
    let status = resp.status().as_u16();
    if status == 429 || status == 503 {
        let after = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(60);
        pause(&host, after);
        // AO3 answers programs that say what they are from servers of their own
        let body = resp.body_mut().with_config().limit(8192).read_to_string().unwrap_or_default();
        if body.contains("bot servers") {
            return Err(format!("{site} is too busy to answer programs like Tubcal just now. Try again in a few minutes."));
        }
        return Err(status_words(429, site));
    }
    if !(200..300).contains(&status) {
        return Err(status_words(status, site));
    }
    resp.body_mut().with_config().limit(max).read_to_vec().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(_) => "It's too big to read.".to_string(),
        _ => format!("{site}'s answer broke off."),
    })
}

/// A page's text (UTF-8, as every source sends).
pub fn text(req: &Req) -> Result<String, String> {
    let b = fetch(req, PAGE_MAX)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

pub fn json(req: &Req) -> Result<Value, String> {
    let b = fetch(req, PAGE_MAX)?;
    serde_json::from_slice(&b).map_err(|_| format!("{} sent something Tubcal can't read.", site_name(&host_of(req.url))))
}

pub fn bytes(req: &Req) -> Result<Vec<u8>, String> {
    fetch(req, PAGE_MAX)
}

/// A picture: four at a time. `mplus:` pictures are MANGA Plus's pages,
/// which come scrambled and are put right here (see `mangaplus::page`).
pub fn picture(url: &str) -> Result<Vec<u8>, String> {
    if let Some(rest) = url.strip_prefix("mplus:") {
        picture_turn();
        let got = super::mangaplus::page(rest);
        picture_done();
        return got;
    }
    if !is_picture_host(url) {
        return Err("Not one of the room's picture hosts.".into());
    }
    let host = host_of(url);
    let referer = if host.contains("webtoon") { "https://www.webtoons.com/" } else { "" };
    picture_turn();
    let mut r = agent().get(url).header("Accept", "image/avif,image/webp,image/png,image/jpeg,image/*;q=0.8");
    if !referer.is_empty() {
        r = r.header("Referer", referer);
    }
    let got = r.call();
    let out = match got {
        Ok(mut resp) => {
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                resp.body_mut().with_config().limit(PICTURE_MAX).read_to_vec().map_err(|_| "The picture was cut short.".to_string())
            } else {
                Err(format!("The picture's host answered {status}."))
            }
        }
        Err(_) => Err("The picture couldn't be fetched.".into()),
    };
    picture_done();
    out
}

/// For MANGA Plus's scrambled pages: the bytes with the headers it wants.
pub fn picture_with(url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut r = agent().get(url).header("Accept", "image/*");
    for (k, v) in headers {
        r = r.header(*k, *v);
    }
    let mut resp = r.call().map_err(|_| "The page couldn't be fetched.".to_string())?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("MANGA Plus answered {status} for the page."));
    }
    resp.body_mut().with_config().limit(PICTURE_MAX).read_to_vec().map_err(|_| "The page was cut short.".to_string())
}

// ── kept answers ────────────────────────────────────────────────────────────

fn disk_path(key: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    let name: String = h.finalize().iter().take(20).map(|b| format!("{b:02x}")).collect();
    cache_dir().join("read").join(format!("{name}.json"))
}

static MEM: Mutex<Option<HashMap<String, (i64, Value)>>> = Mutex::new(None);

fn kept(key: &str) -> Option<(i64, Value)> {
    if let Some(hit) = MEM.lock().unwrap().as_ref().and_then(|m| m.get(key).cloned()) {
        return Some(hit);
    }
    let raw = std::fs::read(disk_path(key)).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let at = v.get("at")?.as_i64()?;
    let body = v.get("body")?.clone();
    remember(key, at, &body);
    Some((at, body))
}

fn remember(key: &str, at: i64, body: &Value) {
    let mut g = MEM.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 600 {
        m.clear();
    }
    m.insert(key.to_string(), (at, body.clone()));
}

pub fn put(key: &str, body: &Value) {
    let at = crate::fmt::now();
    remember(key, at, body);
    let path = disk_path(key);
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
            }
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let tmp = path.with_extension(format!("tmp{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            if std::fs::write(&tmp, serde_json::to_vec(&json!({ "at": at, "body": body })).unwrap_or_default()).is_ok() && std::fs::rename(&tmp, &path).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

/// What `fetch` gives, kept for `ttl` seconds under `key`. When it fails, a
/// copy of any age is better than nothing.
pub fn cached(key: &str, ttl: i64, fetch: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
    let old = kept(key);
    if let Some((at, body)) = &old {
        if crate::fmt::now() - at < ttl {
            return Ok(body.clone());
        }
    }
    match fetch() {
        Ok(v) => {
            put(key, &v);
            Ok(v)
        }
        Err(e) => match old {
            Some((_, body)) => Ok(body),
            None => Err(e),
        },
    }
}

/// Drop what's kept a month after it was fetched (at start, off the
/// interface thread). Chapters you've read are fetched again if you go back.
pub fn prune() {
    std::thread::spawn(|| {
        let Ok(entries) = std::fs::read_dir(cache_dir().join("read")) else { return };
        for e in entries.flatten() {
            let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 30 * 86400);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hosts_only() {
        assert!(is_picture_host("https://webtoon-phinf.pstatic.net/x.jpg"));
        assert!(is_picture_host("https://jumpg-assets3.tokyo-cdn.com/secure/x.jpg"));
        assert!(is_picture_host("mplus:abc"));
        assert!(!is_picture_host("https://example.com/x.jpg"));
        assert!(!is_picture_host("https://evil.example/webtoon-phinf.pstatic.net/x.jpg"));
        assert!(spacing("archiveofourown.org").unwrap() >= Duration::from_secs(5));
        assert!(spacing("example.com").is_none());
    }

    #[test]
    fn only_https() {
        assert!(fetch(&Req::get("http://www.royalroad.com/"), 10).is_err());
        assert!(fetch(&Req::get("file:///etc/passwd"), 10).is_err());
    }
}

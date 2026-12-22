#![recursion_limit = "256"]
//! Private desktop backend. Route names are internal messages. No API socket.
mod anilist;
mod cache;
use cache::Cache;
mod db;
mod episodes;
mod media;
mod movie;
pub use movie::{MoviePlayback, MovieStream, MovieSubtitle};
mod net;
pub use net::{public as public_ip, public_https_agent, video_api as public_video_api};
/// Preflight validation for artwork. The HTTP client also checks DNS results
/// and each redirect before connecting.
pub fn public_media_url(address: &str) -> Option<url::Url> {
    net::validate(address).ok()
}
mod oauth;
pub use oauth::redirect_uri;
pub mod podcasts;
mod youtube;

use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Query = HashMap<String, String>;
trait Params {
    fn arg(&self, key: &str) -> &str;
    fn number(&self, key: &str) -> Option<i64>;
    fn page(&self) -> i64 {
        self.number("page").unwrap_or(1).clamp(1, 10000)
    }
}
impl Params for Query {
    fn arg(&self, key: &str) -> &str {
        self.get(key).map(|s| s.trim()).unwrap_or("")
    }
    fn number(&self, key: &str) -> Option<i64> {
        self.arg(key).parse().ok()
    }
}
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn id(s: &str) -> Result<i64> {
    s.parse::<i32>()
        .ok()
        .filter(|n| *n > 0)
        .map(i64::from)
        .ok_or_else(|| anyhow::anyhow!("Invalid ID."))
}
fn split(path: &str) -> (&str, Query) {
    let (path, q) = path.split_once('?').unwrap_or((path, ""));
    (
        path,
        url::form_urlencoded::parse(q.as_bytes())
            .into_owned()
            .collect(),
    )
}
fn secret() -> Result<String> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Randomness unavailable."))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// A safe display message and, when provided by the service, its retry time.
#[derive(Clone, Debug)]
pub struct ReadError {
    pub message: String,
    pub retry_after: Option<Duration>,
    pub previous_page: Option<Arc<Value>>,
    rate_limited: bool,
}
impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ReadError {}
impl From<anyhow::Error> for ReadError {
    fn from(error: anyhow::Error) -> Self {
        error.downcast::<Self>().unwrap_or_else(|e| Self {
            message: e.to_string(),
            retry_after: None,
            previous_page: None,
            rate_limited: false,
        })
    }
}

#[derive(Clone)]
pub struct Backend(Arc<State>);
struct State {
    db: Mutex<rusqlite::Connection>,
    file: PathBuf,
    anime: Cache,
    videos: Cache,
    youtube_login: youtube::Login,
    youtube_fallback: Mutex<Option<Arc<youtube::Sources>>>,
    media: media::Relay,
    movie_peers: Mutex<tokio_util::sync::CancellationToken>,
    oauth: oauth::Login,
    ytdlp: PathBuf,
    video_locks: Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>,
    private: std::sync::atomic::AtomicBool,
    sync: Mutex<std::collections::HashSet<(i64, i64)>>,
}
impl Backend {
    pub fn open(dir: &Path, ytdlp: PathBuf, private: bool) -> Result<Self, String> {
        let file = dir.join("tubcal.db");
        let db = db::open(&file)
            .map_err(|e| format!("Cannot open the private Tubcal database ({e})."))?;
        Ok(Self(Arc::new(State {
            db: Mutex::new(db),
            file,
            anime: Cache::default(),
            videos: Cache::default(),
            youtube_login: youtube::Login::open(dir),
            youtube_fallback: Mutex::default(),
            media: Default::default(),
            movie_peers: Default::default(),
            video_locks: Default::default(),
            oauth: Default::default(),
            ytdlp,
            private: private.into(),
            sync: Default::default(),
        })))
    }
    pub fn set_private(&self, on: bool) {
        // Serialize the change with history/progress writes already underway.
        let _db = self.db();
        self.0
            .private
            .store(on, std::sync::atomic::Ordering::Release)
    }
    fn private(&self) -> bool {
        self.0.private.load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn get_page(&self, path: &str) -> Result<Value, ReadError> {
        self.dispatch("GET", path, &Value::Null)
            .map_err(ReadError::from)
    }
    pub fn get(&self, path: &str) -> Result<Value, String> {
        self.request("GET", path, &Value::Null)
    }
    pub fn post(&self, path: &str, b: &Value) -> Result<Value, String> {
        self.request("POST", path, b)
    }
    pub fn put(&self, path: &str, b: &Value) -> Result<Value, String> {
        self.request("PUT", path, b)
    }
    pub fn patch(&self, path: &str, b: &Value) -> Result<Value, String> {
        self.request("PATCH", path, b)
    }
    pub fn delete(&self, path: &str) -> Result<Value, String> {
        self.request("DELETE", path, &Value::Null)
    }
    fn request(&self, method: &str, path: &str, b: &Value) -> Result<Value, String> {
        self.dispatch(method, path, b).map_err(|e| e.to_string())
    }
    fn dispatch(&self, method: &str, path: &str, b: &Value) -> Result<Value> {
        ensure!(path.len() <= 65536, "Request too long.");
        let (route, q) = split(path);
        let parts = route
            .trim_start_matches('/')
            .split('/')
            .map(|s| percent_encoding::percent_decode_str(s).decode_utf8())
            .collect::<Result<Vec<_>, _>>()?;
        let refs = parts.iter().map(|s| s.as_ref()).collect::<Vec<&str>>();
        match (method, refs.as_slice()) {
            ("POST", ["refresh"]) => {
                match q.arg("scope") {
                    "anime" => self.0.anime.clear(),
                    "youtube" => self.clear_youtube_cache(),
                    _ => bail!("Unknown scope."),
                }
                Ok(json!({}))
            }
            (_, ["oauth", rest @ ..]) => self.oauth(method, rest, b),
            ("GET", ["anime", "episodes", media]) => self.episodes(id(media)?),
            ("GET", ["anime", "stream", key]) => self.episode_stream(key),
            (_, ["anime", rest @ ..]) => self.anilist(method, rest, &q, b),
            ("GET", ["youtube", "continue"]) => self.resume(),
            ("GET", ["youtube", rest @ ..]) => self.youtube(rest, &q),
            ("GET", ["feed", "youtube"]) => self.feed(false),
            ("POST", ["subscriptions"]) => {
                ensure!(b.s("platform") == "youtube", "Expected a YouTube channel.");
                let channel = self.resolve_channel(b.s("input").trim())?;
                self.subscribe(&channel)
            }
            (_, p) => self.local(method, p, &q, b),
        }
    }
    pub fn bytes(&self, path: &str) -> Result<Vec<u8>, String> {
        let (route, q) = split(path);
        if route != "/img" {
            return Err("Unknown image request.".into());
        }
        let data = net::bytes(q.arg("u"), "", 16 * 1024 * 1024).map_err(|e| e.to_string())?;
        if data.starts_with(b"\xff\xd8\xff")
            || data.starts_with(b"\x89PNG\r\n\x1a\n")
            || data.starts_with(b"GIF8")
            || (data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP"))
        {
            Ok(data)
        } else {
            Err("Unsupported image.".into())
        }
    }
}
/// One path segment: item ids carry ':', '/', '#'.
pub fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `?a=1&b=2`, values encoded.
pub fn query(pairs: &[(&str, &str)]) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        q.append_pair(k, v);
    }
    let s = q.finish();
    if s.is_empty() { s } else { format!("?{s}") }
}

pub trait Get {
    fn s(&self, key: &str) -> &str;
    fn f(&self, key: &str) -> Option<f64>;
    fn i(&self, key: &str) -> Option<i64>;
    fn b(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> &[Value];
    fn at(&self, key: &str) -> &Value;
}

static NULL: Value = Value::Null;

impl Get for Value {
    fn s(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }
    fn f(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    }
    fn i(&self, key: &str) -> Option<i64> {
        self.get(key)
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
    }
    fn b(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }
    fn list(&self, key: &str) -> &[Value] {
        self.get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
    fn at(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&NULL)
    }
}

#[cfg(test)]
mod tests;

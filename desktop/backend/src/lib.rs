#![recursion_limit = "256"]
//! Private desktop backend. Route names are internal messages. No API socket.
//! The core keeps what every room shares: the settings, what you saved, how far
//! you got, the media relay and the checked downloads. Everything about one
//! service comes with its module, as a `Service` added at the start.
pub mod cache;
mod db;
mod share;
pub mod media;
pub mod movie;
pub use share::Records;
pub use movie::{MoviePlayback, MovieStream, MovieSubtitle};
pub mod net;
pub use net::{addon_json, public as public_ip, public_https_agent, video_api as public_video_api};
/// Preflight validation for artwork. The HTTP client also checks DNS results
/// and each redirect before connecting.
pub fn public_media_url(address: &str) -> Option<url::Url> {
    net::validate(address).ok()
}

/// What a module's own half of the backend is built with.
pub mod kit {
    pub use crate::cache::Cache;
    pub use crate::{
        Backend, Get, Params, Query, ReadError, Service, id, media, net, now, query, secret, seg,
        split,
    };
    pub use anyhow::{Result, bail, ensure};
    pub use serde_json::{Value, json};
    pub use std::collections::HashMap;
    pub use std::path::{Path, PathBuf};
    pub use std::sync::{Arc, Mutex};
    pub use std::time::{Duration, Instant};
}

use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

pub type Query = HashMap<String, String>;
pub trait Params {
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
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
pub fn id(s: &str) -> Result<i64> {
    s.parse::<i32>()
        .ok()
        .filter(|n| *n > 0)
        .map(i64::from)
        .ok_or_else(|| anyhow::anyhow!("Invalid ID."))
}
pub fn split(path: &str) -> (&str, Query) {
    let (path, q) = path.split_once('?').unwrap_or((path, ""));
    (
        path,
        url::form_urlencoded::parse(q.as_bytes())
            .into_owned()
            .collect(),
    )
}
pub fn secret() -> Result<String> {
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
    pub rate_limited: bool,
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

/// A module's half of the backend: the requests it answers, and what it wants
/// to hear about. Called from any thread.
pub trait Service: Send + Sync {
    /// The answer, or None when the request isn't this service's.
    fn answer(
        &self,
        app: &Backend,
        method: &str,
        parts: &[&str],
        q: &Query,
        b: &Value,
    ) -> Option<Result<Value>>;
    /// Forget what was fetched for `scope` ("anime", "youtube").
    fn forget(&self, _scope: &str) {}
    /// You got this far in something (never in a private session).
    fn watched(&self, _app: &Backend, _item: &str, _position: f64, _duration: f64) {}
    /// What it keeps in the database, for Settings' line about it.
    fn counts(&self, _app: &Backend, _into: &mut serde_json::Map<String, Value>) {}
}

#[derive(Clone)]
pub struct Backend(Arc<State>);
struct State {
    db: Mutex<rusqlite::Connection>,
    file: PathBuf,
    services: RwLock<Vec<Arc<dyn Service>>>,
    media: media::Relay,
    private: std::sync::atomic::AtomicBool,
}
/// A `Backend` that doesn't keep the database open.
#[derive(Clone)]
pub struct WeakBackend(std::sync::Weak<State>);
impl WeakBackend {
    pub fn upgrade(&self) -> Option<Backend> {
        self.0.upgrade().map(Backend)
    }
}
impl Backend {
    pub fn open(dir: &Path, private: bool) -> Result<Self, String> {
        let file = dir.join("tubcal.db");
        let db = db::open(&file)
            .map_err(|e| format!("Cannot open the private Tubcal database ({e})."))?;
        Ok(Self(Arc::new(State {
            db: Mutex::new(db),
            file,
            services: Default::default(),
            media: Default::default(),
            private: private.into(),
        })))
    }
    /// A module joins in: `schema` makes its tables, if it has any.
    pub fn add(&self, schema: &str, service: Arc<dyn Service>) -> Result<(), String> {
        if !schema.is_empty() {
            let mut db = self.db();
            let made = db.transaction().and_then(|tx| {
                tx.execute_batch(schema)?;
                tx.commit()
            });
            made.map_err(|e| format!("Cannot prepare the Tubcal database ({e})."))?;
        }
        self.0.services.write().unwrap().push(service);
        Ok(())
    }
    pub fn downgrade(&self) -> WeakBackend {
        WeakBackend(Arc::downgrade(&self.0))
    }
    /// The database's own file. Modules keep their folders beside it.
    pub fn file(&self) -> &Path {
        &self.0.file
    }
    pub fn media(&self) -> &media::Relay {
        &self.0.media
    }
    fn services(&self) -> Vec<Arc<dyn Service>> {
        self.0.services.read().unwrap().clone()
    }
    pub fn set_private(&self, on: bool) {
        // Serialize the change with history/progress writes already underway.
        let _db = self.db();
        self.0
            .private
            .store(on, std::sync::atomic::Ordering::Release)
    }
    pub fn private(&self) -> bool {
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
        if let ("POST", ["refresh"]) = (method, refs.as_slice()) {
            for service in self.services() {
                service.forget(q.arg("scope"));
            }
            return Ok(json!({}));
        }
        for service in self.services() {
            if let Some(answer) = service.answer(self, method, &refs, &q, b) {
                return answer;
            }
        }
        self.local(method, &refs, b)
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

/// A throwaway data folder, for every module's tests.
#[doc(hidden)]
pub mod testing {
    use super::*;
    pub struct Temp(pub PathBuf);
    impl Temp {
        #[allow(clippy::new_without_default)]
        pub fn new() -> Self {
            Self(std::env::temp_dir().join(format!("tubcal-{}", secret().unwrap())))
        }
        pub fn open(&self) -> Backend {
            Backend::open(&self.0, false).unwrap()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests;

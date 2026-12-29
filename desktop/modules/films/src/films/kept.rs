//! Answers kept on this computer, in `cache/films`: a catalogue, a title's page,
//! what an add-on can do. Each is stored under the hash of its key, since a key
//! can hold an add-on's link and a link can hold a sign-in. Streams are never
//! kept: their addresses don't last, and they say what you were about to watch.

use crate::local::cache_dir;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// How long: an hour, a day, a week, a month.
pub const HOUR: i64 = 3600;
pub const DAY: i64 = 86400;
pub const WEEK: i64 = 7 * DAY;
pub const MONTH: i64 = 30 * DAY;

fn disk_path(key: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    let name: String = h.finalize().iter().take(20).map(|b| format!("{b:02x}")).collect();
    cache_dir().join("films").join(format!("{name}.json"))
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
    if m.len() > 1500 {
        m.clear();
    }
    m.insert(key.to_string(), (at, body.clone()));
}

/// Something that was read another way, kept as if it had been asked for here.
pub fn put(key: &str, body: &Value) {
    let at = crate::fmt::now();
    remember(key, at, body);
    if let Ok(bytes) = serde_json::to_vec(&json!({ "at": at, "body": body })) {
        let _ = crate::local::write_private(&disk_path(key), &bytes, false);
    }
}

static EXPIRED: Mutex<Vec<(String, i64)>> = Mutex::new(Vec::new());

/// Read again what's kept: everything (`""`), or the keys that start so. The
/// copies stay as the fallback, but count as out of date.
pub fn expire(prefix: &str) {
    let mut g = MEM.lock().unwrap();
    if let Some(m) = g.as_mut() {
        for (k, v) in m.iter_mut() {
            if k.starts_with(prefix) {
                v.0 = 0;
            }
        }
    }
    drop(g);
    EXPIRED.lock().unwrap().push((prefix.to_string(), crate::fmt::now()));
}

fn expired_since(key: &str, at: i64) -> bool {
    EXPIRED.lock().unwrap().iter().any(|(p, when)| key.starts_with(p.as_str()) && at <= *when)
}

/// What `fetch` gives, kept for `ttl` seconds under `key`. When it fails, a
/// copy of any age is better than nothing.
pub fn cached(key: &str, ttl: i64, fetch: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
    let old = kept(key);
    if let Some((at, body)) = &old {
        if crate::fmt::now() - at < ttl && !expired_since(key, *at) {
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

/// What's kept under `key`, however old: a page can be drawn from it at once.
pub fn any(key: &str) -> Option<Value> {
    kept(key).map(|(_, v)| v)
}

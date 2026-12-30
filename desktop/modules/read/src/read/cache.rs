//! What the room was told last, kept on disk (`read/` in the cache folder) for as long as
//! each question says: a page is there at once when it's opened again, and without the
//! internet. A private session keeps nothing on disk.

use crate::local::{self, cache_dir};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

pub const HOUR: i64 = 3600;
pub const DAY: i64 = 86400;

fn disk_path(key: &str) -> PathBuf {
    let name: String = Sha256::digest(key.as_bytes()).iter().take(20).map(|b| format!("{b:02x}")).collect();
    cache_dir().join("read").join(format!("{name}.json"))
}

static MEM: Mutex<Option<HashMap<String, (i64, Value)>>> = Mutex::new(None);

/// What's kept under `key`, and when it was put there.
pub fn kept(key: &str) -> Option<(i64, Value)> {
    if let Some(hit) = MEM.lock().unwrap().as_ref().and_then(|m| m.get(key).cloned()) {
        return Some(hit);
    }
    let v: Value = serde_json::from_slice(&std::fs::read(disk_path(key)).ok()?).ok()?;
    let (at, body) = (v.get("at")?.as_i64()?, v.get("body")?.clone());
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
    if local::private() {
        return;
    }
    if let Ok(bytes) = serde_json::to_vec(&json!({ "at": at, "body": body })) {
        let _ = local::write_private(&disk_path(key), &bytes, false);
    }
}

/// A private session's end: what was only remembered is forgotten.
#[allow(dead_code)]
pub fn forget() {
    *MEM.lock().unwrap() = None;
}

/// Drop what's kept a month after it was put there (at start, off the interface thread).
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

//! Where a room keeps its things on the phone: a folder of its own that Android
//! keeps from every other app. The names are the desktop's (core/src/local.rs).

use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

struct Places {
    state: PathBuf,
    cache: PathBuf,
}

static PLACES: OnceLock<Places> = OnceLock::new();
static CHOICES: Mutex<Option<Value>> = Mutex::new(None);

/// Before anything else, once: the two folders Kotlin gives this room.
pub fn open(state: &str, cache: &str) {
    let _ = PLACES.set(Places { state: state.into(), cache: cache.into() });
}

pub fn state_dir() -> PathBuf {
    PLACES.get().map(|p| p.state.clone()).unwrap_or_else(|| std::env::temp_dir().join("tubcal-state"))
}

pub fn cache_dir() -> PathBuf {
    PLACES.get().map(|p| p.cache.clone()).unwrap_or_else(|| std::env::temp_dir().join("tubcal-cache"))
}

pub fn home() -> PathBuf {
    state_dir()
}

/// Replace a file whole, or not at all.
pub fn write_private(path: &Path, bytes: &[u8], sync: bool) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    if sync {
        tmp.as_file().sync_all()?;
    }
    tmp.persist(path)?;
    Ok(())
}

fn with<T>(f: impl FnOnce(&mut Value) -> T) -> T {
    let mut c = CHOICES.lock().unwrap_or_else(|e| e.into_inner());
    let v = c.get_or_insert_with(|| std::fs::read(state_dir().join("choices.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(Value::is_object).unwrap_or_else(|| json!({})));
    f(v)
}

fn save(v: &Value) {
    if let Ok(b) = serde_json::to_vec(v) {
        let _ = write_private(&state_dir().join("choices.json"), &b, false);
    }
}

pub fn get(key: &str) -> Value {
    with(|v| v.get(key).cloned().unwrap_or(Value::Null))
}

pub fn set(key: &str, value: Value) {
    with(|v| {
        v[key] = value;
        save(v);
    });
}

pub fn unset(key: &str) {
    with(|v| {
        if v.as_object_mut().is_some_and(|o| o.remove(key).is_some()) {
            save(v);
        }
    });
}

/// Nothing you play or read is kept meanwhile (Settings, Private session).
pub fn private() -> bool {
    get("private").as_bool() == Some(true)
}

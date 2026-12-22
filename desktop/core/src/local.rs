//! What the app keeps for itself on this computer: which uploads you've seen,
//! and how it looks. Nothing here names a video; the backend keeps your history.

use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// On Windows this is %APPDATA%\Tubcal, which an uninstall leaves alone (the
/// program itself lives in %LOCALAPPDATA%\Tubcal, which the installer owns). On a
/// Mac it's ~/Library/Application Support/Tubcal.
pub fn state_dir() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_STATE_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d).join("tubcal");
        }
    }
    if cfg!(windows) {
        if let Ok(d) = std::env::var("APPDATA") {
            return PathBuf::from(d).join("Tubcal");
        }
    }
    if cfg!(target_os = "macos") {
        return home().join("Library/Application Support/Tubcal");
    }
    home().join(".local/state/tubcal")
}

pub fn cache_dir() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_CACHE_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d).join("tubcal");
        }
    }
    if cfg!(windows) {
        if let Ok(d) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(d).join("Tubcal").join("cache");
        }
    }
    if cfg!(target_os = "macos") {
        return home().join("Library/Caches/Tubcal");
    }
    home().join(".cache/tubcal")
}

pub fn home() -> PathBuf {
    std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

thread_local! {
    static STATE: RefCell<Value> = RefCell::new(load());
}

fn path() -> PathBuf {
    state_dir().join("desktop.json")
}

fn load() -> Value {
    std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

/// Replace an app-owned state or cache file. Each writer gets an exclusive
/// temporary file in the same directory, private from the first byte.
pub fn write_private(path: &Path, bytes: &[u8], sync: bool) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if meta.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    if sync {
        tmp.as_file().sync_all()?;
    }
    tmp.persist(path)?;
    Ok(())
}

fn save(v: &Value) {
    if let Ok(bytes) = serde_json::to_vec_pretty(v) {
        let _ = write_private(&path(), &bytes, false);
    }
}

/// A private session (`TUBCAL_PRIVATE=1`): nothing you play is recorded.
pub fn private() -> bool {
    std::env::var("TUBCAL_PRIVATE").is_ok_and(|v| v == "1") || get("private").as_bool() == Some(true)
}

pub fn get(key: &str) -> Value {
    STATE.with(|s| s.borrow().get(key).cloned().unwrap_or(Value::Null))
}

pub fn set(key: &str, value: Value) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s[key] = value;
        save(&s);
    });
}

pub fn unset(key: &str) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.as_object_mut().is_some_and(|o| o.remove(key).is_some()) {
            save(&s);
        }
    });
}

// ── what's new ──────────────────────────────────────────────────────────────
//
// An upload is new until you've played any of it or opened its channel since it
// came out. The first run counts the last three days as new.

const FIRST_WINDOW: i64 = 3 * 86400;

fn seen() -> Value {
    let v = get("seen");
    if v.get("base").and_then(Value::as_i64).is_some() {
        return v;
    }
    let fresh = json!({ "base": crate::fmt::now() - FIRST_WINDOW, "ch": {} });
    set("seen", fresh.clone());
    fresh
}

/// When a channel was last looked at (or everything was, if that's later).
pub fn seen_since(channel_id: &str) -> i64 {
    let v = seen();
    let base = v["base"].as_i64().unwrap_or(0);
    let ch = v["ch"].get(channel_id).and_then(Value::as_i64).unwrap_or(0);
    base.max(ch)
}

pub fn mark_seen(channel_id: Option<&str>) {
    let mut v = seen();
    let now = crate::fmt::now();
    match channel_id {
        Some(id) => v["ch"][id] = json!(now),
        None => v = json!({ "base": now, "ch": {} }),
    }
    set("seen", v);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_state_writes_are_isolated_and_replace_complete_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("profile");
        let file = dir.join("desktop.json");
        write_private(&file, b"old", false).unwrap();
        let sibling = dir.join("desktop.json.tmp");
        std::fs::write(&sibling, b"unrelated").unwrap();
        write_private(&file, b"new", true).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(std::fs::read(sibling).unwrap(), b"unrelated");
        assert_eq!(dir.read_dir().unwrap().count(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [file, dir] {
                assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
            }
        }
    }
}

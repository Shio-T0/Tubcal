//! Files, on the phone: Android asks for them and keeps them, so Kotlin is told what's
//! wanted and gives back a copy it made.

use crate::bridge::tell;
use crate::{local, pool, toast};
use serde_json::json;
use std::cell::RefCell;
use std::path::{Path, PathBuf};

thread_local! {
    static THEN: RefCell<Option<fn(PathBuf)>> = const { RefCell::new(None) };
}

/// Makes the file and hands it over: one event is shared, calendars go to Downloads.
pub fn save(name: String, title: &'static str, make: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) {
    pool::spawn(move || {
        // the last one has been read by now
        let dir = local::cache_dir().join("out");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(&name);
        match make().and_then(|b| local::write_private(&path, &b, false).map_err(|e| e.to_string())) {
            Ok(()) => tell(json!({ "what": "file", "path": path.to_string_lossy(), "name": name, "share": title == "Save the event" })),
            Err(e) => _ = slint::invoke_from_event_loop(move || toast::bad(&format!("Couldn't save it ({e})."))),
        }
    });
}

pub fn pick(_title: &'static str, _what: &'static str, ends: &'static [&'static str], then: fn(PathBuf)) {
    THEN.with(|t| *t.borrow_mut() = Some(then));
    tell(json!({ "what": "pick", "ends": ends }));
}

/// The copy of what was picked. It goes once it's read.
pub fn picked(path: &Path) {
    let Some(then) = THEN.with(|t| t.borrow_mut().take()) else { return };
    read(path, then);
}

/// `then` reads the file before it returns, or on the pool: it's cleared at the next start.
pub fn read(path: &Path, then: fn(PathBuf)) {
    let path = path.to_path_buf();
    pool::spawn(move || then(path));
}

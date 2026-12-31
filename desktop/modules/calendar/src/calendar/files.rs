//! The windows that ask for a file, and where one is saved. (On the phone Android has
//! them: android/native/calendar/src/files.rs.)

use crate::toast;
use std::path::PathBuf;

/// Asks where a file goes, and writes it off the interface thread.
pub fn save(name: String, title: &'static str, make: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) {
    std::thread::spawn(move || {
        let Some(p) = rfd::FileDialog::new().set_title(title).set_file_name(&name).set_directory(tubcal_core::desk::downloads()).save_file() else { return };
        let res = make().and_then(|b| std::fs::write(&p, b).map_err(|e| e.to_string()));
        let _ = slint::invoke_from_event_loop(move || match res {
            Ok(()) => toast::say(&format!("Saved {}", p.display())),
            Err(e) => toast::bad(&format!("Couldn't save it ({e}).")),
        });
    });
}

/// Asks for a file with one of these ends. `then` runs off the interface thread.
pub fn pick(title: &'static str, what: &'static str, ends: &'static [&'static str], then: fn(PathBuf)) {
    std::thread::spawn(move || {
        if let Some(p) = rfd::FileDialog::new().set_title(title).add_filter(what, ends).pick_file() {
            then(p);
        }
    });
}

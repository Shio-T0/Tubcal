//! What a room's own work asks of the desktop's window, for the rooms that run as
//! they do there (Minigames): moving between pages, a word at the foot of the
//! screen, the clipboard, the browser. Here each is something Kotlin is told.

use crate::bridge::tell;
use serde_json::json;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub mod nav {
    use super::*;

    pub fn go(route: &str) {
        tell(json!({ "what": "go", "route": route }));
    }
    pub fn replace(route: &str) {
        tell(json!({ "what": "go", "route": route, "over": true }));
    }
    /// Kotlin's pages see to that themselves.
    pub fn scroll_top() {}
}

/// One of a few to choose from, as in the desktop's core (`ui/data.slint`).
#[derive(Clone, Default, PartialEq)]
pub struct Choice {
    pub key: slint::SharedString,
    pub label: slint::SharedString,
    pub note: slint::SharedString,
    pub icon: slint::Image,
}

impl slint::Shown for Choice {
    fn json(&self) -> serde_json::Value {
        json!({ "key": self.key.as_str(), "label": self.label.as_str(), "note": self.note.as_str() })
    }
}

pub mod toast {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// What the last few offers do, by number.
        static OFFERS: RefCell<Vec<(i64, Box<dyn FnOnce()>)>> = const { RefCell::new(Vec::new()) };
        static COUNT: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    }

    pub fn say(msg: &str) {
        tell(json!({ "what": "say", "words": msg }));
    }
    pub fn bad(msg: &str) {
        tell(json!({ "what": "say", "words": msg, "bad": true }));
    }
    pub fn offer(msg: &str, label: &str, f: impl FnOnce() + 'static) {
        let n = COUNT.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        OFFERS.with(|o| {
            let mut o = o.borrow_mut();
            if o.len() >= 8 {
                drop(o.remove(0));
            }
            o.push((n, Box::new(f)));
        });
        tell(json!({ "what": "offer", "words": msg, "label": label, "n": n }));
    }
    /// What's said goes away.
    pub fn clear() {
        tell(json!({ "what": "clear" }));
    }
    /// Its button was pressed.
    pub fn taken(n: i64) {
        let f = OFFERS.with(|o| {
            let mut o = o.borrow_mut();
            let i = o.iter().position(|x| x.0 == n)?;
            Some(o.remove(i).1)
        });
        if let Some(f) = f {
            f();
        }
    }
}

pub mod desk {
    use super::*;

    static FRONT: AtomicBool = AtomicBool::new(false);

    pub fn in_front() -> bool {
        FRONT.load(Ordering::Relaxed)
    }
    pub fn front(on: bool) {
        FRONT.store(on, Ordering::Relaxed);
    }
    /// A notice that leads somewhere.
    pub fn notice_at(route: &str, title: &str, body: &str) {
        tell(json!({ "what": "notice", "route": route, "title": title, "body": body }));
    }
}

pub mod actions {
    use super::*;

    pub fn copy(text: &str) {
        tell(json!({ "what": "copy", "text": text }));
    }
    pub fn open_web(url: &str) {
        tell(json!({ "what": "web", "url": url }));
    }
}

pub mod shell {
    use super::*;

    static HERE: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Which modules are on this phone.
    pub fn know(ids: Vec<String>) {
        *HERE.lock().unwrap_or_else(|e| e.into_inner()) = ids;
    }
    pub fn has(id: &str) -> bool {
        HERE.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|x| x == id)
    }
}

pub mod keys {
    use slint::platform::Key;

    /// Kotlin calls such a key by its name here: "LeftArrow".
    pub fn is(text: &str, k: Key) -> bool {
        text == format!("{k:?}")
    }
}

pub mod store {
    pub fn ss(s: impl AsRef<str>) -> slint::SharedString {
        s.as_ref().into()
    }
}

/// On the desktop a script can hold the wheel.
pub fn driven() -> bool {
    false
}

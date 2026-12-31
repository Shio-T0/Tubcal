//! Your days (`calendar`).

#[cfg(not(phone))]
pub mod bells;
pub mod deeds;
pub mod edit;
#[cfg(not(phone))]
pub mod errands;
pub mod event;
#[cfg(not(phone))]
pub mod files;
pub mod ics;
pub mod io;
#[cfg(not(phone))]
pub mod knows;
pub mod letters;
pub mod merge;
pub mod net;
pub mod oauth;
pub mod post;
pub mod prefs;
pub mod quick;
pub mod remind;
pub mod room;
pub mod rule;
mod said;
pub mod settings;
pub mod share;
pub mod spans;
pub mod store;
pub mod sync;
pub mod time;
pub mod views;
pub mod tint;
pub mod work;

use crate::agenda;
/// The phone rings with the screen off, and has windows of its own for files.
#[cfg(phone)]
pub use crate::{bells, files};

/// What Tubcal is on, in the words people read.
pub const DEVICE: &str = if cfg!(phone) { "phone" } else { "computer" };

#[cfg(not(phone))]
pub static SHARED: crate::share::Shared = crate::share::Shared { kinds: &share::SHARES, all: share::all, take: share::put, taken: |_| room::changed() };

/// The window is up.
pub fn init() {
    room::wire();
    edit::wire();
    settings::wire();
    agenda::keep(&post::Desk);
    work::on_news(Box::new(|n| {
        let _ = slint::invoke_from_event_loop(move || room::news(n));
    }));
}

/// The first looks at the servers, and the reminders.
pub fn start() {
    work::set_every(prefs::get().every);
    store::with(store::tidy);
    room::refresh();
    work::start(&room::accounts());
    bells::start();
}

/// What's in the system's keyring; the files go by themselves.
pub fn forget() {
    for a in room::accounts() {
        work::forget_ways(&a.id);
    }
}

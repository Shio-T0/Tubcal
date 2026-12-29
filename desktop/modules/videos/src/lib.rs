//! Videos: the YouTube channels you follow (`videos`), and where YouTube comes
//! from (`backend`): the player asks it for every YouTube stream.

slint::include_modules!();
use tubcal_core::*;

mod backend;
mod prefs;
mod videos;

use slint::ComponentFactory;

use shell::{Info, Module, Glance, Opener};

tubcal_core::host!("videos");

/// The backend with YouTube in it.
pub mod api {
    use crate::backend::YouTube;
    use std::sync::OnceLock;
    pub use tubcal_core::api::*;

    static API: OnceLock<YouTube> = OnceLock::new();

    pub fn api() -> &'static YouTube {
        API.get().expect("the database is open")
    }

    pub(crate) fn open(app: &'static tubcal_core::backend::Backend) -> Result<(), String> {
        let _ = API.set(YouTube::add(app, crate::prefs::ytdlp())?);
        Ok(())
    }
}

static INFO: Info = Info {
    id: "videos",
    pages: &["today", "latest", "live", "history", "search", "channel", "playlist"],
    tabs: &["today", "latest", "live", "history", "search"],
    letters: &[("t", "today", "Today"), ("l", "latest", "Latest"), ("o", "live", "Live"), ("h", "history", "History")],
    settings: &["videos"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        videos::init();
        prefs::init();
    }
    fn opener(&self) -> Option<Opener> {
        Some(api::open)
    }
    fn start(&self) {
        prefs::start();
        videos::start();
    }
    fn settings_changed(&self) {
        prefs::loaded();
    }
    fn private_changed(&self, on: bool) {
        prefs::private_changed(on);
    }
    fn progress_loaded(&self) {
        videos::build_all();
    }
    fn follows_changed(&self, done: Box<dyn FnOnce()>) -> Option<Box<dyn FnOnce()>> {
        videos::subs_changed(done);
        None
    }
    fn page(&self) -> ComponentFactory {
        view!(PageView)
    }
    fn side(&self) -> ComponentFactory {
        view!(SideView)
    }
    fn settings(&self, _section: &str) -> ComponentFactory {
        view!(SettingsView)
    }
    fn shares(&self) -> Option<&'static share::Shared> {
        Some(&videos::share::SHARED)
    }
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&videos::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn show(&self, route: &str, again: bool) {
        videos::show(route, again);
    }
    fn saved_changed(&self, id: &str) {
        videos::saved_changed(id);
    }
    fn grab(&self, text: &str, _ctrl: bool, _shift: bool) -> Option<bool> {
        videos::sheet_key(text)
    }
    fn elsewhere(&self, text: &str) -> bool {
        videos::key(text)
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

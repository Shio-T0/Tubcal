//! Podcasts: the shows you follow, listened to by a night sea (`podcasts`), and
//! what the database keeps of them (`backend`).

slint::include_modules!();
use tubcal_core::*;

mod backend;
mod podcasts;

use slint::ComponentFactory;

use shell::{Control, Glance, Info, Module, Opener, Playing};

tubcal_core::host!("podcasts");

/// The backend with the shows and episodes in it.
pub mod api {
    use crate::backend::Shelf;
    use std::sync::OnceLock;
    pub use tubcal_core::api::*;

    static API: OnceLock<Shelf> = OnceLock::new();

    pub fn api() -> &'static Shelf {
        API.get().expect("the database is open")
    }

    pub(crate) fn open(app: &'static tubcal_core::backend::Backend) -> Result<(), String> {
        let _ = API.set(Shelf::add(app)?);
        Ok(())
    }
}

static INFO: Info = Info {
    id: "podcasts",
    pages: &["podcasts", "podcasts-shows", "podcasts-moments", "podcasts-kept", "podcasts-find", "podcast", "listening"],
    tabs: &["podcasts", "podcasts-shows", "podcasts-moments", "podcasts-kept", "podcasts-find"],
    letters: &[("d", "podcasts", "Podcasts")],
    settings: &["podcasts"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        podcasts::init();
        player::paint_with(&podcasts::sea::Night);
    }
    fn opener(&self) -> Option<Opener> {
        Some(api::open)
    }
    fn start(&self) {
        podcasts::start();
    }
    fn minute(&self) {
        podcasts::minute();
    }
    fn shutdown(&self) {
        podcasts::shutdown();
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
        Some(&podcasts::SHARED)
    }
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&podcasts::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn strip(&self) -> Option<ComponentFactory> {
        Some(view!(StripView))
    }
    fn show(&self, route: &str, again: bool) {
        podcasts::show(route, again);
    }
    fn left(&self) {
        podcasts::left();
    }
    fn settings_shown(&self, _section: &str) {
        podcasts::settings_shown();
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        podcasts::key(text)
    }
    fn saved_changed(&self, id: &str) {
        podcasts::saved_changed(id);
    }
    fn open_saved(&self, item: &serde_json::Value) -> bool {
        podcasts::open_saved(item)
    }
    fn elsewhere(&self, text: &str) -> bool {
        podcasts::sound_key(text)
    }
    fn sound_started(&self, who: &str) {
        if who != "podcasts" {
            podcasts::sound::video_started();
        }
    }
    fn playing(&self) -> Option<Playing> {
        podcasts::sound::playing()
    }
    fn control(&self, what: &Control) -> Option<Result<String, String>> {
        podcasts::sound::control(what)
    }
    #[cfg(debug_assertions)]
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        cmd == "podcast" && {
            podcasts::drive(arg);
            true
        }
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

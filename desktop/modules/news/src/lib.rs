//! News: RSS, Atom and JSON feeds laid out as a morning paper (`news`).

slint::include_modules!();
use tubcal_core::*;

mod news;

use slint::ComponentFactory;

use shell::{Info, Module, Glance};

tubcal_core::host!("news");

static INFO: Info = Info {
    id: "news",
    pages: &["news", "news-latest", "feed", "story"],
    tabs: &["news", "news-latest"],
    letters: &[("n", "news", "News")],
    settings: &["news"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        news::init();
    }
    fn start(&self) {
        news::start();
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
        Some(&news::SHARED)
    }
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&news::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn show(&self, route: &str, again: bool) {
        news::show(route, again);
    }
    fn left(&self) {
        news::left();
    }
    fn settings_shown(&self, _section: &str) {
        news::settings_shown();
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        news::key(text)
    }
    fn saved_changed(&self, id: &str) {
        news::saved_changed(id);
    }
    fn private_changed(&self, on: bool) {
        news::private_changed(on);
    }
    fn open_saved(&self, item: &serde_json::Value) -> bool {
        news::open_saved(item)
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

//! Films: a catalogue, your lists, and what plays here (`films`).

slint::include_modules!();
use tubcal_core::*;

mod films;

use slint::ComponentFactory;

use shell::{Info, Module, Glance};

tubcal_core::host!("films");

static INFO: Info = Info {
    id: "films",
    pages: &["films", "films-calendar", "films-years", "films-list", "films-search", "film", "film-person", "film-set"],
    tabs: &["films", "films-calendar", "films-years", "films-list", "films-search"],
    letters: &[("f", "films", "Films")],
    settings: &["films"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        films::init();
        player::watch(&films::watch::Watch);
    }
    fn start(&self) {
        films::start();
    }
    fn minute(&self) {
        films::minute();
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
        Some(&films::SHARED)
    }
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&films::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn show(&self, route: &str, again: bool) {
        films::show(route, again);
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        films::key(text)
    }
    fn saved_changed(&self, id: &str) {
        films::saved_changed(id);
    }
    fn open_saved(&self, item: &serde_json::Value) -> bool {
        films::open_saved(item)
    }
    fn settings_shown(&self, _section: &str) {
        films::prefs::settings_shown();
    }
    fn arranged(&self) {
        films::prefs::p2p_here();
    }
    fn pictures(&self) -> Option<images::Source> {
        Some(images::Source { is_mine: films::wiki::is_picture_host, fetch: |url| films::wiki::picture(url).ok(), local: false })
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

//! Read: manga, webtoons and web novels from their publishers' own sites (`read`).

slint::include_modules!();
use tubcal_core::*;

mod read;

use slint::ComponentFactory;

use shell::{Info, Module, Glance};

tubcal_core::host!("read");

static INFO: Info = Info {
    id: "read",
    pages: &["read", "read-find", "read-list", "book", "reading"],
    tabs: &["read", "read-find", "read-list"],
    letters: &[("r", "read", "Read")],
    settings: &["read"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        read::init();
    }
    fn start(&self) {
        read::start();
    }
    fn minute(&self) {
        read::minute();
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
        Some(&read::SHARED)
    }
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&read::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn show(&self, route: &str, again: bool) {
        read::show(route, again);
    }
    fn left(&self) {
        read::left();
    }
    fn settings_shown(&self, _section: &str) {
        read::settings_shown();
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        read::key(text)
    }
    fn saved_changed(&self, id: &str) {
        read::saved_changed(id);
    }
    fn open_saved(&self, item: &serde_json::Value) -> bool {
        read::open_saved(item)
    }
    fn page_left(&self, page: &str) {
        if page == "reading" {
            read::reader_left();
        }
    }
    fn pictures(&self) -> Option<images::Source> {
        // some sites want their own Referer
        Some(images::Source { is_mine: read::net::is_picture_host, fetch: |url| read::net::picture(url).ok(), local: false })
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

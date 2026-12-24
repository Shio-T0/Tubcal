//! Mail: your accounts, read and written here (`mail`).

slint::include_modules!();
use tubcal_core::*;

mod mail;

use slint::ComponentFactory;

use shell::{Info, Module, Glance};

tubcal_core::host!("mail");

static INFO: Info = Info {
    id: "mail",
    pages: &["mail"],
    tabs: &["mail"],
    letters: &[("m", "mail", "Mail")],
    settings: &["mail"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        mail::init();
    }
    fn start(&self) {
        mail::start();
    }
    fn minute(&self) {
        mail::minute();
    }
    fn forget(&self) {
        mail::forget_passwords();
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
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&mail::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn show(&self, route: &str, again: bool) {
        mail::show(route, again);
    }
    fn left(&self) {
        mail::left();
    }
    fn settings_shown(&self, _section: &str) {
        mail::prefs::shown();
    }
    fn grab(&self, text: &str, ctrl: bool, _shift: bool) -> Option<bool> {
        // a picture is over everything else
        if mail::photo::shown() {
            return Some(mail::photo::key(text, ctrl));
        }
        // the composer is open, over any room: its keys only
        let open = slint::ComponentHandle::global::<Compose>(ui()).get_open();
        open.then(|| mail::compose_key(text, ctrl))
    }
    fn key(&self, text: &str, shift: bool) -> bool {
        mail::key(text, shift)
    }
    fn pictures(&self) -> Option<images::Source> {
        // a picture inside a mail, or one going into a mail
        Some(images::Source { is_mine: mail::is_local_picture, fetch: mail::picture_bytes, local: true })
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

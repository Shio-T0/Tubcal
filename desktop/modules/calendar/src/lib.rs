//! Calendar: your days, on this computer and from wherever you keep them (`calendar`).

slint::include_modules!();
use tubcal_core::*;

mod calendar;

use slint::ComponentFactory;

use calendar::{bells, knows, post, room, settings};
use shell::{Glance, Info, Module};

tubcal_core::host!("calendar");

static INFO: Info = Info {
    id: "calendar",
    pages: &["calendar"],
    tabs: &["calendar"],
    letters: &[("e", "calendar", "Calendar")],
    settings: &["calendar"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        calendar::init();
    }
    fn start(&self) {
        calendar::start();
    }
    fn minute(&self) {
        room::minute();
    }
    fn shutdown(&self) {
        post::flush();
    }
    fn forget(&self) {
        calendar::forget();
    }
    fn page(&self) -> ComponentFactory {
        view!(PageView)
    }
    fn side(&self) -> ComponentFactory {
        view!(SideView)
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn settings(&self, _section: &str) -> ComponentFactory {
        view!(SettingsView)
    }
    fn shares(&self) -> Option<&'static share::Shared> {
        Some(&calendar::SHARED)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn show(&self, route: &str, again: bool) {
        room::route(route, again);
    }
    fn left(&self) {
        room::left();
    }
    fn back(&self) -> bool {
        room::back()
    }
    fn settings_shown(&self, _section: &str) {
        settings::shown();
    }
    fn grab(&self, text: &str, ctrl: bool, _shift: bool) -> Option<bool> {
        room::grab(text, ctrl)
    }
    fn key(&self, text: &str, shift: bool) -> bool {
        room::key(text, shift)
    }
    fn arranged(&self) {
        // Mail came or went: other addresses are yours
        bells::later();
    }
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&knows::Knows)
    }
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
        cmd == "calendar" && room::drive(what, rest)
    }
}

/// The part of the window that's shown: "calendar", "settings".
pub fn section() -> slint::SharedString {
    slint::ComponentHandle::global::<Nav>(tubcal_core::ui()).get_section()
}

/// The keys go back to the page, from a field that's gone.
pub fn take_keys() {
    slint::ComponentHandle::global::<Act>(&tubcal_core::ui()).invoke_take_keys();
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

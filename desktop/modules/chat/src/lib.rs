//! Chat: conversations over Matrix, by a still pond. `matrix` talks to the
//! servers and keeps the keys; `chat` is the room you see.

#![recursion_limit = "256"]

slint::include_modules!();
use tubcal_core::*;

mod chat;
mod matrix;

use slint::ComponentFactory;

use shell::{Glance, Info, Module};

tubcal_core::host!("chat");

static INFO: Info = Info { id: "chat", pages: &["chat"], tabs: &[], letters: &[("c", "chat", "Chat")], settings: &["chat"] };

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        chat::init();
        player::paint_with(&chat::pond::Still);
    }
    fn start(&self) {
        chat::start();
    }
    fn minute(&self) {
        chat::minute();
    }
    fn shutdown(&self) {
        chat::shutdown();
    }
    fn forget(&self) {
        chat::forget();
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
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&chat::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn show(&self, route: &str, again: bool) {
        chat::show(route, again);
    }
    fn left(&self) {
        chat::left();
    }
    fn back(&self) -> bool {
        chat::back()
    }
    fn settings_shown(&self, _section: &str) {
        chat::settings_shown();
    }
    fn grab(&self, text: &str, _ctrl: bool, _shift: bool) -> Option<bool> {
        chat::grab(text)
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        chat::key(text)
    }
    fn sound_started(&self, who: &str) {
        if who != "chat" {
            chat::sound_started();
        }
    }
    fn pictures(&self) -> Option<images::Source> {
        Some(chat::pictures())
    }
    #[cfg(debug_assertions)]
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        cmd == "chat" && {
            chat::drive(arg);
            true
        }
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

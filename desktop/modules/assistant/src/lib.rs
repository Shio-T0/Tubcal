//! The Assistant: a local AI to write or talk to. `room` is what you see and
//! press, `mind` the model and what it's asked, `tools` what it can do in the
//! other rooms (all through `tubcal_core::ask`: it doesn't know them), `voice`
//! the conversation aloud with `speech` and `sound` under it, `ring` the brushed
//! circle, `setup` what comes onto this computer, `keep` the conversations.

#![recursion_limit = "256"]

slint::include_modules!();

mod far;
mod fetch;
mod honest;
mod keep;
mod langs;
mod meant;
mod mind;
mod prefs;
mod ring;
mod room;
mod setup;
mod sound;
mod speech;
mod tools;
mod voice;

use slint::ComponentFactory;
use tubcal_core::shell::{Glance, Info, Module};
use tubcal_core::*;

tubcal_core::host!("assistant");

static INFO: Info = Info {
    id: "assistant",
    pages: &["assistant", "assistant-past"],
    tabs: &["assistant", "assistant-past"],
    letters: &[("k", "assistant", "Assistant")],
    settings: &["assistant"],
};

/// What it downloads: models, and Ollama where there's none. In the cache, so all
/// of it goes with the module.
pub(crate) fn folder() -> std::path::PathBuf {
    local::cache_dir().join("assistant")
}

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        room::init();
        player::paint_with(&ring::Ink);
    }
    fn start(&self) {
        room::start();
    }
    fn shutdown(&self) {
        room::shutdown();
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
    fn answers(&self) -> Option<&'static dyn tubcal_core::far::Answers> {
        Some(&far::Far)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn show(&self, route: &str, again: bool) {
        room::show(route, again);
    }
    fn left(&self) {
        room::left();
    }
    fn settings_shown(&self, _section: &str) {
        prefs::shown();
    }
    fn arranged(&self) {
        room::greet();
    }
    fn sound_started(&self, who: &str) {
        if who != "assistant" {
            room::sound_started();
        }
    }
    fn grab(&self, text: &str, ctrl: bool, _shift: bool) -> Option<bool> {
        room::grab(text, ctrl)
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        room::key(text)
    }
    #[cfg(debug_assertions)]
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        cmd == "assistant" && {
            room::drive(arg);
            true
        }
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

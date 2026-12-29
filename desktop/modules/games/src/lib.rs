//! Minigames: small games in a raked garden, chess for now. `room` is what you
//! see and press, `chess` the game, `friends` the ways to somebody else's board.

#![recursion_limit = "256"]

slint::include_modules!();

mod knows;
mod chess;
mod friends;
mod garden;
mod room;
mod sound;

use slint::ComponentFactory;
use tubcal_core::shell::{Glance, Info, Module};
use tubcal_core::*;

tubcal_core::host!("games");

/// What this runs on, in a sentence. The phone's half (android/native/games) says "phone".
const HERE: &str = "computer";

static INFO: Info = Info { id: "games", pages: &["games", "chess", "chess-puzzles"], tabs: &[], letters: &[("i", "games", "Minigames")], settings: &["games"] };

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        room::init();
        player::paint_with(&garden::Raked);
    }
    fn start(&self) {
        room::start();
    }
    fn minute(&self) {
        room::minute();
    }
    fn shutdown(&self) {
        room::shutdown();
    }
    fn forget(&self) {
        friends::forget();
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
        Some(&knows::Knows)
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
    fn back(&self) -> bool {
        room::back()
    }
    fn settings_shown(&self, _section: &str) {
        room::settings_shown();
    }
    fn grab(&self, text: &str, ctrl: bool, _shift: bool) -> Option<bool> {
        room::grab(text, ctrl)
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        room::key(text)
    }
    #[cfg(debug_assertions)]
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        cmd == "games" && {
            room::drive(arg);
            true
        }
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

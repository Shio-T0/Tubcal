//! The keyboard. Keys a focused control didn't take land here. What's over the
//! window has them first (a sheet, the player's stage), then the room on
//! screen. The rest move around: j/k scroll, gg/G top and bottom, g + a letter
//! jumps to a page, / searches, Esc goes back.

use crate::{Modules, Nav, Theme, ThemeChoice, local, nav, shell, toast, ui};
use slint::ComponentHandle;
use slint::platform::Key;
use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static PENDING_G: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn is(text: &str, k: Key) -> bool {
    let c: char = k.into();
    text.chars().eq(std::iter::once(c))
}

pub fn handle(text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    // choosing modules: only the choice is on screen
    if ui().global::<Modules>().get_choosing() {
        return false;
    }
    // a call covers everything, the player's stage too
    if let Some(e) = crate::calls::engine().filter(|e| e.covers()) {
        return e.key(text, ctrl);
    }
    // what's on top was placed last, but a sheet takes its keys before the
    // stage under it
    if let Some(taken) = shell::all().iter().find_map(|m| m.grab(text, ctrl, shift)) {
        return taken;
    }
    browse(text, ctrl, shift, alt)
}

fn browse(text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    let g = PENDING_G.with(|p| p.take()).is_some_and(|t| t.elapsed() < Duration::from_millis(1200));
    let section = ui().global::<Nav>().get_section();
    if g {
        let route = match text {
            "g" if section == "saved" => {
                crate::saved::first();
                return true;
            }
            "g" => {
                nav::scroll_by(-1e7);
                return true;
            }
            "s" => "saved",
            "," => "settings",
            t => match shell::all().iter().flat_map(|m| m.info().letters).find(|(key, _, _)| *key == t) {
                Some((_, route, _)) => route,
                None => return false,
            },
        };
        nav::go(route);
        return true;
    }
    if alt && is(text, Key::LeftArrow) {
        return nav::back();
    }
    if ctrl || alt {
        return false;
    }
    if section == "saved" && crate::saved::key(text) {
        return true;
    }
    if shell::find(&section).is_some_and(|m| m.key(text, shift)) {
        return true;
    }
    if section == "settings" {
        // 1–9, then 0, - and = for the tenth to the twelfth
        let nth = match text {
            "0" => Some(10),
            "-" => Some(11),
            "=" => Some(12),
            t => t.parse::<usize>().ok().filter(|n| (1..=9).contains(n)),
        };
        if let Some(n) = nth {
            crate::settings::open_nth(n);
            return true;
        }
    }
    match text {
        "g" => PENDING_G.with(|p| p.set(Some(Instant::now()))),
        "G" => nav::scroll_by(1e7),
        "j" => nav::scroll_by(90.0),
        "k" => nav::scroll_by(-90.0),
        "d" => nav::scroll_by(420.0),
        "u" => nav::scroll_by(-420.0),
        "t" => cycle_theme(),
        t if is(t, Key::DownArrow) => nav::scroll_by(90.0),
        t if is(t, Key::UpArrow) => nav::scroll_by(-90.0),
        t if is(t, Key::PageDown) => nav::scroll_by(560.0),
        t if is(t, Key::PageUp) => nav::scroll_by(-560.0),
        t if is(t, Key::Home) => nav::scroll_by(-1e7),
        t if is(t, Key::End) => nav::scroll_by(1e7),
        t if is(t, Key::Escape) || is(t, Key::Backspace) => return nav::back(),
        // the player's p and Space first, whatever room you're in
        t => return shell::all().iter().rev().any(|m| m.elsewhere(t)),
    }
    true
}

pub fn cycle_theme() {
    let th = ui().global::<Theme>();
    let (next, name, say) = match th.get_choice() {
        ThemeChoice::Auto => (ThemeChoice::Light, "light", "Daylight colours"),
        ThemeChoice::Light => (ThemeChoice::Dark, "dark", "Evening colours"),
        ThemeChoice::Dark => (ThemeChoice::Auto, "auto", "Colours follow the time of day"),
    };
    th.set_choice(next);
    local::set("theme", serde_json::json!(name));
    toast::say(say);
}

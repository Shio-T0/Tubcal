//! The player's keys: over the window they're all its own (as the web player's
//! are), and along the foot a couple of them still work from any room.

use crate::{Player, player, toast, ui};
use slint::ComponentHandle;
use slint::platform::Key;
use tubcal_core::keys::is;

fn p() -> Player<'static> {
    ui().global::<Player>()
}

/// None: the picture isn't over the window.
pub fn theatre(text: &str, ctrl: bool) -> Option<bool> {
    let pl = p();
    (pl.get_active() && pl.get_expanded()).then(|| pressed(&pl, text, ctrl))
}

fn pressed(pl: &Player<'static>, text: &str, ctrl: bool) -> bool {
    pl.invoke_poke();
    if ctrl {
        if is(text, Key::LeftArrow) {
            pl.invoke_step_chapter(-1);
            return true;
        }
        if is(text, Key::RightArrow) {
            pl.invoke_step_chapter(1);
            return true;
        }
        return false;
    }
    match text {
        " " | "k" => player::toggle_pause(),
        "j" => player::seek_by(-10.0),
        "l" => player::seek_by(10.0),
        "m" => player::toggle_mute(),
        "f" => player::toggle_fullscreen(),
        "c" => player::cycle_subtitle(),
        "<" => player::step_speed(false),
        ">" => player::step_speed(true),
        "N" => {
            if !player::next() {
                toast::say("Nothing lined up next.");
            }
        }
        "z" => cycle_sleep(),
        "q" => player::close(),
        "u" if pl.get_kind() == "anime" => player::toggle_upscaling(),
        // an episode's opening or ending, while the button offers it
        "s" => {
            let w = crate::ui().global::<crate::Watching>();
            if w.get_skip().is_empty() {
                return false;
            }
            w.invoke_skip_now();
        }
        t if t.len() == 1 && t.as_bytes()[0].is_ascii_digit() => {
            player::seek_percent((t.as_bytes()[0] - b'0') as f64 / 10.0);
        }
        t if is(t, Key::LeftArrow) => player::seek_by(-5.0),
        t if is(t, Key::RightArrow) => player::seek_by(5.0),
        t if is(t, Key::UpArrow) => player::nudge_volume(0.05),
        t if is(t, Key::DownArrow) => player::nudge_volume(-0.05),
        t if is(t, Key::F11) => player::toggle_fullscreen(),
        t if is(t, Key::Escape) => {
            if pl.get_fullscreen() {
                player::toggle_fullscreen();
            } else if pl.get_drawer_open() {
                pl.set_drawer_open(false);
            } else {
                player::minimize();
            }
        }
        _ => return false,
    }
    true
}

fn cycle_sleep() {
    let pl = ui().global::<Player>();
    let cur = pl.get_sleep().to_string();
    let next = if cur.is_empty() {
        "15"
    } else if cur == "end" {
        "off"
    } else if cur.starts_with("15") || cur.ends_with('s') {
        "30"
    } else if cur.starts_with("30") || cur.parse::<u32>().is_ok() {
        "60"
    } else {
        "end"
    };
    pl.invoke_set_sleep(next.into());
}

/// In any room, when the room and the window had no use for the key.
pub fn elsewhere(text: &str) -> bool {
    if !player::is_active() {
        return false;
    }
    match text {
        "p" => p().set_expanded(true),
        " " => player::toggle_pause(),
        _ => return false,
    }
    true
}

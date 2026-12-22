//! The keyboard. Keys a focused control didn't take land here. With the
//! picture expanded they drive the player (as the web player's keys do);
//! otherwise they move around: j/k scroll, gg/G top and bottom, g + a letter
//! jumps to a page, / searches, Esc goes back.

use crate::{AddChannel, Player, Theme, ThemeChoice, Videos, local, nav, player, toast, ui};
use slint::ComponentHandle;
use slint::platform::Key;
use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static PENDING_G: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn is(text: &str, k: Key) -> bool {
    let c: char = k.into();
    text.chars().eq(std::iter::once(c))
}

pub fn handle(text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    if ui().global::<AddChannel>().get_open() {
        if is(text, Key::Escape) {
            ui().global::<AddChannel>().invoke_close();
            return true;
        }
        return false;
    }
    // the composer is open (over any room): its keys only
    if ui().global::<crate::Compose>().get_open() {
        return crate::mail::compose_key(text, ctrl);
    }
    let pl = ui().global::<Player>();
    if pl.get_active() && pl.get_expanded() {
        return theatre(text, ctrl, shift);
    }
    browse(text, ctrl, shift, alt)
}

fn theatre(text: &str, ctrl: bool, _shift: bool) -> bool {
    let pl = ui().global::<Player>();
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
        // an episode's opening or ending, while the button offers it
        "s" => {
            let w = ui().global::<crate::Watching>();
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

fn browse(text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    let g = PENDING_G.with(|p| p.take()).is_some_and(|t| t.elapsed() < Duration::from_millis(1200));
    let section = ui().global::<crate::Nav>().get_section();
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
            "t" => "today",
            "l" => "latest",
            "o" => "live",
            "h" => "history",
            "a" => "anime",
            "w" => "anime-week",
            "y" => "anime-list",
            "b" => "anime-browse",
            "c" => "anime-social",
            "p" => "user:",
            "s" => "saved",
            "n" => "news",
            "f" => "films",
            "r" => "read",
            "m" => "mail",
            "d" => "podcasts",
            "," => "settings",
            _ => return false,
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
    let pl = ui().global::<Player>();
    let in_anime = section == "anime";
    if section == "saved" && crate::saved::key(text) {
        return true;
    }
    if section == "news" && crate::news::key(text) {
        return true;
    }
    if section == "films" && crate::films::key(text) {
        return true;
    }
    if section == "read" && crate::read::key(text) {
        return true;
    }
    if section == "podcasts" && crate::podcasts::key(text) {
        return true;
    }
    if section == "mail" && crate::mail::key(text, shift) {
        return true;
    }
    if section == "settings" {
        // 1–9, then 0, - and = for the tenth to the twelfth
        if let Some(n) = text.parse::<usize>().ok().filter(|n| (0..=9).contains(n)).map(|n| if n == 0 { 10 } else { n }) {
            crate::settings::open_nth(n);
            return true;
        }
        if text == "-" {
            crate::settings::open_nth(11);
            return true;
        }
        if text == "=" {
            crate::settings::open_nth(12);
            return true;
        }
    }
    let page = ui().global::<crate::Nav>().get_page();
    // the week: a day sideways, and yours or everything
    if page == "anime-week" {
        let by = match text {
            "h" => -1,
            "l" => 1,
            t if is(t, Key::LeftArrow) => -1,
            t if is(t, Key::RightArrow) => 1,
            _ => 0,
        };
        if by != 0 {
            crate::anime::step_week_day(by);
            return true;
        }
        if text == "m" {
            let an = ui().global::<crate::Anime>();
            an.invoke_set_week_mine(!an.get_week_mine());
            return true;
        }
    }
    if page == "user" && crate::anime::profile_key(text) {
        return true;
    }
    match text {
        // on your list, / finds on the shelf; elsewhere in the room, on AniList
        "/" if page == "anime-list" => {
            let an = ui().global::<crate::Anime>();
            an.set_focus_list_find(an.get_focus_list_find() + 1);
        }
        "/" if in_anime => {
            let an = ui().global::<crate::Anime>();
            an.set_focus_search(an.get_focus_search() + 1);
        }
        "1" if in_anime => nav::go("anime"),
        "2" if in_anime => nav::go("anime-week"),
        "3" if in_anime => nav::go("anime-season"),
        "4" if in_anime => nav::go("anime-list"),
        "5" if in_anime => nav::go("anime-browse"),
        "6" if in_anime => nav::go("anime-social"),
        "r" if in_anime => ui().global::<crate::Anime>().invoke_refresh(),
        "g" => PENDING_G.with(|p| p.set(Some(Instant::now()))),
        "G" => nav::scroll_by(1e7),
        "j" => nav::scroll_by(90.0),
        "k" => nav::scroll_by(-90.0),
        "d" => nav::scroll_by(420.0),
        "u" => nav::scroll_by(-420.0),
        "/" => {
            let page = ui().global::<crate::Nav>().get_page();
            if !["today", "latest", "live", "history", "search"].contains(&page.as_str()) {
                nav::go("today");
            }
            let v = ui().global::<Videos>();
            v.set_focus_search(v.get_focus_search() + 1);
        }
        "1" => nav::go("today"),
        "2" => nav::go("latest"),
        "3" => nav::go("live"),
        "4" => nav::go("history"),
        "r" => ui().global::<Videos>().invoke_refresh(),
        "t" => cycle_theme(),
        " " | "p" if !pl.get_active() && crate::podcasts::sound_key(text) => {}
        "p" if pl.get_active() => pl.set_expanded(true),
        " " if pl.get_active() => player::toggle_pause(),
        t if is(t, Key::DownArrow) => nav::scroll_by(90.0),
        t if is(t, Key::UpArrow) => nav::scroll_by(-90.0),
        t if is(t, Key::PageDown) => nav::scroll_by(560.0),
        t if is(t, Key::PageUp) => nav::scroll_by(-560.0),
        t if is(t, Key::Home) => nav::scroll_by(-1e7),
        t if is(t, Key::End) => nav::scroll_by(1e7),
        t if is(t, Key::Escape) || is(t, Key::Backspace) => return nav::back(),
        _ => return false,
    }
    let _ = shift;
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

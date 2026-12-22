//! Where you are, and how you got there. A route is a short string: `today`,
//! `latest`, `live`, `history`, `search`, `channel:<id>`, `playlist:<id>`,
//! `anime`, `anime-week`, `anime-season`, `anime-list`, `anime-browse`,
//! `title:<anilist id>`, `character:<id>`, `person:<id>`, `studio:<id>`,
//! `user:<name>` (yours with no name), `saved`, `settings`, `settings:<section>`,
//! `news`, `news-latest`, `feed:<id>`, `story:<id>`, `films`, `films-calendar`,
//! `films-years`, `films-list` (`films-list:<shelf>`), `films-search`,
//! `film:<Wikidata item number>`, `film-person:<id>`, `film-set:<kind>:<id>`, `read`,
//! `read-find`, `read-list`, `book:<key>`, `reading:<key>:<chapter>`, `podcasts`,
//! `podcasts-shows`, `podcasts-moments`, `podcasts-kept`, `podcasts-find`,
//! `podcast:<id>`, `listening:<episode id>`. Moving between one room's own tabs
//! replaces the place you're at (a tab isn't a destination); anything else is a
//! step Back can undo, and Back puts you where you'd scrolled to.

use crate::{Nav, ui};
use slint::ComponentHandle;
use std::cell::RefCell;

const TABS: [&str; 28] = [
    "today", "latest", "live", "history", "search", "anime", "anime-week", "anime-season", "anime-list", "anime-browse", "anime-social", "settings", "news", "news-latest",
    "films", "films-calendar", "films-years", "films-list", "films-search", "read", "read-find", "read-list", "mail",
    "podcasts", "podcasts-shows", "podcasts-moments", "podcasts-kept", "podcasts-find",
];

struct Entry {
    route: String,
    scroll: f32,
}

thread_local! {
    static STACK: RefCell<Vec<Entry>> = RefCell::new(vec![Entry { route: "today".into(), scroll: 0.0 }]);
}

fn page_of(route: &str) -> &str {
    route.split(':').next().unwrap_or(route)
}

fn section_of(page: &str) -> &'static str {
    match page {
        "saved" => "saved",
        "settings" => "settings",
        "mail" => "mail",
        "news" | "news-latest" | "feed" | "story" => "news",
        "film" | "film-person" | "film-set" => "films",
        "read" | "read-find" | "read-list" | "book" | "reading" => "read",
        p if p.starts_with("films") => "films",
        "podcast" | "listening" => "podcasts",
        p if p.starts_with("podcasts") => "podcasts",
        "title" | "character" | "person" | "studio" | "user" => "anime",
        p if p.starts_with("anime") => "anime",
        _ => "videos",
    }
}

pub fn current() -> String {
    STACK.with(|s| s.borrow().last().map(|e| e.route.clone()).unwrap_or_default())
}

pub fn go(route: &str) {
    let nav = ui().global::<Nav>();
    let here = current();
    if here == route {
        // the same place again: to the top
        nav.set_scroll_y(0.0);
        dispatch(route, true);
        return;
    }
    let scroll = nav.get_scroll_y();
    let (from, to) = (page_of(&here), page_of(route));
    let replace = TABS.contains(&from) && TABS.contains(&to) && section_of(from) == section_of(to);
    STACK.with(|s| {
        let mut s = s.borrow_mut();
        if replace {
            s.pop();
        } else if let Some(top) = s.last_mut() {
            top.scroll = scroll;
        }
        s.push(Entry { route: route.to_string(), scroll: 0.0 });
        if s.len() > 60 {
            s.remove(0);
        }
    });
    show(route, 0.0);
}

pub fn back() -> bool {
    let social = ui().global::<crate::Social>();
    if ui().global::<Nav>().get_page() == "title" && social.get_from_title() {
        social.invoke_close_reader();
        return true;
    }
    let prev = STACK.with(|s| {
        let mut s = s.borrow_mut();
        if s.len() < 2 {
            return None;
        }
        s.pop();
        s.last().map(|e| (e.route.clone(), e.scroll))
    });
    match prev {
        Some((route, scroll)) => {
            show(&route, scroll);
            true
        }
        None => false,
    }
}

/// Somewhere else in place of where you are: Back won't come here (the
/// reader's next story is the same visit to the paper).
pub fn replace(route: &str) {
    STACK.with(|s| {
        let mut s = s.borrow_mut();
        s.pop();
        s.push(Entry { route: route.to_string(), scroll: 0.0 });
    });
    show(route, 0.0);
}

fn show(route: &str, scroll: f32) {
    let nav = ui().global::<Nav>();
    let page = page_of(route);
    if section_of(page) != "news" && nav.get_section() == "news" {
        crate::news::left();
    }
    if page != "reading" && nav.get_page() == "reading" {
        crate::read::reader_left();
    }
    if section_of(page) != "read" && nav.get_section() == "read" {
        crate::read::left();
    }
    if section_of(page) != "mail" && nav.get_section() == "mail" {
        crate::mail::left();
    }
    if section_of(page) != "podcasts" && nav.get_section() == "podcasts" {
        crate::podcasts::left();
    }
    nav.set_page(page.into());
    nav.set_section(section_of(page).into());
    nav.set_can_back(STACK.with(|s| s.borrow().len() > 1));
    nav.set_scroll_y(scroll);
    dispatch(route, false);
    // pages come back after their content: scroll there once it's laid out
    if scroll != 0.0 {
        slint::Timer::single_shot(std::time::Duration::from_millis(60), move || {
            ui().global::<Nav>().set_scroll_y(scroll);
        });
    }
}

fn dispatch(route: &str, again: bool) {
    if page_of(route) == "settings" {
        crate::settings::show(route);
    } else if page_of(route) == "saved" {
        crate::saved::show(again);
    } else if section_of(page_of(route)) == "mail" {
        crate::mail::show(route, again);
    } else if section_of(page_of(route)) == "news" {
        crate::news::show(route, again);
    } else if section_of(page_of(route)) == "read" {
        crate::read::show(route, again);
    } else if section_of(page_of(route)) == "podcasts" {
        crate::podcasts::show(route, again);
    } else if section_of(page_of(route)) == "films" {
        crate::films::show(route, again);
    } else if section_of(page_of(route)) == "anime" {
        crate::anime::show(route, again);
    } else {
        crate::videos::show(route, again);
    }
}

/// The keys scroll the page by `px` (negative: up).
/// To the top of the page.
pub fn scroll_top() {
    ui().global::<Nav>().set_scroll_y(0.0);
}

pub fn scroll_by(px: f32) {
    let nav = ui().global::<Nav>();
    nav.set_nudge(px);
    nav.set_nudge_tick(nav.get_nudge_tick().wrapping_add(1));
}

pub fn init() {
    let nav = ui().global::<Nav>();
    nav.on_go(|r| go(&r));
    nav.on_back(|| {
        back();
    });
}

//! Where you are, and how you got there. A route is a short string: its first
//! word is the page (`today`, `title:21`, `saved`, `settings:about`), and the
//! module that answers to that page shows it (each lists its own routes at the
//! top of its code). Moving between one room's own tabs replaces the place
//! you're at (a tab isn't a destination); anything else is a step Back can
//! undo, and Back puts you where you'd scrolled to.

use crate::{Nav, shell, ui};
use slint::ComponentHandle;
use std::cell::RefCell;

struct Entry {
    route: String,
    scroll: f32,
}

thread_local! {
    static STACK: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
}

fn page_of(route: &str) -> &str {
    route.split(':').next().unwrap_or(route)
}

/// The module a page belongs to, or the window's own `saved` and `settings`.
fn section_of(page: &str) -> &'static str {
    match page {
        "saved" => "saved",
        "settings" => "settings",
        p => shell::of_page(p).map(|m| m.info().id).unwrap_or("settings"),
    }
}

pub fn current() -> String {
    STACK.with(|s| s.borrow().last().map(|e| e.route.clone()).unwrap_or_default())
}

/// A page nobody here answers to (its module isn't on this computer) becomes
/// the list of modules.
fn known(route: &str) -> &str {
    let page = page_of(route);
    if page == "saved" || page == "settings" || shell::of_page(page).is_some() { route } else { "settings:modules" }
}

/// Where Tubcal opens.
pub fn go_home() {
    let home = shell::home();
    STACK.with(|s| *s.borrow_mut() = vec![Entry { route: home.clone(), scroll: 0.0 }]);
    let nav = ui().global::<Nav>();
    let page = page_of(&home);
    nav.set_page(page.into());
    nav.set_section(section_of(page).into());
    nav.set_can_back(false);
    nav.set_scroll_y(0.0);
    shell::section_shown(section_of(page));
    if page == "settings" {
        crate::settings::show(&home);
    }
}

/// The rooms have started: the one on the screen hears that it is.
pub(crate) fn arrived() {
    let route = current();
    if shell::of_page(page_of(&route)).is_some() {
        dispatch(&route, false);
    }
}

pub fn go(route: &str) {
    let route = known(route);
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
    let replace = shell::is_tab(from) && shell::is_tab(to) && section_of(from) == section_of(to);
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
    let section = ui().global::<Nav>().get_section();
    if shell::find(&section).is_some_and(|m| m.back()) {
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
    let route = known(route);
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
    let section = section_of(page);
    let (was_page, was) = (nav.get_page(), nav.get_section());
    if let Some(m) = shell::find(&was) {
        if was_page != page {
            m.page_left(&was_page);
        }
        if was != section {
            m.left();
        }
    }
    nav.set_page(page.into());
    nav.set_section(section.into());
    nav.set_can_back(STACK.with(|s| s.borrow().len() > 1));
    nav.set_scroll_y(scroll);
    shell::section_shown(section);
    dispatch(route, false);
    // pages come back after their content: scroll there once it's laid out
    if scroll != 0.0 {
        slint::Timer::single_shot(std::time::Duration::from_millis(60), move || {
            ui().global::<Nav>().set_scroll_y(scroll);
        });
    }
}

fn dispatch(route: &str, again: bool) {
    match page_of(route) {
        "settings" => crate::settings::show(route),
        "saved" => crate::saved::show(again),
        page => {
            if let Some(m) = shell::of_page(page) {
                m.show(route, again);
            }
        }
    }
}

/// To the top of the page.
pub fn scroll_top() {
    ui().global::<Nav>().set_scroll_y(0.0);
}

/// The keys scroll the page by `px` (negative: up).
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

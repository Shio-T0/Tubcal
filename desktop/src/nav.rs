//! Where you are, and how you got there. A route is a short string: `today`,
//! `latest`, `live`, `history`, `search`, `channel:<id>`, `playlist:<id>`,
//! `saved`, `settings`. Moving between the Videos room's own tabs replaces the
//! place you're at (a tab isn't a destination); anything else is a step Back
//! can undo, and Back puts you where you'd scrolled to.

use crate::{Nav, ui};
use slint::ComponentHandle;
use std::cell::RefCell;

const TABS: [&str; 5] = ["today", "latest", "live", "history", "search"];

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
        crate::videos::show(route, true);
        return;
    }
    let scroll = nav.get_scroll_y();
    let replace = TABS.contains(&page_of(&here)) && TABS.contains(&page_of(route));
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

fn show(route: &str, scroll: f32) {
    let nav = ui().global::<Nav>();
    let page = page_of(route);
    nav.set_page(page.into());
    nav.set_section(section_of(page).into());
    nav.set_can_back(STACK.with(|s| s.borrow().len() > 1));
    nav.set_scroll_y(scroll);
    crate::videos::show(route, false);
    // pages come back after their content: scroll there once it's laid out
    if scroll != 0.0 {
        slint::Timer::single_shot(std::time::Duration::from_millis(60), move || {
            ui().global::<Nav>().set_scroll_y(scroll);
        });
    }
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

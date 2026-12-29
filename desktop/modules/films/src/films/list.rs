//! Your library, shelf by shelf, and the calendar of what you follow.

use super::gather::{self, Coming, SHELVES};
use super::meta::Kind;
use super::{addons, fl, model, row, store};
use crate::images::{self, Size};
use crate::{Choice, Film, FilmDay, fmt, nav, pool};
use slint::{ModelRc, VecModel};
use std::cell::Cell;

const DAY: i64 = 86400;

thread_local! {
    static ASKED: Cell<i64> = const { Cell::new(0) };
}

pub fn init() {
    let f = fl();
    f.on_set_list(|k| nav::go(&format!("films-list:{k}")));
    f.on_set_list_kind(|k| {
        store::set_view("list-kind", &k);
        lay();
    });
}

pub fn show(which: &str) {
    if SHELVES.iter().any(|s| s.0 == which) {
        store::set_view("list", which);
    }
    lay();
}

/// A list of yours changed.
pub fn changed() {
    let here = nav::current();
    if here.starts_with("films-list") {
        lay();
    }
}

fn lay() {
    let f = fl();
    let kept = store::view("list");
    let which = SHELVES.iter().map(|s| s.0).find(|s| *s == kept).unwrap_or(SHELVES[0].0);
    let kind = store::view("list-kind");
    // a shelf with nothing on it stays out of the way, but for the first
    let lists: Vec<Choice> = SHELVES
        .iter()
        .filter(|(k, _)| *k == which || *k == SHELVES[0].0 || !gather::shelf(k, None).is_empty())
        .map(|(k, name)| Choice { key: (*k).into(), label: (*name).into(), ..Default::default() })
        .collect();
    f.set_lists(ModelRc::new(VecModel::from(lists)));
    f.set_list(which.into());
    f.set_list_kind(kind.as_str().into());
    let keys: Vec<String> = gather::shelf(which, Kind::of(&kind)).into_iter().map(|k| k.key).collect();
    super::fill(&keys, changed);
    f.set_listed(model(super::titles(keys).iter().map(row).collect()));
}

// ── the calendar ────────────────────────────────────────────────────────────

pub fn calendar(again: bool) {
    let now = fmt::now();
    if !again && now - ASKED.get() < 3600 {
        return;
    }
    ASKED.set(now);
    let f = fl();
    f.set_days_loading(true);
    let keys = gather::followed();
    pool::bg(
        move || {
            let start = fmt::day_start(0);
            gather::coming(&addons::titles_of(&keys), start - 7 * DAY, start + 120 * DAY)
        },
        move |coming| {
            let f = fl();
            f.set_days_loading(false);
            f.set_days(ModelRc::new(VecModel::from(days(coming, now))));
        },
    );
}

fn days(coming: Vec<Coming>, now: i64) -> Vec<FilmDay> {
    let mut out: Vec<(String, Vec<Film>)> = Vec::new();
    for c in coming {
        let title = gather::day_words(c.at, now);
        let line = Film {
            key: c.key.as_str().into(),
            watched: store::watched(&c.plays),
            plays: c.plays.into(),
            title: c.name.into(),
            line: c.label.into(),
            still: images::get(&c.still, Size::Thumb),
            still_url: c.still.into(),
            ..Default::default()
        };
        match out.last_mut() {
            Some(d) if d.0 == title => d.1.push(line),
            _ => out.push((title, vec![line])),
        }
    }
    out.into_iter().map(|(title, items)| FilmDay { today: title == "Today", title: title.into(), items: model(items) }).collect()
}

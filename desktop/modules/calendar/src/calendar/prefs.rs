//! How the pages are set, kept in `desktop.json` under `calendar`.

use serde::{Deserialize, Serialize};
use std::cell::RefCell;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// The day a week begins on: 0 is Monday.
    pub week: u32,
    pub twelve: bool,
    pub weekend: bool,
    pub numbers: bool,
    /// The hours your day has.
    pub begin: u32,
    pub till: u32,
    /// Minutes a new event takes.
    pub long: i64,
    /// Minutes between looks at the servers; 0 only when asked.
    pub every: i64,
    pub zones: Vec<String>,
    pub cards: bool,
    pub view: String,
    /// How many days "days" are.
    pub days: i64,
    pub aside: bool,
    pub zoom: f32,
    /// Where new events and tasks go.
    pub usual: i64,
    pub usual_tasks: i64,
    pub tasks_done: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            week: 0,
            twelve: false,
            weekend: true,
            numbers: false,
            begin: 8,
            till: 20,
            long: 60,
            every: 5,
            zones: vec![],
            cards: true,
            // a week by the hour is too narrow to read on a phone
            view: if cfg!(phone) { "days" } else { "week" }.into(),
            days: 3,
            aside: true,
            zoom: 48.0,
            usual: 0,
            usual_tasks: 0,
            tasks_done: false,
        }
    }
}

thread_local! {
    static KEPT: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

pub fn get() -> Prefs {
    KEPT.with(|k| {
        k.borrow_mut()
            .get_or_insert_with(|| {
                // a test isn't told by what somebody chose on this computer
                let kept = if cfg!(test) { Default::default() } else { crate::local::get("calendar") };
                let mut p: Prefs = serde_json::from_value(kept).unwrap_or_default();
                // a file somebody wrote in by hand
                p.week %= 7;
                (p.begin, p.till) = (p.begin.min(22), p.till.clamp(p.begin.min(22) + 1, 24));
                (p.long, p.days, p.zoom) = (p.long.clamp(5, 1440), p.days.clamp(2, 6), p.zoom.clamp(26.0, 140.0));
                p.zones.truncate(2);
                p
            })
            .clone()
    })
}

pub fn edit(f: impl FnOnce(&mut Prefs)) {
    let was = get();
    let mut p = was.clone();
    f(&mut p);
    if p != was {
        crate::local::set("calendar", serde_json::to_value(&p).unwrap_or_default());
        KEPT.with(|k| *k.borrow_mut() = Some(p));
    }
}

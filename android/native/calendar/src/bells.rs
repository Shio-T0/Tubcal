//! Reminders on the phone ring with Tubcal closed and the screen off, so it's Android
//! that keeps them. Whenever the calendars change, Kotlin gets everything that rings in
//! the coming weeks, with its words; it sets an alarm for the first of them and shows
//! the notice without asking here again. What was done with one comes back (`pressed`).

use crate::bridge::{self, tell};
use crate::calendar::remind::{self, Bell};
use crate::calendar::{deeds, post, prefs, room, store, time, views};
use chrono::NaiveDateTime;
use serde_json::{Value, json};
use slint::{Timer, TimerMode};
use std::cell::RefCell;
use std::time::Duration;

/// As far ahead as they're given; each day's look at the servers brings the next.
const AHEAD: i64 = 21 * 86_400;
const MOST: usize = 120;

thread_local! {
    static LATER: Timer = Timer::default();
    static TOLD: RefCell<Value> = const { RefCell::new(Value::Null) };
}

pub fn start() {
    look();
}

pub fn later() {
    LATER.with(|t| t.start(TimerMode::SingleShot, Duration::from_millis(400), look));
}

/// Works out what's to ring, and tells Kotlin when that's different.
pub fn look() {
    let (cals, accounts) = (room::cals(), room::accounts());
    let mine = |id: &str| {
        let mut v = accounts.iter().find(|a| a.id == id).map(|a| a.mine.clone()).unwrap_or_default();
        v.extend(post::addresses());
        v
    };
    let all = store::with(|c| remind::upcoming(c, &cals, &mine, time::now() + AHEAD)).unwrap_or_default();
    let v: Value = all.iter().take(MOST).map(line).collect();
    if TOLD.with(|t| t.replace(v.clone()) != v) {
        tell(json!({ "what": "bells", "all": v }));
    }
}

/// Kotlin lost them: they're told again.
pub fn again() {
    TOLD.with(|t| *t.borrow_mut() = Value::Null);
    look();
}

fn line(b: &Bell) -> Value {
    json!({
        "key": format!("{}|{}", b.item, b.day), "mins": b.mins, "at": b.at, "until": if b.task { b.start.at() + 86_400 } else { b.end.max(b.start.at() + 900) },
        "title": if b.title.is_empty() { "Reminder" } else { &b.title }, "words": words(b),
        "place": if b.place == b.call { "" } else { &b.place }, "call": b.call, "task": b.task,
    })
}

/// When it is, as it's read at the moment it rings, and for as long as the notice stands.
fn words(b: &Bell) -> String {
    let p = prefs::get();
    let rings = time::local(b.at).date();
    let from = b.start.local();
    let day = match (from.date() - rings).num_days() {
        0 => "Today".to_string(),
        1 => "Tomorrow".into(),
        _ => views::short_day(from.date()),
    };
    if b.start.is_day() {
        return if b.task { format!("Due {}", if day.starts_with('T') { day.to_lowercase() } else { day }) } else { day };
    }
    let to: NaiveDateTime = time::local(b.end);
    let hours = if b.task || to.date() != from.date() { time::hour_words(from.time(), p.twelve) } else { views::hours_words(from.time(), to.time(), p.twelve) };
    match (from.date() == rings, b.task) {
        (true, true) => format!("Due at {hours}"),
        (true, _) => hours,
        (false, true) => format!("Due {}, {hours}", if day.starts_with('T') { day.to_lowercase() } else { day }),
        _ => format!("{day}, {hours}"),
    }
}

/// It rang, and what was pressed: "rang", "done", "tomorrow", or for how many minutes it's put off.
pub fn heard(a: &Value) {
    let key = bridge::s(a, "key");
    let Some((item, day)) = deeds::split(key) else { return };
    let again = match bridge::s(a, "does") {
        "tomorrow" => time::moment((time::today() + chrono::Duration::days(1)).and_hms_opt(9, 0, 0).unwrap_or_default(), time::here()),
        n => n.parse::<i64>().map_or(0, |m| time::now() + m * 60),
    };
    store::with(|c| store::ring(c, item, day, bridge::n(a, "mins"), again));
    if bridge::s(a, "does") == "done" {
        room::done(key);
    }
    look();
}

/// The desktop's cards aren't here.
pub fn pressed(_: usize, _: &str) {}
pub fn pose() {}

//! Reminders while Tubcal is open: a card in the corner of whatever room you're in, and
//! a notice from the desktop when you're somewhere else. A card that's still there when
//! Tubcal closes comes back with it, for as long as it's of use.

use super::remind::{self, Bell};
use super::room::{self, rows_of, ss};
use super::{prefs, store, time};
use crate::{BellCard, actions, desk, nav, toast};
use slint::{Timer, TimerMode};
use std::cell::RefCell;
use std::time::Duration;

#[derive(Default)]
struct Ringing {
    /// What rings within the next half hour.
    ahead: Vec<Bell>,
    shown: Vec<Bell>,
}

thread_local! {
    static ALL: RefCell<Ringing> = RefCell::default();
    static LATER: Timer = Timer::default();
    static TICK: Timer = Timer::default();
}

const AHEAD: i64 = 1800;
const MOST: usize = 4;

pub fn start() {
    TICK.with(|t| t.start(TimerMode::Repeated, Duration::from_secs(5), tick));
    later();
}

/// The calendars changed: what's to ring is worked out again.
pub fn later() {
    LATER.with(|t| t.start(TimerMode::SingleShot, Duration::from_millis(400), look));
}

fn look() {
    let (cals, accounts) = (room::cals(), room::accounts());
    let mine = |id: &str| {
        let mut v = accounts.iter().find(|a| a.id == id).map(|a| a.mine.clone()).unwrap_or_default();
        v.extend(super::post::addresses());
        v
    };
    let v = store::with(|c| remind::upcoming(c, &cals, &mine, time::now() + AHEAD)).unwrap_or_default();
    ALL.with(|a| {
        let mut a = a.borrow_mut();
        // a card of something that was moved, done or deleted goes
        let still = |b: &Bell| v.iter().any(|x| (x.item, &x.day, x.start) == (b.item, &b.day, b.start));
        a.shown.retain(still);
        a.ahead = v;
    });
    tick();
}

fn same(a: &Bell, b: &Bell) -> bool {
    a.item == b.item && a.day == b.day
}

fn tick() {
    let now = time::now();
    let p = prefs::get();
    let due: Vec<Bell> = ALL.with(|a| {
        let mut a = a.borrow_mut();
        let due: Vec<Bell> = a.ahead.extract_if(.., |b| b.at <= now).collect();
        // one card for a thing, however many reminders it has
        due.into_iter()
            .filter(|b| match a.shown.iter_mut().find(|x| same(x, b)) {
                Some(x) if x.mins == b.mins => false,
                Some(x) => {
                    rung(x, 0);
                    *x = b.clone();
                    true
                }
                None => {
                    a.shown.push(b.clone());
                    true
                }
            })
            .collect()
    });
    for b in &due {
        if !p.cards || !desk::in_front() {
            let when = remind::how_soon(b, p.twelve);
            desk::notice("x-office-calendar", if b.title.is_empty() { "Reminder" } else { &b.title }, &[up(&when), b.place.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "));
        }
    }
    ALL.with(|a| {
        let mut a = a.borrow_mut();
        // over: it helps nobody any more
        a.shown.retain(|b| {
            let keep = p.cards && if b.task { now < b.start.at() + 86_400 } else { now < b.end.max(b.start.at() + 900) };
            if !keep {
                rung(b, 0);
            }
            keep
        });
    });
    show();
}

fn up(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn rung(b: &Bell, again: i64) {
    store::with(|c| store::ring(c, b.item, &b.day, b.mins, again));
}

fn show() {
    let p = prefs::get();
    let tints: std::collections::HashMap<i64, u8> = room::cals().iter().map(|k| (k.id, k.tint)).collect();
    let v = ALL.with(|a| {
        a.borrow()
            .shown
            .iter()
            .take(MOST)
            .map(|b| BellCard {
                title: ss(if b.title.is_empty() { "Reminder" } else { &b.title }),
                when: ss(up(&remind::how_soon(b, p.twelve))),
                place: ss(if b.place == b.call { "" } else { &b.place }),
                call: !b.call.is_empty(),
                task: b.task,
                tint: i32::from(tints.get(&b.cal).copied().unwrap_or(1)),
            })
            .collect::<Vec<_>>()
    });
    let g = room::m();
    if let Some(l) = rows_of(&g.get_bells(), v) {
        g.set_bells(l);
    }
}

pub fn pressed(i: usize, k: &str) {
    let Some(b) = ALL.with(|a| {
        let mut a = a.borrow_mut();
        (i < a.shown.len()).then(|| a.shown.remove(i))
    }) else {
        return;
    };
    let key = format!("{}|{}", b.item, b.day);
    let again = match k {
        "tomorrow" => time::moment((time::today() + chrono::Duration::days(1)).and_hms_opt(9, 0, 0).unwrap_or_default(), time::here()),
        n => n.parse::<i64>().map_or(0, |m| time::now() + m * 60),
    };
    if b.item > 0 {
        rung(&b, again);
    }
    match k {
        "join" => actions::open_web(&b.call),
        "open" => nav::go(&format!("calendar:event:{key}")),
        "done" => room::done(&key),
        _ => {}
    }
    if again > 0 {
        toast::say(&format!("Again {}", if k == "tomorrow" { "tomorrow at 9".to_string() } else { format!("at {}", time::hour_words(time::local(again).time(), prefs::get().twelve)) }));
    }
    show();
    later();
}

/// Two cards to look at.
pub fn pose() {
    let now = time::now();
    let b = |title: &str, mins: i64, place: &str, call: &str, task: bool| Bell { item: 0, cal: 0, day: title.into(), mins, at: now, start: time::When::here(time::local(now + mins * 60)), end: now + mins * 60 + 3600, title: title.into(), place: place.into(), call: call.into(), task };
    ALL.with(|a| a.borrow_mut().shown = vec![b("Plans for the spring garden", 10, "Room 4", "https://meet.jit.si/garden", false), b("Water the bonsai", 60, "", "", true)]);
    show();
}

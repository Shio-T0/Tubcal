//! Calendar on the phone: the desktop room's own work (desktop/modules/calendar), on one
//! thread of its own, as on the desktop's window: the accounts and the servers, the
//! line that's typed, the editor, the questions, what can be undone. What it puts into
//! its properties (`build.rs`) is what Kotlin draws, and a press there is one of its
//! callbacks here. Only the pages with days on them are asked for one by one (`pages`).
//!
//! What's said without being asked: `{"what": "face", "Calendar": {…}, "Draft": {…}}`
//! with whatever changed, `new` when the pages may be different, `on` when the room
//! itself went to another day, `bells` (`bells`), `letter`, and the window's own things
//! (native/core/src/stands.rs).
#![allow(dead_code)]
#![recursion_limit = "256"]

use tubcal_core::*;

#[allow(unused, unreachable_code)]
mod data {
    include!(concat!(env!("OUT_DIR"), "/data.rs"));
}
pub use data::*;

pub mod bells;
#[path = "../../../../desktop/modules/calendar/src/calendar/mod.rs"]
mod calendar;
pub mod files;
mod pages;

use agenda::{Keeper, Letter, Say, Sender};
use bridge::{Answer, n, s, tell, yes};
use calendar::{edit, post, prefs, room, settings, store, time, work};
use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::time::Duration;

// ── the window, as far as the room asks for it ───────────────────────────────

pub struct Ui;

impl slint::ComponentHandle for Ui {}

pub fn ui() -> &'static Ui {
    &Ui
}

impl Ui {
    /// How much is still to come today.
    pub fn set_left(&self, n: i32) {
        if LEFT.with(|l| l.replace(n)) != n {
            tell(json!({ "what": "left", "n": n }));
        }
    }
}

thread_local! {
    static LEFT: Cell<i32> = const { Cell::new(0) };
    /// Settings are open, or the page of an account.
    static SETTINGS: Cell<bool> = const { Cell::new(false) };
    /// Which page Kotlin has.
    static AT: RefCell<(String, NaiveDate)> = RefCell::default();
    /// What Kotlin last knew the pages go by.
    static SET: RefCell<Value> = const { RefCell::new(Value::Null) };
    /// The addresses Mail can write from.
    static MAIL: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

pub fn section() -> slint::SharedString {
    if SETTINGS.with(Cell::get) { "settings".into() } else { "calendar".into() }
}

pub fn take_keys() {}

/// The room has read its calendars again. Where it is may be its own doing: a day that
/// was looked up, something new on another one.
pub fn drawn(view: &str, on: NaiveDate) {
    let new = AT.with(|a| {
        let new = (view.to_string(), on);
        a.replace(new.clone()) != new
    });
    if new {
        tell(json!({ "what": "on", "view": view, "on": on.format("%Y-%m-%d").to_string() }));
    }
    let set = pages::set();
    if SET.with(|x| x.replace(set.clone()) != set) {
        tell(set);
    }
    tell(json!({ "what": "new" }));
}

// ── letters, through the Mail module ─────────────────────────────────────────

struct Post;

impl Sender for Post {
    fn addresses(&self) -> Vec<String> {
        MAIL.with(|m| m.borrow().clone())
    }
    fn send(&self, l: Letter) -> Result<(), String> {
        let to: Vec<Value> = l.to.iter().map(|(name, mail)| json!({ "name": name, "mail": mail })).collect();
        tell(json!({ "what": "letter", "letter": { "from": l.from, "to": to, "subject": l.subject, "words": l.words, "ics": l.ics, "method": l.method } }));
        Ok(())
    }
}

/// Whose mail it was.
fn me(a: &Value) -> Vec<String> {
    a["me"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

// ── from Kotlin ──────────────────────────────────────────────────────────────

phone!("tubcal/calendar/Lib", open, call);

/// The tests' own servers, kept from one start to the next: a debug build that was given
/// them never shows a made-up account to the real ones.
#[cfg(debug_assertions)]
fn stand_ins() {
    let Some(all) = std::fs::read(local::state_dir().join("stand-ins")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
    for (k, v) in all.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("TUBCAL_")) {
        // SAFETY: nothing here has asked for it yet
        unsafe { std::env::set_var(k, v.as_str().unwrap_or("")) };
    }
}

fn open() -> Result<(), String> {
    #[cfg(debug_assertions)]
    stand_ins();
    slint::run("tubcal-calendar", calendar::init, || {
        let mut m = faces(false);
        if !m.is_empty() {
            m.insert("what".into(), "face".into());
            tell(m.into());
        }
    })
    .map_err(|e| format!("Calendar can't start: {e}"))
}

fn call(what: &str, a: Value) -> Answer {
    // a round with every server takes its time, and the pages go on meanwhile
    if what == "check" {
        work::look(None, false);
        work::settle(Duration::from_secs(50));
        slint::ask(bells::look);
        return Ok(Value::Null);
    }
    let what = what.to_string();
    slint::ask(move || here(&what, a)).unwrap_or_else(|| Err("Something went wrong inside Calendar.".into()))
}

fn moment(v: &Value, k: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s(v, k), "%Y-%m-%dT%H:%M").ok()
}

/// On the room's own thread.
fn here(what: &str, a: Value) -> Answer {
    let nothing = Ok(Value::Null);
    let day = || pages::day(s(&a, "on")).unwrap_or_else(time::today);
    let strange = |w: &str| Err(format!("Calendar doesn't know “{w}”."));
    match what {
        "all" => {
            let mut m = faces(true);
            m.insert("what".into(), "face".into());
            tell(m.into());
            tell(json!({ "what": "left", "n": LEFT.with(Cell::get) }));
            tell(pages::set());
            nothing
        }
        // a callback of the room's, by its name
        "do" => {
            let args = a["args"].as_array().cloned().unwrap_or_default();
            if pressed(s(&a, "of"), s(&a, "name"), &args) { nothing } else { strange(s(&a, "name")) }
        }
        "put" => {
            if given(s(&a, "of"), s(&a, "name"), &a["value"]) { nothing } else { strange(s(&a, "name")) }
        }

        // ── the window's part ──
        "start" => {
            time::moved_to(s(&a, "zone"));
            work::rest(!yes(&a, "front"));
            shell::know(a["modules"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect());
            if shell::has("mail") {
                agenda::send_by(&Post);
            }
            // there's always one to write in
            store::with(|c| if store::calendars(c).is_empty() { calendar::deeds::home(c, 0, false); });
            calendar::start();
            Ok(json!({ "view": prefs::get().view }))
        }
        "front" => {
            desk::front(yes(&a, "on"));
            nothing
        }
        // Tubcal isn't on the screen any more: letters don't wait, and the servers aren't
        // asked by the clock. True: something of yours hasn't gone out yet
        "rest" => {
            post::flush();
            work::rest(true);
            Ok(json!(room::accounts().iter().any(|k| store::with(|c| store::waiting_at_all(c, &k.id)).unwrap_or(0) > 0)))
        }
        "wake" => {
            work::rest(false);
            nothing
        }
        // the clock went on, or the phone travelled
        "minute" => {
            if time::moved_to(s(&a, "zone")) {
                room::changed();
            }
            room::minute();
            nothing
        }
        "taken" => {
            toast::taken(n(&a, "n"));
            nothing
        }
        "settings" => {
            SETTINGS.with(|x| x.set(yes(&a, "on")));
            if yes(&a, "on") {
                settings::shown();
            }
            nothing
        }
        "forget" => {
            calendar::forget();
            nothing
        }

        // ── the pages ──
        "page" => Ok(pages::page(s(&a, "view"), day(), n(&a, "lines").clamp(0, 40) as usize, a["least"].as_f64().unwrap_or(0.25) as f32)),
        "at" => {
            AT.with(|x| *x.borrow_mut() = (s(&a, "view").into(), day()));
            room::be_at(s(&a, "view"), day());
            nothing
        }
        "one" => Ok(pages::one(day())),
        "small" => Ok(pages::small(day(), pages::day(s(&a, "chosen")))),
        "times" => Ok(pages::times(s(&a, "key"))),
        "find" => Ok(pages::find(s(&a, "words"))),
        // where one of the room's own addresses leads
        "route" => {
            room::route(s(&a, "route"), true);
            nothing
        }
        // something new there
        "draw" => {
            if let (Some(from), Some(to)) = (moment(&a, "from"), moment(&a, "to")) {
                edit::draw(from, to, yes(&a, "whole"));
            }
            nothing
        }
        "new" => {
            edit::on_day(day(), yes(&a, "task"));
            nothing
        }
        "task" => {
            edit::task();
            nothing
        }
        // and something that's there goes elsewhere
        "shift" => {
            if let (Some(from), Some(to)) = (moment(&a, "from"), moment(&a, "to")) {
                room::shift(s(&a, "key"), from, to, yes(&a, "whole"));
            }
            nothing
        }

        // ── the computer ──
        "shares" => calendar::share::all(s(&a, "kind")).map(Value::Object),
        "take" => {
            calendar::share::put(s(&a, "kind"), a["changes"].as_object().unwrap_or(&Default::default()))?;
            room::changed();
            nothing
        }

        // ── files ──
        "picked" => {
            files::picked(std::path::Path::new(s(&a, "path")));
            nothing
        }
        "bring" => {
            files::read(std::path::Path::new(s(&a, "path")), room::bring_file);
            nothing
        }
        // an address of a calendar, from another app
        "subscribe" => {
            settings::open("feed");
            CalendarPrefs::now().set_address(s(&a, "url").into());
            nothing
        }

        // ── reminders ──
        "bells" => {
            bells::again();
            nothing
        }
        "heard" => {
            bells::heard(&a);
            nothing
        }

        // ── mail ──
        "mail" => {
            let new: Vec<String> = me(&a);
            if MAIL.with(|m| m.replace(new.clone())) != new {
                bells::later();
            }
            nothing
        }
        "invite look" => Ok(post::Desk.look(s(&a, "ics"), &me(&a), s(&a, "from")).map_or(Value::Null, |l| json!(l.card(s(&a, "from"))))),
        "invite put" => {
            let say = match s(&a, "say") {
                "yes" => Some(Say::Yes),
                "maybe" => Some(Say::Maybe),
                "no" => Some(Say::No),
                _ => None,
            };
            let said = std::rc::Rc::new(RefCell::new(None));
            let to = said.clone();
            post::Desk.put(s(&a, "ics"), &me(&a), say, Box::new(move |r| *to.borrow_mut() = Some(r)));
            let r = said.borrow_mut().take();
            r.unwrap_or(Ok(String::new())).map(Value::from)
        }
        "invite open" => {
            post::Desk.open(s(&a, "ics"));
            nothing
        }

        // the tests' own servers, never the real ones
        #[cfg(debug_assertions)]
        "stand ins" => {
            let _ = std::fs::write(local::state_dir().join("stand-ins"), a.to_string());
            stand_ins();
            nothing
        }
        #[cfg(debug_assertions)]
        "drive" => {
            let (cmd, rest) = s(&a, "words").split_once(' ').unwrap_or((s(&a, "words"), ""));
            Ok(json!(room::drive(cmd, rest)))
        }
        _ => strange(what),
    }
}

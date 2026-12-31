//! The editor beside the page: what it holds until it's saved, and what each field
//! means. Nothing's written before Save; leaving with changes offers them back.

use super::deeds;
use super::event::{self, Event, Guest, Item, Reach};
use super::ics::Prop;
use super::room::{self, choice, short, ss, vm};
use super::rule::{self, Freq, Nth, Rule};
use super::store::{self, Cal, Kind};
use super::time::{self, When, Zone};
use super::{post, prefs, quick, remind, settings, views};
use crate::{Draft, GuestLine, toast, ui};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use slint::ComponentHandle;
use std::cell::RefCell;

fn d() -> Draft<'static> {
    ui().global::<Draft>()
}

#[derive(Clone)]
struct Ed {
    /// What's changed; empty for something new.
    key: String,
    was: Event,
    e: Event,
    was_cal: i64,
    cal: i64,
    /// The times on the clock of `zone`; `to` is where it ends, for whole days midnight
    /// after the last.
    from: NaiveDateTime,
    to: NaiveDateTime,
    whole: bool,
    dated: bool,
    zone: Zone,
    /// The hours it had before it became a whole day.
    hours: Option<(NaiveTime, i64)>,
    rule: Option<Rule>,
    /// The rule is written out in its own fields.
    own: bool,
    /// The reminders were chosen; until then they're the calendar's usual ones.
    bells: bool,
    meet: bool,
    all: bool,
    zones: bool,
}

thread_local! {
    static ED: RefCell<Option<Ed>> = const { RefCell::new(None) };
}

fn with_ed<T>(f: impl FnOnce(&mut Ed) -> T) -> Option<T> {
    ED.with(|x| x.borrow_mut().as_mut().map(f))
}

fn now() -> Option<Ed> {
    ED.with(|x| x.borrow().clone())
}

pub fn is(key: &str) -> bool {
    now().is_some_and(|x| x.key == key)
}

pub fn fresh() -> bool {
    now().is_some_and(|x| x.key.is_empty())
}

/// Reads an hour as people write it: "9", "9:30", "0930", "9.30", "3pm", "15h", "noon".
pub fn hour_in(t: &str) -> Option<NaiveTime> {
    let t: String = t.trim().to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    match t.as_str() {
        "noon" | "midday" => return NaiveTime::from_hms_opt(12, 0, 0),
        "midnight" => return NaiveTime::from_hms_opt(0, 0, 0),
        _ => {}
    }
    let (t, half) = match t.trim_end_matches('.').replace("a.m", "am").replace("p.m", "pm") {
        s if s.ends_with("am") || s.ends_with('a') => (s.trim_end_matches('m').trim_end_matches('a').to_string(), Some(false)),
        s if s.ends_with("pm") || s.ends_with('p') => (s.trim_end_matches('m').trim_end_matches('p').to_string(), Some(true)),
        s => (s, None),
    };
    let t = t.trim_end_matches('h').to_string();
    let (h, m) = match t.split_once([':', '.', 'h']) {
        Some((h, m)) => (h.to_string(), m.to_string()),
        None if t.len() > 2 && t.len() < 5 => (t.get(..t.len() - 2)?.to_string(), t.get(t.len() - 2..)?.to_string()),
        None => (t, "0".into()),
    };
    let (mut h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    match half {
        Some(_) if h == 0 || h > 12 => return None,
        Some(true) if h < 12 => h += 12,
        Some(false) if h == 12 => h = 0,
        _ => {}
    }
    if h == 24 && m == 0 {
        h = 0;
    }
    NaiveTime::from_hms_opt(h, m, 0)
}

/// A day as it's written in a field: "3 april", "friday", "tomorrow", "2026-04-03".
pub fn day_in(t: &str) -> Option<NaiveDate> {
    if let Ok(d) = NaiveDate::parse_from_str(t.trim(), "%Y-%m-%d") {
        return Some(d);
    }
    let q = quick::read(t, time::local(time::now()), 60);
    q.dated.then(|| q.event.start.map(|s| s.local().date())).flatten()
}

// ── opening ─────────────────────────────────────────────────────────────────

fn begin(key: &str, e: Event, cal: i64) {
    let start = e.start;
    let zone = match start.map(|s| s.zone()) {
        // a server writes in UTC what was typed on somebody's clock: read on this one
        Some(Zone::Utc) | None => Zone::Named(time::here()),
        Some(Zone::Floating) if start.is_some_and(|s| s.is_day()) => Zone::Named(time::here()),
        Some(z) => z,
    };
    let on = |w: When| match (w, zone) {
        (When::Day(d), _) => d.and_time(NaiveTime::MIN),
        (w, Zone::Named(z)) => time::clock(w.at(), z),
        (w, _) => w.local(),
    };
    let from = start.map_or_else(|| time::today().and_time(NaiveTime::MIN), on);
    let whole = start.is_none_or(|s| s.is_day());
    let to = match e.end {
        Some(x) if !e.task => on(x).max(from),
        _ if whole => from + Duration::days(1),
        _ => from,
    };
    let own = e.rule.as_ref().is_some_and(|r| repeat_key(r, from).is_empty());
    let more = e.free || e.private || e.tint > 0 || !e.link.is_empty() || (1..=4).contains(&e.weight);
    let mut x = Ed {
        key: key.into(),
        was: e.clone(),
        was_cal: cal,
        cal,
        from,
        to,
        whole,
        dated: start.is_some(),
        zone,
        hours: None,
        rule: e.rule.clone(),
        own,
        bells: !key.is_empty() || !e.alarms.is_empty(),
        meet: false,
        all: more,
        zones: false,
        e,
    };
    usual_bells(&mut x);
    // leaving it untouched isn't a change
    x.was.alarms = x.e.alarms.clone();
    put(x);
}

/// Opens the panel on it, with every field filled.
fn put(x: Ed) {
    let g = d();
    g.set_title(ss(&x.e.title));
    g.set_place(ss(&x.e.place));
    g.set_notes(ss(event::plain(&x.e.notes)));
    g.set_link(ss(&x.e.link));
    g.set_guest("".into());
    g.set_people(vm(vec![]));
    g.set_wrong("".into());
    let (key, fresh) = (x.key.clone(), x.key.is_empty());
    ED.with(|e| *e.borrow_mut() = Some(x));
    room::m().set_chosen(ss(key));
    shown();
    room::panel_is("edit");
    if fresh {
        g.set_focus_title(g.get_focus_title() + 1);
    }
    room::ghosts();
}

/// The calendar something new goes into.
fn usual(task: bool) -> i64 {
    let p = prefs::get();
    store::with(|c| deeds::home(c, if task { p.usual_tasks } else { p.usual }, task)).unwrap_or(0)
}

fn blank(from: NaiveDateTime, to: NaiveDateTime, whole: bool) -> Event {
    let mut e = event::blank(if whole { When::Day(from.date()) } else { When::here(from) });
    e.end = Some(if whole { When::Day(event::last_day(from, to).max(from.date()) + Duration::days(1)) } else { When::here(to) });
    e
}

/// Something new at times that were pressed or drawn. An open one that's new moves there.
pub fn draw(from: NaiveDateTime, to: NaiveDateTime, whole: bool) {
    if room::m().get_panel() == "edit" && fresh() {
        times(from, to, whole);
        let g = d();
        return g.set_focus_title(g.get_focus_title() + 1);
    }
    leave();
    begin("", blank(from, to, whole), usual(false));
}

/// Something new on a day: at the next good hour of it.
pub fn on_day(day: NaiveDate, task: bool) {
    leave();
    let p = prefs::get();
    if task {
        return begin("", Event { uid: event::new_uid(), task: true, start: Some(When::Day(day)), ..Default::default() }, usual(true));
    }
    let now = time::local(time::now());
    let h = if day == now.date() { (now.hour() + 1).clamp(p.begin, 23) } else { p.begin.max(9).min(p.till - 1) };
    let from = day.and_time(NaiveTime::from_hms_opt(h, 0, 0).unwrap_or_default());
    begin("", blank(from, from + Duration::minutes(p.long), false), usual(false));
}

pub fn new() {
    on_day(time::today(), false);
}

pub fn task() {
    leave();
    begin("", Event { uid: event::new_uid(), task: true, ..Default::default() }, usual(true));
}

/// What the line had, with everything about it.
pub fn with(e: Event, cal: i64) {
    leave();
    begin("", e, cal);
}

pub fn open(key: &str) {
    if is(key) && room::m().get_panel() == "edit" {
        return;
    }
    let Some(f) = room::found(key) else { return };
    if f.cal.fixed {
        return toast::bad(&format!("{} can only be read.", f.cal.name));
    }
    leave();
    let mut e = f.event();
    if e.rule.is_none() {
        // a day that's different still belongs to its series
        e.rule = f.item.main().and_then(|m| m.rule.clone());
    }
    begin(key, e, f.cal.id);
}

/// Opens it with a change in it that isn't saved yet.
pub fn changed(key: &str, new: Event, cal: i64) {
    let Some(f) = room::found(key) else { return };
    leave();
    let old = f.event();
    begin(key, new, cal);
    with_ed(|x| (x.was, x.was_cal) = (old, f.cal.id));
    shown();
}

/// The same once more, as something new.
pub fn again(key: &str) {
    let Some(f) = room::found(key) else { return };
    leave();
    let mut e = f.event();
    (e.uid, e.rid, e.rule, e.done) = (event::new_uid(), None, None, 0);
    (e.more, e.except) = (vec![], vec![]);
    let task = e.task;
    begin("", e, if f.cal.takes(task) { f.cal.id } else { usual(task) });
}

/// Closes what's open; with changes in it, they can be had back.
fn leave() {
    let Some(x) = current() else { return };
    ED.with(|e| *e.borrow_mut() = None);
    let new = x.key.is_empty();
    let changed = if new { !x.e.title.trim().is_empty() || !x.e.notes.trim().is_empty() || x.e.guests.len() > x.was.guests.len() } else { build(&x) != x.was || x.cal != x.was_cal };
    if changed {
        let name = if x.e.title.trim().is_empty() { "It".to_string() } else { short(&x.e.title) };
        toast::offer(&format!("{name} wasn't saved"), "Go on with it", move || put(x));
    }
}

pub fn close() {
    leave();
    let g = room::m();
    g.set_panel("".into());
    g.set_chosen("".into());
    room::ghosts();
    crate::take_keys();
}

/// What it's holding, with what's in the fields.
fn current() -> Option<Ed> {
    let g = d();
    with_ed(|x| {
        x.e.title = g.get_title().trim().to_string();
        x.e.place = g.get_place().trim().to_string();
        let notes = g.get_notes().to_string();
        // notes that came with markup of their own stay as they are until they're changed
        if notes != event::plain(&x.e.notes) {
            x.e.notes = notes;
        }
        x.e.link = g.get_link().trim().to_string();
        x.clone()
    })
}

/// The event as it would be saved.
fn build(x: &Ed) -> Event {
    let mut e = x.e.clone();
    e.rule = x.rule.clone();
    if !x.dated {
        (e.start, e.end, e.rule) = (None, None, None);
        e.alarms.clear();
        return e;
    }
    let same = x.was.start.is_some_and(|s| {
        let at = |t: NaiveDateTime| if x.whole { When::Day(t.date()) } else { When::At(t, x.zone) };
        s.is_day() == x.whole && s.at() == at(x.from).at() && (x.e.task || x.was.end.is_some_and(|n| n.at() == at(x.to).at()))
    }) && zone_same(x);
    if same {
        (e.start, e.end) = (x.was.start, x.was.end);
    } else if x.whole {
        e.start = Some(When::Day(x.from.date()));
        e.end = Some(When::Day(x.to.date().max(x.from.date() + Duration::days(1))));
    } else {
        e.start = Some(When::At(x.from, x.zone));
        e.end = Some(When::At(x.to, x.zone));
    }
    if e.task {
        e.end = None;
    }
    e
}

/// Whether the clock it goes by is still the one it had.
fn zone_same(x: &Ed) -> bool {
    match x.was.start.map(|s| s.zone()) {
        Some(Zone::Utc) => x.zone == Zone::Named(time::here()),
        Some(z) => x.whole || z == x.zone,
        None => false,
    }
}

// ── showing it ──────────────────────────────────────────────────────────────

fn cal_of(id: i64) -> Cal {
    room::cals().into_iter().find(|k| k.id == id).or_else(|| store::with(|c| store::calendar(c, id)).flatten()).unwrap_or_default()
}

/// Another place's clock, that shows another hour then. (Two places can have the same.)
fn elsewhere(z: chrono_tz::Tz, t: NaiveDateTime) -> bool {
    let at = time::moment(t, z);
    z != time::here() && time::offset(z, at) != time::offset(time::here(), at)
}

/// The page's own clock: where it is and when, for one written by another place's.
fn here_times(x: &Ed) -> (NaiveDateTime, NaiveDateTime) {
    match x.zone {
        Zone::Named(z) if !x.whole && elsewhere(z, x.from) => (time::local(time::moment(x.from, z)), time::local(time::moment(x.to, z))),
        _ => (x.from, x.to),
    }
}

/// Everything but the fields that are written in.
fn shown() {
    let Some(x) = now() else { return };
    let g = d();
    let p = prefs::get();
    let e = &x.e;
    let new = x.key.is_empty();
    let cal = cal_of(x.cal);
    let task = e.task;
    g.set_fresh(new);
    g.set_task(task);
    g.set_can_switch(new);
    g.set_whole(x.whole);
    g.set_dated(x.dated);
    let key = |d: NaiveDate| ss(d.format("%Y-%m-%d").to_string());
    let last = if x.whole { event::last_day(x.from, x.to).max(x.from.date()) } else { x.to.date() };
    g.set_day(key(x.from.date()));
    g.set_day_words(ss(views::short_day(x.from.date())));
    g.set_hour(ss(time::hour_words(x.from.time(), p.twelve)));
    g.set_end_day(key(last));
    g.set_end_day_words(ss(views::short_day(last)));
    g.set_end_hour(ss(time::hour_words(x.to.time(), p.twelve)));
    let mins = (x.to - x.from).num_minutes();
    g.set_long(ss(mins.to_string()));
    let (zone, note) = match x.zone {
        Zone::Named(z) if elsewhere(z, x.from) => {
            let (a, b) = here_times(&x);
            let day = if a.date() != x.from.date() { format!("{}, ", views::short_day(a.date())) } else { String::new() };
            (time::town(z), format!("{day}{} here", views::hours_words(a.time(), b.time(), p.twelve)))
        }
        _ => (time::town(time::here()), String::new()),
    };
    g.set_zone(ss(zone));
    g.set_zone_note(ss(note));
    if !x.zones {
        g.set_zone_found(vm(vec![]));
    }

    // how it comes back
    let start = x.from;
    let k = x.rule.as_ref().map_or("no".to_string(), |r| if x.own { "own".into() } else { repeat_key(r, start) });
    g.set_repeat(ss(&k));
    g.set_repeat_words(ss(x.rule.as_ref().map_or("Doesn't repeat".to_string(), |r| r.words(start))));
    g.set_repeats(vm(repeats(start)));
    g.set_own_rule(x.own && x.rule.is_some());
    if let Some(r) = &x.rule {
        g.set_every(ss(r.every.to_string()));
        g.set_unit(ss(match r.freq {
            Freq::Weekly => "weeks",
            Freq::Monthly => "months",
            Freq::Yearly => "years",
            _ => "days",
        }));
        let order: Vec<Weekday> = (0..7).map(|i| week_day(p.week, i)).collect();
        let on = |w: Weekday| if r.days.is_empty() { w == start.weekday() } else { r.days.iter().any(|n| n.day == w) };
        g.set_week_names(vm(order.iter().map(|w| ss(&rule::day_name(*w)[..2])).collect()));
        g.set_week_on(vm(order.iter().map(|w| on(*w)).collect()));
        g.set_ends(ss(if r.count.is_some() { "after" } else if r.until.is_some() { "on" } else { "never" }));
        g.set_count(ss(r.count.unwrap_or(10).to_string()));
        let until = r.until.map_or_else(|| time::add_months(start.date(), 3), |u| u.date());
        g.set_until(key(until));
        g.set_until_words(ss(views::short_day(until)));
    }

    g.set_calendar(x.cal as i32);
    g.set_calendar_words(ss(&cal.name));
    g.set_calendar_tint(i32::from(cal.tint));
    let accounts = room::accounts();
    let note = |k: &Cal| accounts.iter().find(|a| a.id == k.account).map(|a| a.name.clone()).unwrap_or_default();
    // one with guests stays where it is: another calendar would invite them all again
    let stays = !new && !x.was.guests.is_empty();
    g.set_calendars(vm(room::cals().iter().filter(|k| k.id == x.cal || !stays && k.takes(task)).map(|k| choice(&k.id.to_string(), &k.name, &note(k))).collect()));

    let day_bells = x.whole;
    g.set_bells(vm(if x.dated { e.alarms.iter().map(|m| choice(&m.to_string(), &remind::before(*m, day_bells), "")).collect() } else { vec![] }));
    g.set_bell_choices(vm(room::bell_choices(day_bells, false).into_iter().filter(|c| !e.alarms.iter().any(|m| c.key == m.to_string().as_str())).collect()));
    g.set_free(e.free);
    g.set_private(e.private);
    g.set_high((1..=4).contains(&e.weight));
    g.set_tint(i32::from(e.tint));
    let account = accounts.iter().find(|a| a.id == cal.account);
    g.set_can_meet(new && !task && account.is_some_and(|a| a.kind != Kind::Caldav));
    g.set_meet(x.meet);
    g.set_all(x.all);
    guests_shown(&x, &cal);
    let clash = if task || x.whole || e.free || !x.dated {
        String::new()
    } else {
        let (a, b) = here_times(&x);
        room::clash_words(if new { "0|" } else { &x.key }, a, b)
    };
    g.set_clash(ss(clash));
}

fn guests_shown(x: &Ed, cal: &Cal) {
    let g = d();
    let accounts = room::accounts();
    let mine = room::me(&accounts, cal);
    let num = |a: event::Answer| match a {
        event::Answer::Waiting => 0,
        event::Answer::Yes => 1,
        event::Answer::Maybe => 2,
        event::Answer::No => 3,
    };
    let host = x.e.host.as_ref();
    let v: Vec<GuestLine> = x
        .e
        .guests
        .iter()
        .map(|q| GuestLine { name: ss(q.shown()), email: ss(&q.email), answer: num(q.answer), host: host.is_some_and(|h| h.is(&q.email)), me: mine.iter().any(|m| q.is(m)) })
        .collect();
    let any = !v.is_empty();
    let copy = any && room::found(&x.key).is_some_and(|f| f.item.copied().is_some());
    g.set_guests(vm(v));
    g.set_guest_note(ss(if any && (x.key.is_empty() || x.e.guests != x.was.guests) { post::how(cal, &accounts, copy) } else { String::new() }));
}

// ── repeating ───────────────────────────────────────────────────────────────

fn week_day(first: u32, i: u32) -> Weekday {
    Weekday::try_from(((first + i) % 7) as u8).unwrap_or(Weekday::Mon)
}

/// The rule a choice stands for, on the day it begins.
fn rule_of(k: &str, start: NaiveDateTime) -> Option<Rule> {
    let mut r = match k {
        "daily" => Rule::new(Freq::Daily),
        "weekdays" => {
            let mut r = Rule::new(Freq::Weekly);
            r.days = (0..5).map(|i| Nth { n: 0, day: week_day(0, i) }).collect();
            r
        }
        "weekly" | "two-weeks" => Rule::new(Freq::Weekly),
        "monthly" => Rule::new(Freq::Monthly),
        "month-nth" | "month-last" => {
            let mut r = Rule::new(Freq::Monthly);
            r.days = vec![Nth { n: if k == "month-last" { -1 } else { (start.day() as i32 - 1) / 7 + 1 }, day: start.weekday() }];
            r
        }
        "month-end" => {
            let mut r = Rule::new(Freq::Monthly);
            r.month_days = vec![-1];
            r
        }
        "yearly" => Rule::new(Freq::Yearly),
        _ => return None,
    };
    if k == "two-weeks" {
        r.every = 2;
    }
    Some(r)
}

/// Which of the choices a rule is, or nothing.
fn repeat_key(r: &Rule, start: NaiveDateTime) -> String {
    let same = |k: &&&str| {
        rule_of(k, start).is_some_and(|q| {
            // "every week" with its own day written out is still every week
            let mut a = r.clone();
            if a.freq == Freq::Weekly && a.days == [Nth { n: 0, day: start.weekday() }] {
                a.days.clear();
            }
            if a.freq == Freq::Monthly && a.month_days == [start.day() as i32] {
                a.month_days.clear();
            }
            if a.freq == Freq::Yearly && a.months == [start.month()] && (a.month_days.is_empty() || a.month_days == [start.day() as i32]) {
                (a.months, a.month_days) = (vec![], vec![]);
            }
            a.week_from = q.week_from;
            a.days.sort_by_key(|d| d.day.num_days_from_monday());
            a == q
        })
    };
    ["daily", "weekdays", "weekly", "two-weeks", "monthly", "month-nth", "month-last", "month-end", "yearly"].iter().find(same).map(|k| k.to_string()).unwrap_or_default()
}

fn repeats(start: NaiveDateTime) -> Vec<crate::Choice> {
    let mut keys = vec!["daily", "weekdays", "weekly", "two-weeks", "monthly", "month-nth"];
    let last = time::month_end(start.date()).day();
    if start.day() + 7 > last {
        keys.push("month-last");
    }
    if start.day() == last {
        keys.push("month-end");
    }
    keys.push("yearly");
    let mut v = vec![choice("no", "Doesn't repeat", "")];
    v.extend(keys.into_iter().filter_map(|k| rule_of(k, start).map(|r| choice(k, &r.words(start), ""))));
    v.push(choice("own", "Something else…", ""));
    v
}

/// A change of the rule's own fields.
fn rule_field(k: &str, v: &str) {
    let first = prefs::get().week;
    with_ed(|x| {
        let start = x.from;
        let r = x.rule.get_or_insert_with(|| Rule::new(Freq::Weekly));
        match k {
            "every" => r.every = v.trim().parse().unwrap_or(1u32).clamp(1, 999),
            "unit" => {
                let (every, count, until) = (r.every, r.count, r.until);
                *r = Rule::new(match v {
                    "weeks" => Freq::Weekly,
                    "months" => Freq::Monthly,
                    "years" => Freq::Yearly,
                    _ => Freq::Daily,
                });
                (r.every, r.count, r.until) = (every, count, until);
                (r.until_day, r.until_utc) = (true, false);
            }
            "week-day" => {
                let w = week_day(first, v.parse().unwrap_or(0));
                if r.days.is_empty() {
                    r.days = vec![Nth { n: 0, day: start.weekday() }];
                }
                if r.days.iter().any(|d| d.day == w) {
                    // one has to stay
                    if r.days.len() > 1 {
                        r.days.retain(|d| d.day != w);
                    }
                } else {
                    r.days.push(Nth { n: 0, day: w });
                }
                r.days.sort_by_key(|d| d.day.num_days_from_monday());
            }
            "ends" => {
                (r.count, r.until) = (None, None);
                match v {
                    "after" => r.count = Some(10),
                    "on" => set_until(r, time::add_months(start.date(), 3)),
                    _ => {}
                }
            }
            "count" => r.count = Some(v.trim().parse().unwrap_or(1u32).clamp(1, 9999)),
            _ => {
                if let Some(d) = day_in(v) {
                    set_until(r, d.max(start.date()));
                }
            }
        }
        x.own = true;
    });
}

/// The last day it's on: the whole of it.
fn set_until(r: &mut Rule, d: NaiveDate) {
    r.until = d.and_hms_opt(23, 59, 59);
    (r.until_day, r.until_utc, r.count) = (false, false, None);
}

// ── the fields ──────────────────────────────────────────────────────────────

/// The reminders follow the calendar and the kind of day until they're chosen.
fn usual_bells(x: &mut Ed) {
    if !x.bells {
        x.e.alarms = if x.dated { deeds::usual_bells(&cal_of(x.cal), x.whole) } else { vec![] };
    }
}

/// Drawn or dragged on the page: on the clock here.
pub fn times(from: NaiveDateTime, to: NaiveDateTime, whole: bool) {
    with_ed(|x| {
        let there = |t: NaiveDateTime| match x.zone {
            Zone::Named(z) if !whole && z != time::here() => time::clock(time::moment(t, time::here()), z),
            _ => t,
        };
        let turned = whole != x.whole;
        (x.from, x.to, x.whole, x.dated) = (there(from), if x.e.task && !whole { there(from) } else { there(to) }, whole, true);
        if turned && x.bells {
            x.bells = false;
        }
        usual_bells(x);
    });
    after();
}

fn after() {
    shown();
    room::ghosts();
}

fn typed(k: &str, v: &str) {
    match k {
        "title" => {
            d().set_wrong("".into());
            return room::ghosts();
        }
        "guest" => return people(v),
        "zone" => {
            let v = settings::zones_like(v);
            return d().set_zone_found(vm(v));
        }
        "every" | "count" => {
            if v.trim().parse::<u32>().is_ok() {
                rule_field(k, v);
                // the field itself is left alone while it's written in
                let words = now().and_then(|x| x.rule.as_ref().map(|r| r.words(x.from))).unwrap_or_default();
                d().set_repeat_words(ss(words));
            }
            return;
        }
        "until" => rule_field(k, v),
        "day" | "end-day" => match day_in(v) {
            Some(day) => return set(k, &day.format("%Y-%m-%d").to_string()),
            None => d().set_wrong(ss(format!("\u{201c}{}\u{201d} isn't a day I know.", short(v)))),
        },
        "hour" | "end-hour" => match hour_in(v) {
            Some(t) => {
                d().set_wrong("".into());
                with_ed(|x| {
                    let long = x.to - x.from;
                    if k == "hour" {
                        x.from = x.from.date().and_time(t);
                        x.to = x.from + long;
                    } else {
                        x.to = x.to.date().and_time(t);
                        // "22:00 to 1:00" ends the next day
                        if x.to <= x.from {
                            x.to = x.from.date().and_time(t);
                        }
                        if x.to <= x.from {
                            x.to += Duration::days(1);
                        }
                    }
                });
            }
            None => d().set_wrong(ss(format!("\u{201c}{}\u{201d} isn't an hour.", short(v)))),
        },
        _ => {}
    }
    after();
}

fn nudge(k: &str, n: i32) {
    let by = Duration::minutes(15 * i64::from(n));
    with_ed(|x| {
        // on the quarter first
        let even = |t: NaiveDateTime| {
            let off = i64::from(t.minute() % 15);
            if off == 0 { t + by } else if n > 0 { t + Duration::minutes(15 - off) } else { t - Duration::minutes(off) }
        };
        if k == "hour" {
            let long = x.to - x.from;
            x.from = even(x.from);
            x.to = x.from + long;
        } else {
            x.to = even(x.to).max(x.from + Duration::minutes(15));
        }
    });
    after();
}

fn set(k: &str, v: &str) {
    let yes = v == "yes";
    match k {
        "unit" | "week-day" | "ends" | "until" => rule_field(k, v),
        "repeat" => {
            with_ed(|x| {
                if v == "own" {
                    x.rule.get_or_insert_with(|| Rule::new(Freq::Weekly));
                    x.own = true;
                } else {
                    (x.rule, x.own) = (rule_of(v, x.from), false);
                }
            });
        }
        "zone-open" => {
            let open = with_ed(|x| {
                x.zones = !x.zones;
                x.zones
            });
            if open == Some(true) {
                // this place first, then those of the settings
                let mut list = settings::zones_like(time::here().name());
                list.truncate(1);
                for z in prefs::get().zones {
                    list.extend(settings::zones_like(&z).into_iter().take(1));
                }
                d().set_zone_found(vm(list));
                return;
            }
        }
        "zone" => {
            if let Ok(z) = v.parse() {
                with_ed(|x| (x.zone, x.zones) = (Zone::Named(z), false));
            }
        }
        _ => {
            with_ed(|x| field(x, k, v, yes));
        }
    }
    after();
}

fn field(x: &mut Ed, k: &str, v: &str, yes: bool) {
    let p = prefs::get();
    let day = || NaiveDate::parse_from_str(v, "%Y-%m-%d").ok();
    match k {
        "day" => {
            let Some(d) = day() else { return };
            let by = d - x.from.date();
            // a rule of the day it was on goes with it
            let k = x.rule.as_ref().filter(|_| !x.own).map(|r| repeat_key(r, x.from)).unwrap_or_default();
            (x.from, x.to) = (x.from + by, x.to + by);
            if let Some(mut r) = rule_of(&k, x.from) {
                if let Some(old) = &x.rule {
                    (r.count, r.until, r.until_day, r.until_utc) = (old.count, old.until, old.until_day, old.until_utc);
                }
                x.rule = Some(r);
            }
        }
        "end-day" => {
            let Some(d) = day() else { return };
            let d = d.max(x.from.date());
            x.to = if x.whole { (d + Duration::days(1)).and_time(NaiveTime::MIN) } else { d.and_time(x.to.time()) };
            if x.to <= x.from {
                x.to = x.from + Duration::minutes(p.long);
            }
        }
        "long" => x.to = x.from + Duration::minutes(v.parse().unwrap_or(p.long)),
        "whole" => {
            if yes {
                x.hours = Some((x.from.time(), (x.to - x.from).num_minutes()));
                let last = event::last_day(x.from, x.to).max(x.from.date());
                x.from = x.from.date().and_time(NaiveTime::MIN);
                x.to = (last + Duration::days(1)).and_time(NaiveTime::MIN);
            } else {
                let now = time::local(time::now());
                let next = if x.from.date() == now.date() { (now.hour() + 1).clamp(p.begin, 23) } else { p.begin.max(9).min(p.till - 1) };
                let (t, long) = x.hours.unwrap_or((NaiveTime::from_hms_opt(next, 0, 0).unwrap_or_default(), p.long));
                x.from = x.from.date().and_time(t);
                x.to = if x.e.task { x.from } else { x.from + Duration::minutes(long) };
            }
            x.whole = yes;
            // reminders before an hour mean nothing on a whole day
            x.bells = false;
            usual_bells(x);
        }
        "dated" => {
            x.dated = yes;
            if yes {
                (x.whole, x.from) = (true, time::today().and_time(NaiveTime::MIN));
                x.to = x.from + Duration::days(1);
            }
            usual_bells(x);
        }
        "kind" => {
            x.e.task = v == "task";
            if x.e.task && !x.whole {
                x.to = x.from;
            }
            if !x.e.task {
                x.dated = true;
                if !x.whole && x.to <= x.from {
                    x.to = x.from + Duration::minutes(p.long);
                }
            }
            if !cal_of(x.cal).takes(x.e.task) {
                x.cal = usual(x.e.task);
            }
            usual_bells(x);
        }
        "calendar" => {
            x.cal = v.parse().unwrap_or(x.cal);
            usual_bells(x);
        }
        "bell" => {
            if let Ok(m) = v.parse() {
                x.e.alarms.push(m);
                x.e.alarms.sort_unstable();
                x.e.alarms.dedup();
                x.bells = true;
            }
        }
        "drop-bell" => {
            x.e.alarms.retain(|m| m.to_string() != v);
            x.bells = true;
        }
        "free" => x.e.free = yes,
        "private" => x.e.private = yes,
        "high" => x.e.weight = if yes { 1 } else { 0 },
        "tint" => x.e.tint = v.parse().unwrap_or(0),
        "meet" => x.meet = yes,
        "all" => x.all = yes,
        _ => {}
    }
}

// ── guests ──────────────────────────────────────────────────────────────────

fn people(t: &str) {
    let v = if t.trim().len() < 2 { vec![] } else { store::with(|c| store::people(c, t.trim(), 4)).unwrap_or_default() };
    let have: Vec<String> = now().map(|x| x.e.guests.iter().map(|g| g.email.to_lowercase()).collect()).unwrap_or_default();
    d().set_people(vm(v
        .into_iter()
        .filter(|(_, mail)| !have.contains(&mail.to_lowercase()))
        .map(|(name, mail)| if name.is_empty() { choice(&mail, &mail, "") } else { choice(&format!("{name} <{mail}>"), &name, &mail) })
        .collect()));
}

/// "Anna <anna@example.org>", or an address on its own.
pub fn guest_in(t: &str) -> Option<Guest> {
    let t = t.trim().trim_end_matches([',', ';']);
    let (name, mail) = match t.rsplit_once('<') {
        Some((n, m)) => (n.trim().trim_matches('"').to_string(), m.trim_end_matches('>').trim()),
        None => (String::new(), t),
    };
    let ok = mail.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.')) && !mail.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ',' | ';' | ':' | '"'));
    ok.then(|| Guest { name, email: mail.to_string(), ..Default::default() })
}

fn add_guest(t: &str) {
    let g = d();
    if t.trim().is_empty() {
        return;
    }
    let mut new: Vec<Guest> = t.split([',', ';']).filter_map(guest_in).collect();
    if new.is_empty() {
        // the first that was offered
        match store::with(|c| store::people(c, t.trim(), 1)).unwrap_or_default().pop() {
            Some((name, email)) => new.push(Guest { name, email, ..Default::default() }),
            None => return g.set_wrong(ss(format!("\u{201c}{}\u{201d} isn't an address, and nobody you've met with is called that.", short(t)))),
        }
    }
    with_ed(|x| {
        for n in new {
            if !x.e.guests.iter().any(|q| q.is(&n.email)) {
                x.e.guests.push(n);
            }
        }
    });
    g.set_guest("".into());
    g.set_people(vm(vec![]));
    g.set_wrong("".into());
    after();
}

// ── saving ──────────────────────────────────────────────────────────────────

fn save() {
    // a guest that's written and not yet added
    let g = d();
    let left = g.get_guest().to_string();
    if guest_in(&left).is_some() {
        add_guest(&left);
    }
    let Some(x) = current() else { return };
    let mut e = build(&x);
    if e.title.is_empty() && e.task {
        return g.set_wrong("Say what it is first.".into());
    }
    let k = cal_of(x.cal);
    if !k.takes(e.task) {
        return g.set_wrong(ss(format!("{} doesn't take {}.", k.name, if e.task { "tasks" } else { "events" })));
    }
    let accounts = room::accounts();
    if e.guests != x.was.guests || x.key.is_empty() {
        post::host(&mut e, &k, &accounts);
    }
    let p = prefs::get();
    let (from, to, whole) = room::times_of(&e);
    let when = if e.start.is_some() { views::when_words(from, to, whole, p.twelve, true) } else { "no day".into() };
    let words = format!("{}: {when}", short(&e.title));
    if x.key.is_empty() {
        let mut it = Item::make(&e);
        if x.meet {
            it.comp_mut(0).set(Prop::new("X-TUBCAL-MEET", "1"));
        }
        let Some(done) = store::with(|c| deeds::put(c, x.cal, &it)) else { return };
        ED.with(|q| *q.borrow_mut() = None);
        post::changed(&done);
        room::close_panel();
        room::did(&words, done.undo);
        room::ghosts();
        return crate::take_keys();
    }
    if e == x.was && x.cal == x.was_cal {
        ED.with(|q| *q.borrow_mut() = None);
        return back_to(&x.key);
    }
    let Some(f) = room::found(&x.key) else {
        return g.set_wrong("It's gone from the calendar meanwhile. Copy what you need.".into());
    };
    // the day that was opened; a new rule is never for one day alone
    let only_all = e.rule != x.was.rule;
    let to = (x.cal != x.was_cal).then_some(x.cal);
    let key = x.key.clone();
    let title = format!("Change \u{201c}{}\u{201d}?", short(&x.was.title));
    room::which(
        &f,
        &title,
        false,
        only_all,
        move |reach| {
            let mut e = e;
            if reach == Reach::This {
                e.rule = None;
            }
            let Some(done) = room::rewrite(&key, &e, reach, to) else { return toast::bad("Couldn't change it.") };
            ED.with(|q| *q.borrow_mut() = None);
            post::changed(&done);
            back_to(&done.key);
            room::did(&words, done.undo);
        },
        || {},
    );
}

/// The page of what was changed.
fn back_to(key: &str) {
    room::panel_is("");
    room::open(key);
    room::ghosts();
    crate::take_keys();
}

/// What's being written, on the page.
pub fn ghost() -> Option<(NaiveDateTime, NaiveDateTime, bool, String, u8, bool)> {
    if room::m().get_panel() != "edit" {
        return None;
    }
    let x = now().filter(|x| x.dated)?;
    let (from, to) = here_times(&x);
    if !x.key.is_empty() && build(&x).start == x.was.start && build(&x).end == x.was.end {
        return None;
    }
    let title = d().get_title().trim().to_string();
    let title = if title.is_empty() { if x.e.task { "New task" } else { "New event" }.into() } else { title };
    let tint = if x.e.tint > 0 { x.e.tint } else { cal_of(x.cal).tint };
    Some((from, if x.e.task { from + if x.whole { Duration::days(1) } else { Duration::zero() } } else { to }, x.whole, title, tint, x.e.task))
}

pub fn key(text: &str, ctrl: bool) -> Option<bool> {
    use slint::platform::Key;
    use tubcal_core::keys::is;
    if !room::m().get_ask().is_empty() {
        return None;
    }
    if is(text, Key::Escape) {
        close();
        return Some(true);
    }
    if ctrl && (is(text, Key::Return) || text == "s") {
        save();
        return Some(true);
    }
    None
}

pub fn wire() {
    let g = d();
    g.on_set(|k, v| set(&k, &v));
    g.on_typed(|k, v| typed(&k, &v));
    g.on_nudge(|k, n| nudge(&k, n));
    g.on_save(save);
    g.on_cancel(close);
    g.on_add_guest(|t| add_guest(&t));
    g.on_drop_guest(|m| {
        with_ed(|x| x.e.guests.retain(|q| !q.is(&m)));
        after();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn hours_as_theyre_written() {
        for (s, want) in [("9", "09:00"), ("9:30", "09:30"), ("0930", "09:30"), ("930", "09:30"), ("9.30", "09:30"), ("3pm", "15:00"), ("3:15 PM", "15:15"), ("12am", "00:00"), ("12 pm", "12:00"), ("15h", "15:00"), ("15h30", "15:30"), ("noon", "12:00"), ("24:00", "00:00"), ("3 p.m.", "15:00")] {
            assert_eq!(hour_in(s).map(|h| h.format("%H:%M").to_string()).as_deref(), Some(want), "{s}");
        }
        for s in ["", "25", "9:75", "13pm", "soon", "é9"] {
            assert_eq!(hour_in(s), None, "{s}");
        }
    }

    #[test]
    fn a_rule_is_known_by_its_choice() {
        let on = t("2026-12-31 16:00");
        for k in ["daily", "weekdays", "weekly", "two-weeks", "monthly", "month-nth", "month-last", "month-end", "yearly"] {
            assert_eq!(repeat_key(&rule_of(k, on).unwrap(), on), k);
        }
        assert_eq!(repeat_key(&Rule::parse("FREQ=WEEKLY;BYDAY=TH").unwrap(), on), "weekly");
        assert_eq!(repeat_key(&Rule::parse("FREQ=WEEKLY;BYDAY=TH;COUNT=4").unwrap(), on), "");
        assert_eq!(repeat_key(&Rule::parse("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=31").unwrap(), on), "yearly");
        // the last Thursday and the last day are only offered where they are
        let keys = |s: &str| repeats(t(s)).iter().map(|c| c.key.to_string()).collect::<Vec<_>>();
        assert!(keys("2026-12-31 16:00").contains(&"month-end".into()));
        assert!(!keys("2026-12-10 16:00").iter().any(|k| k == "month-last" || k == "month-end"));
    }

    #[test]
    fn guests_as_theyre_written() {
        let g = guest_in("Anna Berg <anna@example.org>").unwrap();
        assert_eq!((g.name.as_str(), g.email.as_str()), ("Anna Berg", "anna@example.org"));
        assert_eq!(guest_in("anna@example.org,").unwrap().email, "anna@example.org");
        for s in ["anna", "@example.org", "a@b", "a b@example.org", "a@example.org\r\nATTENDEE:x"] {
            assert!(guest_in(s).is_none(), "{s}");
        }
    }
}

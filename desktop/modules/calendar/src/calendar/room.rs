//! The room: which days are on the page, what's under the pointer, the column beside
//! it, and what can be taken back. Everything here runs on the interface thread; the
//! servers are `work`'s, and it only says that something changed.

use super::deeds::{self, Done, Found, Undo};
use super::event::{Answer, Event, Reach, State};
use super::prefs::{self, Prefs};
use super::store::{self, Account, Cal, Here};
use super::time::{self, When};
use super::views::{self, Slot};
use super::{bells, edit, files, io, post, quick, remind, rule, settings, work};
use crate::{Calendar, CalLine, Choice, DayTop, GuestLine, ListLine, NextLine, Peek, Slip, SmallDay, SmallMonth, TaskLine, WeekLine, actions, nav, pool, toast, ui};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub fn m() -> Calendar<'static> {
    ui().global::<Calendar>()
}

pub fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

pub fn vm<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(v)))
}

pub fn choice(key: &str, label: &str, note: &str) -> Choice {
    Choice { key: key.into(), label: label.into(), note: note.into(), icon: Default::default() }
}

/// Puts new rows in a list that's there, so that what's under the pointer isn't made
/// again. None when it's done; the list to set otherwise.
pub fn rows_of<T: Clone + PartialEq + 'static>(old: &ModelRc<T>, new: Vec<T>) -> Option<ModelRc<T>> {
    let Some(v) = old.as_any().downcast_ref::<VecModel<T>>() else { return Some(vm(new)) };
    let n = new.len();
    for (i, x) in new.into_iter().enumerate() {
        match v.row_data(i) {
            Some(y) if y == x => {}
            Some(_) => v.set_row_data(i, x),
            None => v.push(x),
        }
    }
    while v.row_count() > n {
        v.remove(v.row_count() - 1);
    }
    None
}

macro_rules! rows {
    ($g:expr, $get:ident, $set:ident, $v:expr) => {
        if let Some(l) = rows_of(&$g.$get(), $v) {
            $g.$set(l);
        }
    };
}

/// What the pointer holds.
struct Hold {
    /// The slip, or none for an empty place.
    slot: Option<Slot>,
    /// "all" moves it, "end" changes how long it is, "new" draws one.
    part: String,
    x: f32,
    y: f32,
    from: NaiveDateTime,
    to: NaiveDateTime,
    whole: bool,
    moved: bool,
}

type Say = Box<dyn FnOnce(&str)>;

struct Room {
    view: String,
    /// The day the page is about.
    on: NaiveDate,
    /// The days that are on it.
    first: NaiveDate,
    days: i64,
    slots: Vec<Slot>,
    cals: Vec<Cal>,
    accounts: Vec<Account>,
    /// How many lines a day of the month has room for.
    lines: usize,
    /// How many days the list has.
    list: i64,
    /// Which day the list beside the page is of.
    day: NaiveDate,
    /// The month in the column, when it isn't the page's.
    small: Option<NaiveDate>,
    hold: Option<Hold>,
    /// Something changed while it was held.
    stale: bool,
    ghost: Option<(NaiveDateTime, NaiveDateTime, bool, String, u8, bool)>,
    busy: HashSet<String>,
    undo: Vec<(String, Undo)>,
    ask: Option<Say>,
    /// Where the menu was asked for: a slip, or a time.
    menu: (String, NaiveDateTime, bool),
    /// Which calendars were shown before "only this one".
    before_only: Option<(i64, Vec<i64>)>,
    about: i64,
    sure: bool,
    found: Vec<io::Found>,
    into: String,
    wheel: (f32, Option<std::time::Instant>),
    turned: i32,
    /// The room is on the screen.
    here: bool,
    /// Days the servers' last word was read for.
    find: String,
}

thread_local! {
    static ROOM: RefCell<Option<Room>> = const { RefCell::new(None) };
    static LATER: slint::Timer = slint::Timer::default();
    static FIND: slint::Timer = slint::Timer::default();
}

fn r<T>(f: impl FnOnce(&mut Room) -> T) -> T {
    ROOM.with(|x| {
        f(x.borrow_mut().get_or_insert_with(|| {
            let p = prefs::get();
            let today = time::today();
            Room {
                view: p.view,
                on: today,
                first: today,
                days: 1,
                slots: vec![],
                cals: vec![],
                accounts: vec![],
                lines: 4,
                list: LIST,
                day: today,
                small: None,
                hold: None,
                stale: false,
                ghost: None,
                busy: HashSet::new(),
                undo: vec![],
                ask: None,
                menu: (String::new(), NaiveDateTime::default(), false),
                before_only: None,
                about: 0,
                sure: false,
                found: vec![],
                into: String::new(),
                wheel: (0.0, None),
                turned: 0,
                here: false,
                find: String::new(),
            }
        }))
    })
}

/// Days the list begins with, and gets more of.
const LIST: i64 = 60;

pub fn busy() -> HashSet<String> {
    r(|x| x.busy.clone())
}

/// The addresses that are you in a calendar.
pub fn me(accounts: &[Account], k: &Cal) -> Vec<String> {
    let mut v: Vec<String> = accounts.iter().find(|a| a.id == k.account).map(|a| a.mine.clone()).unwrap_or_default();
    if !k.whose.is_empty() {
        v.push(k.whose.clone());
    }
    if k.own() || v.is_empty() {
        v.extend(post::addresses());
    }
    v
}

pub fn cals() -> Vec<Cal> {
    r(|x| x.cals.clone())
}

pub fn accounts() -> Vec<Account> {
    r(|x| x.accounts.clone())
}

// ── what's on the page ──────────────────────────────────────────────────────

/// The first day a view has, and how many.
pub fn range(view: &str, on: NaiveDate, p: &Prefs, list: i64) -> (NaiveDate, i64) {
    match view {
        "day" => (on, 1),
        "days" => (on, p.days),
        "week" if !p.weekend => (time::week_start(on, 0), 5),
        "week" => (time::week_start(on, p.week), 7),
        "month" => {
            let (a, n) = views::month_weeks(on, p.week);
            (a, n as i64 * 7)
        }
        "year" => {
            let a = NaiveDate::from_ymd_opt(on.year(), 1, 1).unwrap_or(on);
            (a, NaiveDate::from_ymd_opt(on.year() + 1, 1, 1).map_or(365, |b| (b - a).num_days()))
        }
        _ => (on, list),
    }
}

fn hours_shown(view: &str) -> bool {
    matches!(view, "day" | "days" | "week")
}

/// Draws everything again, once, when the hands are free.
pub fn later() {
    LATER.with(|t| t.start(slint::TimerMode::SingleShot, std::time::Duration::ZERO, refresh));
}

/// Something in the calendars is different: the pages, the reminders, the settings.
pub fn changed() {
    later();
    bells::later();
    if crate::section() == "settings" {
        settings::shown();
    }
}

pub fn refresh() {
    let p = prefs::get();
    let (view, on, list, held) = r(|x| (x.view.clone(), x.on, x.list, x.hold.is_some()));
    if held {
        // the slip under the pointer mustn't be made anew
        return r(|x| x.stale = true);
    }
    let (first, days) = range(&view, on, &p, list);
    let got = store::with(|c| {
        let (accounts, cals) = (store::accounts(c), store::calendars(c));
        let shown: Vec<Cal> = cals.iter().filter(|k| k.shown && !k.off).cloned().collect();
        let slots = views::on_days(c, &shown, &|k| me(&accounts, k), first, days);
        let today = time::today();
        let near = views::on_days(c, &shown, &|k| me(&accounts, k), today, 8);
        let tasks = store::tasks(c, &shown.iter().filter(|k| k.tasks).map(|k| k.id).collect::<Vec<_>>());
        (accounts, cals, slots, near, tasks)
    });
    let Some((accounts, cals, slots, near, tasks)) = got else { return };
    settings::in_short(&accounts, &cals);
    r(|x| (x.first, x.days, x.slots, x.cals, x.accounts, x.stale) = (first, days, slots, cals, accounts, false));
    head(&p);
    match view.as_str() {
        // its pages ask for themselves, those beside the one you see too (`page`)
        _ if cfg!(phone) => {
            if m().get_line_mode() == "find" {
                find();
            }
        }
        "month" => month(&p),
        "year" => year(&p),
        v if hours_shown(v) => hours(&p),
        _ => agenda(&p),
    }
    column(&p, &near, &tasks);
    let left = near.iter().filter(|s| s.from.date() == time::today() && !s.whole && !s.task && !s.off() && s.to > time::local(time::now())).count();
    ui().set_left(left as i32);
    panel();
    ghosts();
    clock();
    m().set_ready(true);
    #[cfg(phone)]
    crate::drawn(&view, on);
}

/// What the page is called: "March", and "2026" beside it.
pub fn title_words(view: &str, on: NaiveDate, first: NaiveDate, days: i64) -> (String, String) {
    let last = first + Duration::days(days - 1);
    let (mut title, mut year) = (on.format("%B").to_string(), on.year().to_string());
    match view {
        "day" => title = on.format("%-d %B").to_string(),
        "year" => (title, year) = (on.year().to_string(), String::new()),
        "agenda" if on == time::today() => (title, year) = ("From today".into(), String::new()),
        "agenda" => title = format!("From {}", on.format("%-d %B")),
        "week" | "days" if (first.month(), first.year()) != (last.month(), last.year()) => {
            title = format!("{} – {}", first.format("%b"), last.format("%b"));
            if first.year() != last.year() {
                year = format!("{} – {}", first.year(), last.format("%y"));
            } else {
                year = last.year().to_string();
            }
        }
        "week" | "days" => (title, year) = (first.format("%B").to_string(), first.year().to_string()),
        _ => {}
    }
    (title, year)
}

/// The day whose season the page has: today, when that's on it.
pub fn season_day(view: &str, on: NaiveDate, first: NaiveDate, days: i64) -> NaiveDate {
    let today = time::today();
    if (first..first + Duration::days(days)).contains(&today) {
        today
    } else if view == "month" {
        on.with_day(15).unwrap_or(on)
    } else {
        first.max(on)
    }
}

fn head(p: &Prefs) {
    let g = m();
    let (view, on, first, days) = r(|x| (x.view.clone(), x.on, x.first, x.days));
    let (title, year) = title_words(&view, on, first, days);
    let of = season_day(&view, on, first, days);
    g.set_view(ss(&view));
    g.set_title(ss(title));
    g.set_year(ss(year));
    let (s, h) = tubcal_core::season::of(of.month(), of.day());
    g.set_season(ss(s));
    g.set_happening(ss(h));
    g.set_art(of.month() as i32);
    g.set_numbers(p.numbers);
    g.set_begin(p.begin as i32);
    g.set_till(p.till as i32);
    g.set_zoom(p.zoom);
    g.set_aside(p.aside);
    state();
}

/// The line under the title: what the servers are up to.
fn state() {
    let (busy, accounts) = r(|x| (x.busy.clone(), x.accounts.clone()));
    let bad = accounts.iter().find(|a| a.shut).or_else(|| accounts.iter().find(|a| !a.trouble.is_empty()));
    let words = if !busy.is_empty() {
        "Syncing…".to_string()
    } else if let Some(a) = bad {
        if a.shut { format!("{}: sign in again in Settings", a.name) } else { format!("{}: {}", a.name, a.trouble) }
    } else if accounts.is_empty() && r(|x| x.cals.iter().all(Cal::own)) && store::with(|c| r(|x| x.cals.iter().map(|k| k.id).collect::<Vec<_>>()).iter().all(|k| store::count(c, *k) == 0)).unwrap_or(false) {
        "Connect your calendars in Settings, or just write one here".into()
    } else {
        String::new()
    };
    m().set_busy(ss(words));
}

fn is_rest(d: NaiveDate) -> bool {
    d.weekday().num_days_from_monday() > 4
}

fn day_top(d: NaiveDate, month: Option<NaiveDate>) -> DayTop {
    let today = time::today();
    DayTop {
        key: ss(d.format("%Y-%m-%d").to_string()),
        label: ss(d.format("%a").to_string().to_uppercase()),
        number: ss(d.day().to_string()),
        month: if d.day() == 1 { ss(d.format("%b").to_string()) } else { "".into() },
        today: d == today,
        past: d < today,
        rest: is_rest(d),
        out: month.is_some_and(|m| (m.month(), m.year()) != (d.month(), d.year())),
    }
}

pub fn title_of(s: &Slot) -> &str {
    if s.title.trim().is_empty() { if s.task { "Task" } else { "No title" } } else { &s.title }
}

fn look_of(s: &Slot) -> i32 {
    if s.off() {
        3
    } else if s.open() {
        1
    } else if s.free && !s.task {
        2
    } else {
        0
    }
}

pub fn slip(s: &Slot, p: &Prefs, names: &HashMap<i64, String>) -> Slip {
    let now = time::local(time::now());
    Slip {
        id: ss(s.key()),
        title: ss(title_of(s)),
        hours: ss(if s.whole { String::new() } else { time::hour_words(s.from.time(), p.twelve) }),
        place: ss(&s.place),
        calendar: ss(names.get(&s.cal).map(String::as_str).unwrap_or("")),
        tint: i32::from(s.tint),
        look: look_of(s),
        task: s.task,
        done: s.done,
        past: if s.whole { s.days().1 < now.date() } else { s.to <= now && !s.task },
        repeats: s.repeats,
        call: !s.call.is_empty(),
        trouble: s.trouble,
        ..Default::default()
    }
}

fn names() -> HashMap<i64, String> {
    r(|x| x.cals.iter().map(|k| (k.id, k.name.clone())).collect())
}

/// Some days by the hour: what stands over them, and what lies in them.
pub struct Hours {
    pub days: Vec<DayTop>,
    pub bars: Vec<Slip>,
    pub bar_lines: i32,
    pub slips: Vec<Slip>,
}

/// `least`: the shortest a slip is drawn, in hours, so that it can be read.
pub fn hours_of(slots: &[Slot], first: NaiveDate, days: usize, least: f32, p: &Prefs) -> Hours {
    let names = names();
    let bars = views::bars(slots, first, days, Slot::band);
    Hours {
        days: (0..days as i64).map(|i| day_top(first + Duration::days(i), None)).collect(),
        bar_lines: bars.iter().map(|b| b.line + 1).max().unwrap_or(0) as i32,
        bars: bars
            .iter()
            .map(|b| Slip { x: b.from as f32, w: b.days as f32, y: b.line as f32, h: 1.0, begun: b.begun, goes_on: b.goes_on, bar: true, ..slip(&slots[b.slot], p, &names) })
            .collect(),
        slips: views::hours(slots, first, days, least)
            .iter()
            .map(|q| {
                let s = &slots[q.slot];
                let mut v = slip(s, p, &names);
                if q.long >= 0.7 && !s.task {
                    v.hours = ss(views::hours_words(s.from.time(), s.to.time(), p.twelve));
                }
                Slip { x: q.day as f32 + q.x, w: q.w, clear: q.clear / q.w, y: q.from, h: q.long, begun: q.begun, goes_on: q.goes_on, ..v }
            })
            .collect(),
    }
}

/// The hours down the side: this clock's.
pub fn hour_heads(p: &Prefs) -> Vec<SharedString> {
    (0..24).map(|h| if h == 0 { "".into() } else { ss(time::hour_words(NaiveTime::from_hms_opt(h, 0, 0).unwrap_or_default(), p.twelve)) }).collect()
}

/// The other clocks': each town, and its hours on that day.
pub fn other_clocks(first: NaiveDate, p: &Prefs) -> Vec<(SharedString, Vec<SharedString>)> {
    let at = time::day_start(first);
    p.zones
        .iter()
        .filter_map(|z| z.parse().ok())
        .map(|z| (ss(time::town(z)), (0..24i64).map(|h| if h == 0 { "".into() } else { ss(time::hour_words(time::clock(at + h * 3600, z).time(), p.twelve)) }).collect()))
        .collect()
}

fn hours(p: &Prefs) {
    let g = m();
    let (first, days, slots) = r(|x| (x.first, x.days as usize, x.slots.clone()));
    // a quarter of an hour is the least that can be read
    let h = hours_of(&slots, first, days, (15.0 / p.zoom).max(0.25), p);
    rows!(g, get_days, set_days, h.days);
    g.set_bar_lines(h.bar_lines);
    rows!(g, get_bars, set_bars, h.bars);
    rows!(g, get_slips, set_slips, h.slips);
    rows!(g, get_hours, set_hours, hour_heads(p));
    let (towns, clocks): (Vec<_>, Vec<_>) = other_clocks(first, p).into_iter().unzip();
    rows!(g, get_zones, set_zones, towns);
    g.set_zone_hours(vm(clocks.into_iter().map(vm).collect()));
    g.set_here(ss(time::town(time::here())));
}

/// Where the hour stands, once a minute.
fn clock() {
    let g = m();
    let (view, first, days) = r(|x| (x.view.clone(), x.first, x.days));
    let now = time::local(time::now());
    let day = (now.date() - first).num_days();
    if hours_shown(&view) && (0..days).contains(&day) {
        g.set_now(now.hour() as f32 + now.minute() as f32 / 60.0);
        g.set_now_day(day as i32);
        g.set_now_words(ss(time::hour_words(now.time(), prefs::get().twelve)));
    } else {
        g.set_now(-1.0);
        g.set_now_day(-1);
    }
}

pub fn week_heads(first: NaiveDate) -> Vec<SharedString> {
    (0..7).map(|i| ss((first + Duration::days(i)).format("%a").to_string().to_uppercase())).collect()
}

/// A week of the month: its number, its days, what's on them and how much has no room.
pub type Week = (SharedString, Vec<DayTop>, Vec<Slip>, Vec<i32>);

/// `lines`: how many a day has room for.
pub fn weeks_of(slots: &[Slot], on: NaiveDate, first: NaiveDate, weeks: i64, lines: usize, p: &Prefs) -> Vec<Week> {
    let names = names();
    (0..weeks)
        .map(|w| {
            let a = first + Duration::days(w * 7);
            let (bars, more) = views::week(slots, a, 7, lines);
            let slips = bars
                .iter()
                .map(|b| {
                    let s = &slots[b.slot];
                    Slip { x: b.from as f32, w: b.days as f32, y: b.line as f32, h: 1.0, begun: b.begun, goes_on: b.goes_on, bar: s.band() || b.days > 1 || b.begun || b.goes_on, ..slip(s, p, &names) }
                })
                .collect();
            (ss(views::week_number(a, p.week).to_string()), (0..7).map(|i| day_top(a + Duration::days(i), Some(on))).collect(), slips, more.into_iter().map(|n| n as i32).collect())
        })
        .collect()
}

fn month(p: &Prefs) {
    let g = m();
    let (on, first, days, slots, lines) = r(|x| (x.on, x.first, x.days, x.slots.clone(), x.lines));
    g.set_week_heads(vm(week_heads(first)));
    let old = g.get_weeks();
    let n = days / 7;
    let new = weeks_of(&slots, on, first, n, lines, p)
        .into_iter()
        .enumerate()
        .map(|(w, (number, tops, slips, more))| match old.row_data(w) {
            Some(o) if old.row_count() == n as usize => {
                let (d, s, k) = (rows_of(&o.days, tops), rows_of(&o.slips, slips), rows_of(&o.more, more));
                WeekLine { number, days: d.unwrap_or(o.days), slips: s.unwrap_or(o.slips), more: k.unwrap_or(o.more) }
            }
            _ => WeekLine { number, days: vm(tops), slips: vm(slips), more: vm(more) },
        })
        .collect();
    rows!(g, get_weeks, set_weeks, new);
}

/// A month as a small one: a dot for every other thing on a day, up to four.
pub fn small_month(on: NaiveDate, slots: &[Slot], shown: (NaiveDate, NaiveDate), p: &Prefs) -> SmallMonth {
    let (a, _) = views::month_weeks(on, p.week);
    let today = time::today();
    let mut full: HashMap<NaiveDate, i32> = HashMap::new();
    for s in slots.iter().filter(|s| !s.off() && !s.done) {
        let (mut d, last) = s.days();
        while d <= last {
            *full.entry(d).or_default() += 1;
            d += Duration::days(1);
        }
    }
    SmallMonth {
        key: ss(time::month_start(on).format("%Y-%m-%d").to_string()),
        name: ss(on.format("%B").to_string()),
        year: ss(on.year().to_string()),
        heads: vm((0..7).map(|i| ss(&(a + Duration::days(i)).format("%a").to_string()[..1])).collect()),
        days: vm((0..42)
            .map(|i| {
                let d = a + Duration::days(i);
                SmallDay {
                    key: ss(d.format("%Y-%m-%d").to_string()),
                    number: ss(d.day().to_string()),
                    today: d == today,
                    out: (d.month(), d.year()) != (on.month(), on.year()),
                    on: d >= shown.0 && d <= shown.1,
                    full: full.get(&d).copied().unwrap_or(0).min(4),
                }
            })
            .collect()),
        now: (today.month(), today.year()) == (on.month(), on.year()),
    }
}

fn year(p: &Prefs) {
    let (on, slots) = r(|x| (x.on, x.slots.clone()));
    let far = NaiveDate::MIN;
    let v: Vec<_> = (1..=12).filter_map(|k| NaiveDate::from_ymd_opt(on.year(), k, 1)).map(|d| small_month(d, &slots, (far, far), p)).collect();
    m().set_month_now(v.iter().position(|x| x.now).map_or(-1, |i| i as i32));
    m().set_months(vm(v));
}

/// The lines of a run of days.
pub fn day_lines(slots: &[Slot], first: NaiveDate, days: i64, p: &Prefs) -> Vec<ListLine> {
    let names = names();
    let today = time::today();
    let now = time::local(time::now());
    let mut out = Vec::new();
    for i in 0..days {
        let d = first + Duration::days(i);
        let mut on: Vec<&Slot> = slots.iter().filter(|s| s.days().0 <= d && s.days().1 >= d).collect();
        on.sort_by_key(|s| (!s.whole && s.from.date() == d, s.from, s.to));
        if on.is_empty() && d != today {
            continue;
        }
        out.push(ListLine {
            kind: "day".into(),
            key: ss(d.format("%Y-%m-%d").to_string()),
            number: ss(d.day().to_string()),
            label: ss(d.format("%a").to_string().to_uppercase()),
            note: ss(d.format(if d.year() == today.year() { "%b" } else { "%b %Y" }).to_string()),
            today: d == today,
            ..Default::default()
        });
        let n = on.len();
        let mut said = d != today;
        for s in on {
            if !said && !s.whole && s.from > now {
                said = true;
                out.push(ListLine { kind: "note".into(), key: "now".into(), label: "Now".into(), note: ss(time::hour_words(now.time(), p.twelve)), ..Default::default() });
            }
            let mut v = slip(s, p, &names);
            v.hours = ss(match (s.whole, s.days().0 == d, s.days().1 == d) {
                (true, ..) => if s.task { String::new() } else { "All day".into() },
                (_, true, true) => views::hours_words(s.from.time(), s.to.time(), p.twelve),
                (_, true, _) => format!("from {}", time::hour_words(s.from.time(), p.twelve)),
                (_, _, true) => format!("until {}", time::hour_words(s.to.time(), p.twelve)),
                _ => "All day".into(),
            });
            out.push(ListLine { kind: "slip".into(), only: n == 1, slip: v, ..Default::default() });
        }
        if n == 0 {
            out.push(ListLine { kind: "note".into(), label: "Nothing on today".into(), ..Default::default() });
        }
    }
    out
}

fn agenda(p: &Prefs) {
    let g = m();
    if g.get_line_mode() == "find" {
        return find();
    }
    let (first, days, slots) = r(|x| (x.first, x.days, x.slots.clone()));
    rows!(g, get_list, set_list, day_lines(&slots, first, days, p));
    g.set_list_none("Nothing ahead".into());
    g.set_list_more(days < 1500);
}

// ── the column ──────────────────────────────────────────────────────────────

fn column(p: &Prefs, near: &[Slot], tasks: &[Here]) {
    let g = m();
    let now = time::local(time::now());
    let today = now.date();
    if !cfg!(phone) {
        small(p);
    }
    let next: Vec<NextLine> = near
        .iter()
        .filter(|s| !s.task && !s.whole && !s.off() && s.to > now)
        .take(4)
        .map(|s| {
            let mins = (s.from - now).num_seconds().div_euclid(60) + 1;
            let soon = match mins {
                ..=0 => format!("until {}", time::hour_words(s.to.time(), p.twelve)),
                1..=90 => format!("in {mins} min"),
                _ => String::new(),
            };
            let when = if s.from.date() == today { time::hour_words(s.from.time(), p.twelve) } else { format!("{} {}", views::day_words(s.from.date(), true).split(' ').next().unwrap_or(""), time::hour_words(s.from.time(), p.twelve)) };
            NextLine { id: ss(s.key()), title: ss(title_of(s)), when: ss(when), soon: ss(soon), tint: i32::from(s.tint), call: ss(if mins <= 15 { s.call.as_str() } else { "" }) }
        })
        .collect();
    rows!(g, get_next, set_next, next);
    let (lines, open) = task_lines(tasks, p);
    rows!(g, get_tasks, set_tasks, lines);
    g.set_tasks_open(open as i32);
    g.set_tasks_done(p.tasks_done);
    let cals = cals();
    g.set_can_task(cals.iter().any(|k| k.takes(true) && k.shown) || cals.iter().all(|k| !k.takes(true)));
    rows!(g, get_calendars, set_calendars, cal_lines());
}

/// The small month's own page, or the page's month.
fn small(p: &Prefs) {
    let (on, small, first, days) = r(|x| (x.on, x.small, x.first, x.days));
    let of = small.unwrap_or(on);
    let (a, _) = views::month_weeks(of, p.week);
    let shown = r(|x| x.cals.iter().filter(|k| k.shown && !k.off).cloned().collect::<Vec<_>>());
    let accounts = accounts();
    let slots = store::with(|c| views::on_days(c, &shown, &|k| me(&accounts, k), a, 42)).unwrap_or_default();
    m().set_small(small_month(of, &slots, (first, first + Duration::days(days - 1)), p));
}

/// The tasks in their order: late, today, the days to come, without a day, done.
fn task_lines(tasks: &[Here], p: &Prefs) -> (Vec<TaskLine>, usize) {
    let today = time::today();
    let tints: HashMap<i64, u8> = r(|x| x.cals.iter().map(|k| (k.id, k.tint)).collect());
    let now = time::now();
    let mut v: Vec<(u8, i64, i64, u8, TaskLine)> = tasks
        .iter()
        .filter_map(|h| {
            let e = h.item.events.first()?;
            if e.state == State::Off || e.done > 0 && (!p.tasks_done || e.done < now - 30 * 86_400) {
                return None;
            }
            let day = e.start.map(|s| s.local());
            let group = match day {
                _ if e.done > 0 => 5,
                Some(d) if d.date() < today => 0,
                Some(d) if d.date() == today => 1,
                Some(d) if d.date() < today + Duration::days(7) => 2,
                Some(_) => 3,
                None => 4,
            };
            let due = match (day, e.start) {
                (Some(d), Some(s)) => {
                    let day = match (d.date() - today).num_days() {
                        0 => String::new(),
                        1..=6 => d.format("%A").to_string(),
                        _ => views::short_day(d.date()),
                    };
                    let hour = if s.is_day() { String::new() } else { time::hour_words(d.time(), p.twelve) };
                    [day, hour].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
                }
                _ => String::new(),
            };
            let high = (1..=4).contains(&e.weight);
            let line = TaskLine {
                head: "".into(),
                id: ss(format!("{}|", h.id)),
                title: ss(if e.title.is_empty() { "Task" } else { &e.title }),
                due: ss(due),
                late: group == 0,
                done: e.done > 0,
                tint: i32::from(if e.tint > 0 { e.tint } else { tints.get(&h.cal).copied().unwrap_or(1) }),
                high,
                repeats: h.item.repeats(),
            };
            let order = if e.done > 0 { -e.done } else { e.start.map_or(0, |s| s.at()) };
            Some((group, order, h.id, u8::from(!high), line))
        })
        .collect();
    let open = v.iter().filter(|t| t.0 < 5).count();
    v.sort_by_key(|t| if t.0 == 4 { (t.0, i64::from(t.3), t.2) } else { (t.0, t.1, t.2) });
    let mut last = 9;
    let lines = v
        .into_iter()
        .map(|(group, _, _, _, mut l)| {
            if group != last {
                last = group;
                l.head = ["Late", "Today", "This week", "Later", "No day", "Done"][group as usize].into();
            }
            l
        })
        .collect();
    (lines, open)
}

pub fn cal_line(k: &Cal) -> CalLine {
    CalLine { id: k.id as i32, name: ss(&k.name), tint: i32::from(k.tint), shown: k.shown, fixed: k.fixed, trouble: ss(&k.trouble), account: ss(&k.account), ..Default::default() }
}

fn cal_lines() -> Vec<CalLine> {
    let (accounts, cals, busy) = r(|x| (x.accounts.clone(), x.cals.clone(), x.busy.clone()));
    let mut out = Vec::new();
    let mut group = |head: String, note: &str, busy: bool, list: Vec<&Cal>| {
        for (i, k) in list.into_iter().enumerate() {
            let mut l = cal_line(k);
            if i == 0 {
                (l.head, l.note, l.busy) = (ss(&head), ss(note), busy);
            }
            out.push(l);
        }
    };
    let own: Vec<&Cal> = cals.iter().filter(|k| k.own()).collect();
    let feeds: Vec<&Cal> = cals.iter().filter(|k| k.feed() && !k.off).collect();
    let several = !accounts.is_empty() || !feeds.is_empty();
    group(if several { format!("On this {}", super::DEVICE) } else { String::new() }, "", false, own);
    for a in &accounts {
        group(a.name.clone(), &a.trouble, busy.contains(&a.id), cals.iter().filter(|k| k.account == a.id && !k.off).collect());
    }
    group("Subscribed".into(), "", false, feeds);
    out
}

/// Whether everything of the open panel is still so.
fn panel() {
    let g = m();
    let which = g.get_panel();
    match which.as_str() {
        "peek" => {
            let id = g.get_chosen().to_string();
            if !peek(&id) {
                close_panel();
            }
        }
        "day" => list_of_day(),
        "calendar" => about(r(|x| x.about)),
        _ => {}
    }
}

/// Fills the page of one event. False: it's gone.
fn peek(key: &str) -> bool {
    let Some(Some(f)) = store::with(|c| deeds::find(c, key)) else { return false };
    let p = prefs::get();
    let e = f.event();
    let accounts = accounts();
    let mine = me(&accounts, &f.cal);
    let slot = f.occ.as_ref().map(|o| (o.start.local(), if e.task { o.start.local() } else { o.end.local() }, o.start.is_day()));
    let when = match slot {
        Some((a, b, whole)) => {
            let w = views::when_words(a, b, whole, p.twelve, true);
            if e.task { format!("Due {}", lower_near(&w)) } else { w }
        }
        None => "No day".into(),
    };
    // where it was written in another place's hours
    let zone = match (e.start, e.start.map(|s| s.zone())) {
        (Some(s), Some(time::Zone::Named(z))) if time::offset(z, s.at()) != time::offset(time::here(), s.at()) => {
            let end = e.end.map_or(s, |x| s.at_moment(x.at()));
            format!("{} in {}", views::hours_words(s.naive().time(), end.naive().time(), p.twelve), time::town(z))
        }
        _ => String::new(),
    };
    let main = f.item.main();
    let repeats = main.and_then(|m| m.rule.as_ref().zip(m.start)).map(|(r, s)| r.words(s.naive())).unwrap_or_default();
    let host = e.host.clone();
    let i_host = host.as_ref().is_none_or(|h| mine.iter().any(|a| h.is(a)));
    let answer = store::my_answer(&e, &mine);
    let asks = answer.is_some() && !i_host && !f.cal.fixed && e.state != State::Off;
    let num = |a: Answer| match a {
        Answer::Waiting => 0,
        Answer::Yes => 1,
        Answer::Maybe => 2,
        Answer::No => 3,
    };
    let mut guests: Vec<GuestLine> = Vec::new();
    if let Some(h) = host.as_ref().filter(|_| !e.guests.is_empty()) {
        guests.push(GuestLine { name: ss(h.shown()), email: ss(&h.email), answer: 1, host: true, me: mine.iter().any(|a| h.is(a)) });
    }
    for x in &e.guests {
        if host.as_ref().is_some_and(|h| h.is(&x.email)) {
            continue;
        }
        guests.push(GuestLine { name: ss(x.shown()), email: ss(&x.email), answer: num(x.answer), host: false, me: mine.iter().any(|a| x.is(a)) });
    }
    let count = |a: Answer| e.guests.iter().filter(|x| x.answer == a).count();
    let guest_line = if e.guests.is_empty() {
        String::new()
    } else {
        [(count(Answer::Yes), "coming"), (count(Answer::Maybe), "maybe"), (count(Answer::No), "not coming"), (count(Answer::Waiting), if count(Answer::Waiting) == 1 { "hasn't answered" } else { "haven't answered" })].iter().filter(|x| x.0 > 0).map(|(n, w)| format!("{n} {w}")).collect::<Vec<_>>().join(", ")
    };
    let whole = e.is_day();
    let bells = e.alarms.iter().map(|m| remind::before(*m, whole)).collect::<Vec<_>>().join(", ");
    let clash = match slot {
        Some((a, b, false)) if !e.task && !e.free && e.state != State::Off && answer != Some(Answer::No) => clash_words(key, a, b),
        _ => String::new(),
    };
    let mut marks = vec![];
    if e.state == State::Off {
        marks.push("Cancelled");
    }
    if e.state == State::Maybe {
        marks.push("Not settled yet");
    }
    if e.private {
        marks.push("Private");
    }
    if e.free && !e.task {
        marks.push("Leaves the time free");
    }
    if e.task && (1..=4).contains(&e.weight) {
        marks.push("Important");
    }
    let call = f.call();
    let g = m();
    g.set_peek(Peek {
        id: ss(key),
        title: ss(if e.title.trim().is_empty() { "No title" } else { &e.title }),
        when: ss(when),
        zone: ss(zone),
        repeats: ss(repeats),
        place: ss(if e.place == call { "" } else { &e.place }),
        call_name: ss(call_name(&call)),
        call: ss(&call),
        link: ss(if e.link == call { "" } else { &e.link }),
        links: vm(super::event::links_in(&e.notes).into_iter().filter(|l| *l != call && *l != e.link).take(6).map(ss).collect()),
        notes: ss(super::event::plain(&e.notes)),
        calendar: ss(match accounts.iter().find(|a| a.id == f.cal.account) {
            Some(a) if a.name != f.cal.name => format!("{}, {}", f.cal.name, a.name),
            _ => f.cal.name.clone(),
        }),
        tint: i32::from(if e.tint > 0 { e.tint } else { f.cal.tint }),
        task: e.task,
        done: e.done > 0,
        guests: vm(guests),
        guest_line: ss(guest_line),
        asks,
        answer: answer.map_or(0, num),
        bells: ss(bells),
        clash: ss(clash),
        trouble: ss(if f.kept.error.is_empty() { String::new() } else { format!("Your change hasn't gone through. {}", f.kept.error) }),
        fixed: f.cal.fixed,
        marks: ss(marks.join(", ")),
    });
    true
}

/// "Today" inside a sentence.
fn lower_near(w: &str) -> String {
    for n in ["Today", "Tomorrow", "Yesterday"] {
        if let Some(rest) = w.strip_prefix(n) {
            return format!("{}{rest}", n.to_lowercase());
        }
    }
    w.to_string()
}

/// "Join on Meet": where a call is.
fn call_name(url: &str) -> String {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    let name = [("meet.google.com", "Google Meet"), ("zoom.us", "Zoom"), ("zoom.com", "Zoom"), ("teams.microsoft.com", "Teams"), ("teams.live.com", "Teams"), ("webex.com", "Webex"), ("whereby.com", "Whereby"), ("meet.jit.si", "Jitsi Meet"), ("facetime.apple.com", "FaceTime"), ("call.element.io", "Element Call"), ("discord.gg", "Discord"), ("discord.com", "Discord")]
        .iter()
        .find(|(h, _)| host == *h || host.ends_with(&format!(".{h}")))
        .map(|x| x.1);
    match name {
        Some(n) => format!("Join on {n}"),
        None => format!("Join at {}", host.trim_start_matches("www.")),
    }
}

/// What else takes that time: "At the same time: Dentist and one more".
pub fn clash_words(but: &str, from: NaiveDateTime, to: NaiveDateTime) -> String {
    let (cals, accounts) = r(|x| (x.cals.iter().filter(|k| k.shown && !k.off).cloned().collect::<Vec<_>>(), x.accounts.clone()));
    let days = (to.date() - from.date()).num_days() + 1;
    let slots = store::with(|c| views::on_days(c, &cals, &|k| me(&accounts, k), from.date(), days)).unwrap_or_default();
    clash_of(&slots, but, from, to)
}

pub fn clash_of(slots: &[Slot], but: &str, from: NaiveDateTime, to: NaiveDateTime) -> String {
    let v = views::clashes(slots, but, from, to);
    match v.as_slice() {
        [] => String::new(),
        [one] => format!("At the same time: {}", title_of(one)),
        [a, b] => format!("At the same time: {} and {}", title_of(a), title_of(b)),
        [a, rest @ ..] => format!("At the same time: {} and {} more", title_of(a), rest.len()),
    }
}

// ── moving about ────────────────────────────────────────────────────────────

/// The phone turned its page itself.
#[cfg(phone)]
pub fn be_at(view: &str, on: NaiveDate) {
    if r(|x| x.view != view) {
        prefs::edit(|p| p.view = view.into());
    }
    r(|x| (x.view, x.on, x.here) = (view.into(), on, true));
    later();
}

/// What's on some days, in every calendar that's shown.
#[cfg(phone)]
pub fn slots_on(first: NaiveDate, days: i64) -> Vec<Slot> {
    let (cals, accounts) = r(|x| (x.cals.iter().filter(|k| k.shown && !k.off).cloned().collect::<Vec<_>>(), x.accounts.clone()));
    store::with(|c| views::on_days(c, &cals, &|k| me(&accounts, k), first, days)).unwrap_or_default()
}

/// Opens on a view. The hours scroll to where the day begins.
pub fn go(view: &str) {
    let view = match view {
        "day" | "days" | "week" | "month" | "year" => view,
        _ => "agenda",
    };
    leave_find();
    r(|x| {
        (x.view, x.small, x.list) = (view.into(), None, LIST);
    });
    prefs::edit(|p| p.view = view.into());
    scroll_to_day();
    refresh();
}

fn turn(way: i32) {
    let n = r(|x| {
        x.turned = (x.turned.abs() + 1) * way.signum();
        x.turned
    });
    m().set_turned(n);
}

fn step(n: i32) {
    leave_find();
    let p = prefs::get();
    r(|x| {
        let k = i64::from(n);
        x.on = match x.view.as_str() {
            "day" => x.on + Duration::days(k),
            "days" => x.on + Duration::days(k * p.days),
            "month" => time::add_months(x.on, n),
            "year" => time::add_months(x.on, 12 * n),
            _ => x.on + Duration::days(7 * k),
        };
        (x.small, x.list) = (None, LIST);
    });
    refresh();
    turn(n);
}

fn today() {
    leave_find();
    show_day(time::today());
    scroll_to_day();
}

/// The page goes to a day, in the view it's in.
pub fn show_day(d: NaiveDate) {
    let (first, days, on) = r(|x| (x.first, x.days, x.on));
    r(|x| (x.on, x.small, x.list) = (d, None, LIST));
    refresh();
    if d < first || d >= first + Duration::days(days) {
        turn(if d < on { -1 } else { 1 });
    }
}

/// Shows some days, in the view that has room for them.
pub fn show_span(first: NaiveDate, days: i64) {
    r(|x| (x.on, x.small, x.list) = (first, None, LIST));
    go(match days {
        1 => "day",
        2..=7 => "week",
        8..=31 => "month",
        _ => "year",
    });
}

/// The hours open where the day begins, or where the hour is.
fn scroll_to_day() {
    let p = prefs::get();
    let (first, days) = r(|x| range(&x.view, x.on, &p, x.list));
    let now = time::local(time::now());
    let today = (first..first + Duration::days(days)).contains(&now.date());
    let mut h = p.begin as f32 - 0.3;
    if today {
        let n = now.hour() as f32;
        // early and late too, the hour that is stays in sight
        h = if n < h { n - 0.5 } else { h.max(n - 6.0) };
    }
    let g = m();
    g.set_scroll_to(h.max(0.0));
    g.set_scroll_tick(g.get_scroll_tick() + 1);
}

fn day(k: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(k, "%Y-%m-%d").ok()
}

/// A route: "calendar", "calendar:day:2026-03-04", "calendar:view:month",
/// "calendar:event:12|20260304".
pub fn route(route: &str, again: bool) {
    let first = !r(|x| std::mem::replace(&mut x.here, true));
    // there's always one to write in
    store::with(|c| if store::calendars(c).is_empty() { deeds::home(c, 0, false); });
    let mut parts = route.splitn(3, ':').skip(1);
    match (parts.next(), parts.next()) {
        (Some("day"), Some(d)) => {
            if let Some(d) = day(d) {
                r(|x| x.on = d);
                if !hours_shown(&r(|x| x.view.clone())) {
                    r(|x| x.view = "day".into());
                }
                scroll_to_day();
            }
            refresh();
        }
        (Some("view"), Some(v)) => {
            r(|x| x.on = time::today());
            go(v);
        }
        (Some("event"), Some(k)) => {
            let at = store::with(|c| deeds::find(c, k)).flatten().and_then(|f| f.occ.map(|o| o.start.local()));
            if let Some(t) = at {
                r(|x| x.on = t.date());
                scroll_to(t);
            }
            refresh();
            open(k);
        }
        _ => {
            if again {
                today();
            } else {
                if first {
                    scroll_to_day();
                }
                refresh();
            }
        }
    }
}

pub fn left() {
    r(|x| x.here = false);
}

fn scroll_to(t: NaiveDateTime) {
    let g = m();
    g.set_scroll_to((t.hour() as f32 - 2.0).max(0.0));
    g.set_scroll_tick(g.get_scroll_tick() + 1);
}

// ── changes ─────────────────────────────────────────────────────────────────

/// Something was changed: said in a line, with a way back.
pub fn did(words: &str, undo: Undo) {
    let told = post::telling(&undo);
    r(|x| {
        x.undo.push((words.into(), undo));
        if x.undo.len() > 40 {
            x.undo.remove(0);
        }
    });
    work::poke();
    changed();
    toast::offer(&if told.is_empty() { words.to_string() } else { format!("{words}. {told}") }, "Undo", take_back);
}

/// Takes the last change back.
pub fn take_back() {
    let Some((words, u)) = r(|x| x.undo.pop()) else { return toast::say("Nothing to undo") };
    post::hold_back(&u);
    store::with(|c| deeds::take_back(c, &u));
    work::poke();
    changed();
    toast::say(&format!("Undone: {words}"));
}

/// Asks something over the page; the answer's key, or nothing for Cancel.
pub fn ask(title: &str, words: &str, answers: &[(&str, &str)], bad: bool, then: impl FnOnce(&str) + 'static) {
    let g = m();
    g.set_ask(ss(title));
    g.set_ask_words(ss(words));
    g.set_ask_bad(bad);
    g.set_ask_answers(vm(answers.iter().map(|(k, l)| choice(k, l, "")).collect()));
    r(|x| x.ask = Some(Box::new(then)));
    crate::take_keys();
}

fn answered(k: &str) {
    m().set_ask("".into());
    let then = r(|x| x.ask.take());
    if let Some(f) = then {
        // Cancel is heard too: a slip that was moved goes back
        f(k);
    }
}

/// Which days a change of a series is for. `later`: leave "This and the following" out.
pub fn which(f: &Found, title: &str, bad: bool, only_all: bool, then: impl FnOnce(Reach) + 'static, not: impl FnOnce() + 'static) {
    if !f.item.repeats() {
        return then(Reach::All);
    }
    let first = f.occ.as_ref().and_then(|o| o.rid).is_some_and(|r| Some(r) == f.item.main().and_then(|e| e.start));
    let mut a: Vec<(&str, &str)> = vec![];
    if !only_all {
        a.push(("one", if f.item.task() { "Only this time" } else { "Only this one" }));
    }
    if !first {
        a.push(("on", "This and all after it"));
    }
    a.push(("all", "All of them"));
    ask(title, "", &a, bad, move |k| match k {
        "one" => then(Reach::This),
        "on" => then(Reach::Following),
        "all" => then(Reach::All),
        _ => not(),
    });
}

pub fn found(key: &str) -> Option<Found> {
    store::with(|c| deeds::find(c, key)).flatten()
}

/// Changes the calendar's owner wouldn't let through are told apart before they're tried.
fn may(f: &Found) -> bool {
    if f.cal.fixed {
        toast::bad(&format!("{} can only be read.", f.cal.name));
    }
    !f.cal.fixed
}

/// Changes an event, in another calendar too.
pub fn rewrite(key: &str, new: &Event, reach: Reach, to: Option<i64>) -> Option<Done> {
    let f = found(key)?;
    let mut new = new.clone();
    deeds::asked_anew(&f.event(), &mut new, &me(&accounts(), &f.cal));
    store::with(|c| deeds::change(c, key, &new, reach, to)).flatten()
}

/// Writes a change of a slip that was moved, once it's known for which days.
fn put_moved(key: &str, new: Event, words: String) {
    let Some(f) = found(key) else { return later() };
    if !may(&f) {
        return later();
    }
    let k = key.to_string();
    let title = format!("Move \u{201c}{}\u{201d}?", short(&f.event().title));
    which(&f, &title, false, false, move |reach| {
        if let Some(d) = rewrite(&k, &new, reach, None) {
            post::changed(&d);
            keep_chosen(&d);
            did(&words, d.undo);
        }
    }, later);
}

/// What's open stays open under its new key.
pub fn keep_chosen(d: &Done) {
    let g = m();
    if g.get_panel() == "peek" && !d.key.is_empty() {
        g.set_chosen(ss(&d.key));
    }
}

pub fn short(s: &str) -> String {
    if s.trim().is_empty() {
        "No title".into()
    } else if s.chars().count() > 40 {
        format!("{}…", s.chars().take(39).collect::<String>().trim_end())
    } else {
        s.into()
    }
}

fn remove(key: &str) {
    let Some(f) = found(key).filter(may) else { return };
    let k = key.to_string();
    let e = f.event();
    let title = format!("Delete \u{201c}{}\u{201d}?", short(&e.title));
    let words = format!("Deleted {}", short(&e.title));
    let task = e.task;
    which(&f, &title, true, false, move |reach| {
        if let Some(Some(d)) = store::with(|c| deeds::remove(c, &k, reach)) {
            post::changed(&d);
            if m().get_chosen() == k.as_str() || task && m().get_panel() == "peek" {
                close_panel();
            }
            did(&words, d.undo);
        }
    }, || {});
}

/// A task is done, from its reminder.
pub fn done(key: &str) {
    if found(key).is_some_and(|f| f.item.task() && f.event().done == 0) {
        tick(key);
    }
}

fn tick(key: &str) {
    let Some(f) = found(key).filter(may) else { return };
    let done = f.event().done > 0;
    if let Some(Some(d)) = store::with(|c| deeds::tick(c, key, !done)) {
        let title = short(&f.event().title);
        did(&if done { format!("{title} is open again") } else { format!("Done: {title}") }, d.undo);
    }
}

fn answer(key: &str, n: i32) {
    let Some(f) = found(key).filter(may) else { return };
    let say = match n {
        1 => Answer::Yes,
        2 => Answer::Maybe,
        _ => Answer::No,
    };
    let k = key.to_string();
    which(&f, "Answer for which?", false, false, move |reach| {
        let mine = found(&k).map(|f| me(&accounts(), &f.cal)).unwrap_or_default();
        // from a day on isn't something an answer can say: then it's all of them
        let reach = if reach == Reach::This { Reach::This } else { Reach::All };
        if let Some(Some(d)) = store::with(|c| deeds::answer(c, &k, &mine, say, reach)) {
            post::answered(&d, say);
            did(match say {
                Answer::Yes => "You're going",
                Answer::Maybe => "You may go",
                _ => "You're not going",
            }, d.undo);
        }
    }, || {});
}

// ── the pointer ─────────────────────────────────────────────────────────────

fn quarter(t: NaiveDateTime) -> NaiveDateTime {
    let m = i64::from(t.minute() % 15);
    t - Duration::minutes(m) - Duration::seconds(i64::from(t.second()))
}

/// The time at a place on the page. In the month there are only days.
fn at(x: f32, y: f32) -> (NaiveDateTime, bool) {
    let (view, first, days) = r(|q| (q.view.clone(), q.first, q.days));
    if view == "month" {
        let weeks = days / 7;
        let d = i64::from((x.floor() as i32).clamp(0, 6)) + 7 * i64::from(y.floor() as i32).clamp(0, weeks - 1);
        return ((first + Duration::days(d)).and_time(NaiveTime::MIN), true);
    }
    let d = first + Duration::days(i64::from(x.floor() as i32).clamp(0, days - 1));
    if y < 0.0 {
        return (d.and_time(NaiveTime::MIN), true);
    }
    (d.and_time(NaiveTime::MIN) + Duration::minutes((y.clamp(0.0, 23.99) * 60.0) as i64), false)
}

fn take(id: &str, part: &str, x: f32, y: f32) {
    let slot = r(|q| q.slots.iter().find(|s| s.key() == id).cloned());
    let (t, whole) = at(x, y);
    let g = m();
    let h = match &slot {
        Some(s) => Hold { part: part.into(), x, y, from: s.from, to: s.to, whole: s.whole, moved: false, slot: Some(s.clone()) },
        None => Hold { part: "new".into(), x, y, from: if whole { t } else { quarter(t) }, to: t, whole, moved: false, slot: None },
    };
    r(|q| q.hold = Some(h));
    if slot.is_some() && g.get_panel() != "edit" {
        g.set_chosen(ss(id));
    }
}

fn pull(x: f32, y: f32) {
    let Some((part, slot, x0, y0, view)) = r(|q| q.hold.as_ref().map(|h| (h.part.clone(), h.slot.clone(), h.x, h.y, q.view.clone()))) else { return };
    let (t, whole) = at(x, y);
    let (t0, whole0) = at(x0, y0);
    let p = prefs::get();
    if slot.as_ref().is_some_and(|s| s.fixed) {
        return;
    }
    let (from, to, whole) = match (&slot, part.as_str()) {
        // drawing a new one: from where it was pressed to where it is now
        (None, _) => {
            if whole0 || view == "month" {
                let (a, b) = (t0.date().min(t.date()), t0.date().max(t.date()));
                (a.and_time(NaiveTime::MIN), (b + Duration::days(1)).and_time(NaiveTime::MIN), true)
            } else {
                let t = if whole { t0.date().and_time(NaiveTime::MIN) } else { t0.date().and_time(t.time()) };
                let (a, b) = if t >= t0 { (quarter(t0), quarter(t) + Duration::minutes(15)) } else { (quarter(t), quarter(t0) + Duration::minutes(15)) };
                (a, b, false)
            }
        }
        // its end follows
        (Some(s), "end") => {
            if s.whole {
                let b = t.date().max(s.from.date());
                (s.from, (b + Duration::days(1)).and_time(NaiveTime::MIN), true)
            } else {
                // by the day that's under the pointer, as far as the hours go
                let b = quarter(t + Duration::seconds(450));
                (s.from, b.max(s.from + Duration::minutes(15)), false)
            }
        }
        // the whole of it
        (Some(s), _) => {
            let days = Duration::days((t.date() - t0.date()).num_days());
            if view == "month" || s.whole && whole {
                (s.from + days, s.to + days, s.whole)
            } else if whole {
                // up among the whole days
                let d = t.date().and_time(NaiveTime::MIN);
                (d, d + Duration::days(1), true)
            } else if s.whole {
                // down into the hours
                let a = quarter(t);
                (a, a + Duration::minutes(if s.task { 0 } else { p.long }), false)
            } else {
                let by = (y - y0) * 60.0;
                let a = quarter(s.from + Duration::seconds((by * 60.0) as i64 + 450) + days);
                // not out of the day it's held in
                let day = s.from.date() + days;
                let a = a.clamp(day.and_time(NaiveTime::MIN), day.and_time(NaiveTime::MIN) + Duration::minutes(1425));
                (a, a + (s.to - s.from), false)
            }
        }
    };
    let (title, tint, task) = match &slot {
        Some(s) => (title_of(s).to_string(), s.tint, s.task),
        None => ("New event".into(), usual_tint(), false),
    };
    r(|q| {
        if let Some(h) = &mut q.hold {
            (h.from, h.to, h.whole, h.moved) = (from, to, whole, true);
        }
        q.ghost = Some((from, to, whole, title, tint, task));
    });
    m().set_holding(slot.is_some());
    ghosts();
}

fn let_go(moved: bool) {
    let Some(h) = r(|q| q.hold.take()) else { return };
    let g = m();
    g.set_holding(false);
    let stale = r(|q| std::mem::take(&mut q.stale));
    if stale {
        later();
    }
    if !(moved && h.moved) {
        r(|q| q.ghost = None);
        ghosts();
        return match h.slot {
            Some(s) => open(&s.key()),
            None => pressed(h.from, h.whole),
        };
    }
    r(|q| q.ghost = None);
    let Some(s) = h.slot else {
        // drawn: the editor has it from here on
        return edit::draw(h.from, h.to, h.whole);
    };
    if (h.from, h.to, h.whole) == (s.from, s.to, s.whole) {
        ghosts();
        return;
    }
    if m().get_panel() == "edit" && edit::is(&s.key()) {
        ghosts();
        return edit::times(h.from, h.to, h.whole);
    }
    ghosts();
    shift(&s.key(), h.from, h.to, h.whole);
}

/// Something goes to other times.
pub fn shift(key: &str, from: NaiveDateTime, to: NaiveDateTime, whole: bool) {
    let Some(f) = found(key) else { return later() };
    let old = f.event();
    let words = format!("{}: {}", short(&old.title), views::when_words(from, to, whole, prefs::get().twelve, true));
    put_moved(key, with_times(&old, from, to, whole), words);
}

/// An event at other times on the clock here. It stays on the clock it was written by.
pub fn with_times(e: &Event, from: NaiveDateTime, to: NaiveDateTime, whole: bool) -> Event {
    let mut n = e.clone();
    if whole {
        let last = super::event::last_day(from, to).max(from.date());
        n.start = Some(When::Day(from.date()));
        n.end = (!e.task).then_some(When::Day(last + Duration::days(1)));
        if !e.is_day() {
            n.alarms.clear();
        }
        return n;
    }
    let start = match e.start {
        Some(s @ When::At(_, z)) if z != time::Zone::Floating => s.at_moment(When::here(from).at()),
        Some(When::At(..)) => When::At(from, time::Zone::Floating),
        _ => When::here(from),
    };
    n.start = Some(start);
    n.end = (!e.task).then(|| start.at_moment(start.at() + (to - from).num_seconds()));
    if e.is_day() {
        n.alarms.clear();
    }
    n
}

/// An empty place was pressed.
fn pressed(t: NaiveDateTime, whole: bool) {
    if r(|q| q.view == "month") {
        m().set_chosen("".into());
        return list_day(t.date());
    }
    if m().get_panel() == "edit" && !edit::fresh() {
        return edit::close();
    }
    let long = Duration::minutes(prefs::get().long);
    edit::draw(t, if whole { t + Duration::days(1) } else { t + long }, whole);
}

/// Shows where something is drawn, moved or typed.
pub fn ghosts() {
    if cfg!(phone) {
        return;
    }
    let g = m();
    let p = prefs::get();
    let (ghost, view, first, days) = r(|q| (q.ghost.clone(), q.view.clone(), q.first, q.days as usize));
    let mut out = vec![];
    if let Some((from, to, whole, title, tint, task)) = ghost.or_else(edit::ghost) {
        let s = Slot {
            item: 0,
            cal: 0,
            day: String::new(),
            tint,
            title,
            place: String::new(),
            start: When::here(from),
            end: When::here(to),
            from,
            to,
            whole,
            task,
            done: false,
            free: false,
            state: State::Sure,
            answer: None,
            repeats: false,
            call: String::new(),
            trouble: false,
            fixed: false,
        };
        let mut v = slip(&s, &p, &HashMap::new());
        (v.past, v.hours) = (false, ss(if whole { String::new() } else if task { time::hour_words(from.time(), p.twelve) } else { views::hours_words(from.time(), to.time(), p.twelve) }));
        let one = [s];
        if view == "month" {
            for w in 0..days / 7 {
                for b in views::bars(&one, first + Duration::days(w as i64 * 7), 7, |_| true) {
                    out.push(Slip { x: b.from as f32, w: b.days as f32, y: w as f32, h: 1.0, begun: b.begun, goes_on: b.goes_on, bar: true, ..v.clone() });
                }
            }
        } else if hours_shown(&view) {
            let line = |b: &views::Bar| (0..).find(|l| !g.get_bars().iter().any(|q| q.y as i32 == *l && q.x < (b.from + b.days) as f32 && q.x + q.w > b.from as f32)).unwrap_or(0);
            for b in views::bars(&one, first, days, Slot::band) {
                out.push(Slip { x: b.from as f32, w: b.days as f32, y: line(&b) as f32, h: 1.0, begun: b.begun, goes_on: b.goes_on, bar: true, ..v.clone() });
            }
            for q in views::hours(&one, first, days, 0.25) {
                out.push(Slip { x: q.day as f32 + q.x, w: q.w, clear: 1.0, y: q.from, h: q.long, begun: q.begun, goes_on: q.goes_on, ..v.clone() });
            }
        }
    }
    rows!(g, get_ghosts, set_ghosts, out);
}

/// Where new events go, as things are (`deeds::home` makes one when there's none).
fn usual() -> Option<Cal> {
    let p = prefs::get();
    r(|x| x.cals.iter().find(|k| k.id == p.usual && k.takes(false)).or_else(|| x.cals.iter().find(|k| k.takes(false) && k.shown)).or_else(|| x.cals.iter().find(|k| k.takes(false))).cloned())
}

/// The colour something new would have.
pub fn usual_tint() -> u8 {
    usual().map_or(1, |k| k.tint)
}

fn wheel(dx: f32, dy: f32) {
    let by = if dx.abs() > dy.abs() { dx } else { dy };
    let go = r(|q| {
        let now = std::time::Instant::now();
        // one push of a touchpad turns one page
        if q.wheel.1.is_some_and(|t| t.elapsed().as_millis() < 280) {
            return 0;
        }
        q.wheel.0 = if q.wheel.0.signum() == by.signum() { q.wheel.0 + by } else { by };
        if q.wheel.0.abs() < 40.0 {
            return 0;
        }
        q.wheel = (0.0, Some(now));
        if by < 0.0 { 1 } else { -1 }
    });
    if go != 0 {
        step(go);
    }
}

// ── the menu where the pointer is ───────────────────────────────────────────

fn menu_at(id: &str, x: f32, y: f32, px: f32, py: f32) {
    let (t, whole) = at(x, y);
    let t = if whole { t } else { quarter(t) };
    r(|q| q.menu = (id.into(), t, whole));
    let list = if id.is_empty() {
        let d = if whole { views::short_day(t.date()) } else { format!("{} {}", t.format("%a"), time::hour_words(t.time(), prefs::get().twelve)) };
        vec![choice("new", "New event", &d), choice("task", "New task", &views::short_day(t.date())), choice("day", "Open the day", ""), choice("free", "Copy the free times", "")]
    } else {
        let Some(f) = found(id) else { return };
        let e = f.event();
        let mut v = vec![choice("open", "Open", "")];
        if !f.cal.fixed {
            if e.task {
                v.push(choice("tick", if e.done > 0 { "Not done yet" } else { "Done" }, "x"));
            }
            v.push(choice("edit", "Edit", "e"));
            if f.occ.is_some() {
                v.push(choice("tomorrow", "Move to the next day", ""));
                v.push(choice("week", "Move a week on", ""));
            }
            v.push(choice("again", "Make a copy", ""));
        }
        if !f.call().is_empty() {
            v.push(choice("join", "Join the call", ""));
        }
        v.push(choice("copy", "Copy as words", ""));
        v.push(choice("file", "Save as a file…", ""));
        if !f.cal.fixed {
            v.push(choice("remove", "Delete", "Del"));
        }
        m().set_chosen(ss(id));
        v
    };
    let g = m();
    g.set_here_x(px);
    g.set_here_y(py);
    g.set_here_menu(vm(list));
}

fn menu_picked(k: &str) {
    let (id, t, whole) = r(|q| q.menu.clone());
    m().set_here_menu(vm(vec![]));
    let long = Duration::minutes(prefs::get().long);
    match k {
        "new" => {
            let month = r(|q| q.view == "month");
            if month { edit::on_day(t.date(), false) } else { edit::draw(t, if whole { t + Duration::days(1) } else { t + long }, whole) }
        }
        "task" => edit::on_day(t.date(), true),
        "day" => open_day(t.date()),
        "free" => copy_free(t.date(), 1),
        "open" => open(&id),
        "tick" => tick(&id),
        "edit" => edit::open(&id),
        "tomorrow" | "week" => {
            let Some(f) = found(&id) else { return };
            let e = f.event();
            let by = Duration::days(if k == "week" { 7 } else { 1 });
            let Some(s) = e.start else { return };
            let to = s.with(s.naive() + by);
            let words = format!("{}: {}", short(&e.title), views::day_words(to.local().date(), true));
            put_moved(&id, deeds::moved(&e, to), words);
        }
        "again" => edit::again(&id),
        "join" => {
            if let Some(f) = found(&id) {
                actions::open_web(&f.call());
            }
        }
        "copy" => copy(&id),
        "file" => to_file(&id),
        "remove" => remove(&id),
        _ => {}
    }
}

// ── panels ──────────────────────────────────────────────────────────────────

pub fn open(key: &str) {
    if m().get_panel() == "edit" {
        if edit::is(key) {
            return;
        }
        edit::close();
    }
    m().set_chosen(ss(key));
    if peek(key) {
        m().set_panel("peek".into());
        crate::take_keys();
    }
}

pub fn close_panel() {
    let g = m();
    if g.get_panel() == "edit" {
        return edit::close();
    }
    g.set_panel("".into());
    g.set_chosen("".into());
    r(|q| {
        q.sure = false;
        q.found.clear();
    });
}

pub fn panel_is(name: &str) {
    m().set_panel(name.into());
}

fn open_day(d: NaiveDate) {
    r(|q| q.on = d);
    go("day");
}

fn list_day(d: NaiveDate) {
    if m().get_panel() == "edit" {
        edit::close();
    }
    r(|q| q.day = d);
    list_of_day();
    m().set_panel("day".into());
}

fn list_of_day() {
    let g = m();
    let p = prefs::get();
    let (d, cals, accounts) = r(|q| (q.day, q.cals.iter().filter(|k| k.shown && !k.off).cloned().collect::<Vec<_>>(), q.accounts.clone()));
    let slots = store::with(|c| views::on_days(c, &cals, &|k| me(&accounts, k), d, 1)).unwrap_or_default();
    let (s, h) = tubcal_core::season::of(d.month(), d.day());
    g.set_day_title(ss(views::day_words(d, true)));
    g.set_day_note(ss(format!("{s} · {h}")));
    let lines = day_lines(&slots, d, 1, &p).into_iter().filter(|l| l.kind == "slip").map(|l| l.slip).collect();
    rows!(g, get_day_slips, set_day_slips, lines);
}

/// A calendar's own page.
pub fn about(id: i64) {
    let Some(k) = store::with(|c| store::calendar(c, id)).flatten() else { return close_panel() };
    let g = m();
    if r(|q| std::mem::replace(&mut q.about, id)) != id || g.get_panel() != "calendar" {
        r(|q| q.sure = false);
        g.set_about_name(ss(&k.name));
    }
    g.set_about(cal_line(&k));
    let account = accounts().into_iter().find(|a| a.id == k.account);
    g.set_about_kind(ss(match &account {
        Some(a) if k.fixed => format!("{}, read only", a.name),
        Some(a) => a.name.clone(),
        None if k.feed() => "Subscribed".into(),
        None => format!("On this {}, without an account", super::DEVICE),
    }));
    g.set_about_own(k.own());
    g.set_about_remind(k.remind);
    g.set_about_usual(usual().is_some_and(|u| u.id == k.id));
    let (hour, whole) = (deeds::usual_bells(&k, false), deeds::usual_bells(&k, true));
    let say = |v: &[i64], day: bool| if v.is_empty() { "None".into() } else { v.iter().map(|m| remind::before(*m, day)).collect::<Vec<_>>().join(", ") };
    g.set_about_bells(ss(say(&hour, false)));
    g.set_about_day_bells(ss(say(&whole, true)));
    g.set_bell_choices(vm(bell_choices(false, true)));
    g.set_day_bell_choices(vm(bell_choices(true, true)));
    g.set_about_count(store::with(|c| store::count(c, id)).unwrap_or(0) as i32);
    g.set_about_sure(r(|q| q.sure));
    if g.get_panel() == "edit" {
        edit::close();
    }
    g.set_panel("calendar".into());
}

/// Reminders to choose from.
pub fn bell_choices(whole: bool, none: bool) -> Vec<Choice> {
    let list: &[i64] = if whole { &[-540, 360, 900, 2340, 9540] } else { &[0, 5, 10, 15, 30, 60, 120, 1440, 2880, 10_080] };
    let mut v = if none { vec![choice("none", "None", "")] } else { vec![] };
    v.extend(list.iter().map(|m| choice(&m.to_string(), &remind::before(*m, whole), "")));
    v
}

fn edit_calendar(id: i64, f: impl FnOnce(&mut Cal)) {
    store::with(|c| {
        if let Some(mut k) = store::calendar(c, id) {
            f(&mut k);
            store::put_calendar(c, &k);
        }
    });
    changed();
}

fn set_about(k: &str, v: &str) {
    let id = r(|q| q.about);
    match k {
        "usual" => {
            let to = if v == "yes" { Some(id) } else { r(|q| q.cals.iter().filter(|k| k.id != id && k.takes(false)).min_by_key(|k| !k.shown).map(|k| k.id)) };
            // with no other that takes them, they stay here
            let to = to.unwrap_or(id);
            let tasks = store::with(|c| store::calendar(c, to)).flatten().is_some_and(|k| k.tasks);
            prefs::edit(|p| {
                p.usual = to;
                if tasks {
                    p.usual_tasks = p.usual;
                }
            });
            later();
        }
        "remind" => edit_calendar(id, |k| k.remind = v == "yes"),
        "bells" | "day-bells" => {
            let which = usize::from(k == "day-bells");
            let new: Vec<i64> = v.parse().ok().into_iter().collect();
            edit_calendar(id, |c| {
                let mut b = [deeds::usual_bells(c, false), deeds::usual_bells(c, true)];
                b[which] = new;
                c.bells = Some(b);
            });
        }
        "export" => export(Some(id), "ics"),
        "import" => {
            r(|q| q.into = id.to_string());
            import_into();
        }
        _ => {}
    }
}

fn forget_calendar() {
    let (id, sure) = r(|q| (q.about, q.sure));
    let Some(k) = store::with(|c| store::calendar(c, id)).flatten() else { return };
    if k.own() && !sure && store::with(|c| store::count(c, id)).unwrap_or(0) > 0 {
        r(|q| q.sure = true);
        return m().set_about_sure(true);
    }
    if k.account.is_empty() {
        // what a file or an address held can come back
        store::with(|c| store::forget_calendar(c, id));
        toast::say(&if k.feed() { format!("Unsubscribed from {}", k.name) } else { format!("Deleted {}", k.name) });
    } else {
        store::with(|c| {
            store::put_calendar(c, &Cal { off: true, ..k.clone() });
            store::empty(c, id);
        });
        toast::say(&format!("{} is no longer synced here. Settings brings it back", k.name));
    }
    close_panel();
    changed();
}

fn new_calendar() {
    let id = store::with(|c| store::put_calendar(c, &Cal { name: "New calendar".into(), ..deeds::blank_calendar(c) }));
    let Some(id) = id else { return };
    if crate::section() != "calendar" {
        nav::go("calendar");
    }
    changed();
    about(id);
}

/// Only this calendar; pressed again, all of those from before.
fn only(id: i64) {
    let now: Vec<i64> = r(|q| q.cals.iter().filter(|k| k.shown).map(|k| k.id).collect());
    let was = r(|q| q.before_only.take());
    let on: Vec<i64> = match was {
        Some((k, v)) if k == id && now == [id] => v,
        Some((_, v)) if now.len() == 1 => {
            r(|q| q.before_only = Some((id, v)));
            vec![id]
        }
        _ => {
            r(|q| q.before_only = Some((id, now)));
            vec![id]
        }
    };
    let all: Vec<i64> = r(|q| q.cals.iter().map(|k| k.id).collect());
    store::with(|c| {
        for k in all {
            store::show_calendar(c, k, on.contains(&k));
        }
    });
    changed();
}

// ── the line ────────────────────────────────────────────────────────────────

fn typed(t: &str) {
    let g = m();
    if g.get_line_mode() == "find" {
        FIND.with(|f| f.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(90), find));
        return;
    }
    let p = prefs::get();
    if t.trim().is_empty() {
        r(|q| q.ghost = None);
        g.set_guessed(false);
        return ghosts();
    }
    let q = quick_of(t);
    let cal = calendar_for(&q);
    let e = &q.event;
    let (from, to, whole) = times_of(e);
    let mut words = match (e.start, q.dated) {
        (Some(_), _) => views::when_words(from, to, whole, p.twelve, true),
        _ => "Task without a day".into(),
    };
    if e.task && e.start.is_some() {
        words = format!("Task, {}", lower_near(&words));
    }
    let mut more = vec![];
    if let Some((rule, s)) = e.rule.as_ref().zip(e.start) {
        more.push(rule.words(s.naive()));
    }
    if !e.place.is_empty() {
        more.push(format!("at {}", e.place));
    }
    if !e.guests.is_empty() {
        more.push(format!("with {}", rule::and(&e.guests.iter().map(|g| g.shown()).collect::<Vec<_>>())));
    }
    let k = cals().into_iter().find(|k| k.id == cal);
    if let Some(k) = &k {
        more.push(k.name.clone());
    }
    let tint = if e.tint > 0 { e.tint } else { k.map_or_else(usual_tint, |k| k.tint) };
    let title = if e.title.is_empty() { "New event".to_string() } else { e.title.clone() };
    g.set_guess(Slip { title: ss(&title), tint: i32::from(tint), task: e.task, ..Default::default() });
    g.set_guess_when(ss(words));
    g.set_guess_more(ss(more.join("  ·  ")));
    g.set_guessed(true);
    r(|x| x.ghost = e.start.map(|_| (from, to, whole, title, tint, e.task)));
    ghosts();
}

/// What the line says, on the day that's looked at when it doesn't say which.
fn quick_of(t: &str) -> quick::Quick {
    let p = prefs::get();
    let now = time::local(time::now());
    let mut q = quick::read(t, now, p.long);
    let (view, on) = r(|x| (x.view.clone(), x.on));
    if !q.dated
        && view == "day"
        && on != now.date()
        && let Some(s) = q.event.start
    {
        let by = on - s.local().date();
        q.event = deeds::moved(&q.event, s.with(s.naive() + by));
    }
    q
}

/// The calendar a line names with #, or the usual one.
pub fn calendar_for(q: &quick::Quick) -> i64 {
    let task = q.event.task;
    let p = prefs::get();
    let low = q.calendar.to_lowercase();
    if !low.is_empty() {
        let near = |k: &&Cal| {
            let n = k.name.to_lowercase().replace(' ', "");
            k.takes(task) && (n.starts_with(&low) || n.contains(&low))
        };
        if let Some(k) = cals().iter().find(near) {
            return k.id;
        }
    }
    store::with(|c| deeds::home(c, if task { p.usual_tasks } else { p.usual }, task)).unwrap_or(0)
}

/// An event's times on the clock here; one without a day has today's.
pub fn times_of(e: &Event) -> (NaiveDateTime, NaiveDateTime, bool) {
    let today = time::today().and_time(NaiveTime::MIN);
    let Some(s) = e.start else { return (today, today, true) };
    let from = s.local();
    let to = if e.task { from } else { e.end.map_or(from, |x| x.local()) };
    (from, to, s.is_day())
}

fn enter(whole_page: bool) {
    let g = m();
    let t = g.get_line().trim().to_string();
    if g.get_line_mode() == "find" {
        // the first that was found
        let first = g.get_list().iter().find(|l| l.kind == "slip").map(|l| l.slip.id.to_string());
        if let Some(d) = date_in(&t) {
            leave_line();
            r(|q| q.on = d);
            if r(|q| q.view == "agenda" || q.view == "year") { open_day(d) } else { show_day(d) }
            return;
        }
        if let Some(id) = first {
            open(&id);
        }
        return;
    }
    if t.is_empty() {
        return if whole_page { edit::new() } else { crate::take_keys() };
    }
    let q = quick_of(&t);
    let cal = calendar_for(&q);
    if whole_page {
        leave_line();
        return edit::with(q.event, cal);
    }
    let mut e = q.event;
    let k = store::with(|c| store::calendar(c, cal)).flatten().unwrap_or_default();
    if e.alarms.is_empty() && e.start.is_some() {
        e.alarms = deeds::usual_bells(&k, e.is_day());
    }
    if e.title.is_empty() {
        e.title = if e.task { "Task" } else { "New event" }.into();
    }
    post::host(&mut e, &k, &accounts());
    let d = store::with(|c| deeds::add(c, cal, &e));
    let Some(d) = d else { return };
    post::changed(&d);
    leave_line();
    let (from, to, whole) = times_of(&e);
    if e.start.is_some() {
        let (first, days) = r(|q| (q.first, q.days));
        if from.date() < first || from.date() >= first + Duration::days(days) {
            show_day(from.date());
        }
    }
    let p = prefs::get();
    let when = if e.start.is_some() { views::when_words(from, to, whole, p.twelve, true) } else { "a task without a day".into() };
    did(&format!("{}: {}", short(&e.title), when), d.undo);
    crate::take_keys();
}

/// A line that's a day and nothing else: "march", "2 april", "next friday".
fn date_in(t: &str) -> Option<NaiveDate> {
    let q = quick::read(t, time::local(time::now()), 60);
    (q.dated && q.event.title.is_empty()).then(|| q.event.start.map(|s| s.local().date())).flatten()
}

fn leave_find() {
    let g = m();
    if g.get_line_mode() == "find" {
        g.set_line_mode("add".into());
        g.set_line("".into());
    }
}

fn leave_line() {
    let g = m();
    let was = g.get_line_mode() == "find";
    g.set_line("".into());
    g.set_guessed(false);
    r(|q| q.ghost = None);
    if was {
        g.set_line_mode("add".into());
        later();
    }
    ghosts();
    crate::take_keys();
}

pub fn focus_line(mode: &str) {
    let g = m();
    if g.get_line_mode() != mode {
        g.set_line("".into());
        g.set_guessed(false);
        r(|q| q.ghost = None);
        ghosts();
        g.set_line_mode(mode.into());
        if mode == "find" {
            find();
        } else {
            later();
        }
    }
    g.set_focus_line(g.get_focus_line() + 1);
}

/// Found things under their days, in the order they come.
fn by_day(v: &[Slot], p: &Prefs, names: &HashMap<i64, String>) -> Vec<ListLine> {
    let today = time::today();
    let mut out = vec![];
    for (i, s) in v.iter().enumerate() {
        let d = s.days().0;
        let first = i == 0 || v[i - 1].days().0 != d;
        if first {
            out.push(ListLine {
                kind: "day".into(),
                key: ss(d.format("%Y-%m-%d").to_string()),
                number: ss(d.day().to_string()),
                label: ss(d.format("%a").to_string().to_uppercase()),
                note: ss(d.format(if d.year() == today.year() { "%b" } else { "%b %Y" }).to_string()),
                today: d == today,
                ..Default::default()
            });
        }
        let mut l = slip(s, p, names);
        l.hours = ss(match (s.whole, s.task) {
            (true, true) => String::new(),
            (true, _) => "All day".into(),
            _ => views::hours_words(s.from.time(), s.to.time(), p.twelve),
        });
        out.push(ListLine { kind: "slip".into(), only: first && v.get(i + 1).is_none_or(|n| n.days().0 != d), slip: l, ..Default::default() });
    }
    out
}

/// What's still to come, what's over, and the tasks without a day.
type Got = (Vec<Slot>, Vec<Slot>, Vec<Slip>);

/// Everything with these words, in every calendar.
pub fn look_for(t: &str) -> Got {
    let (cals, accounts) = r(|q| (q.cals.iter().filter(|k| !k.off).cloned().collect::<Vec<_>>(), q.accounts.clone()));
    let ids: Vec<i64> = cals.iter().map(|k| k.id).collect();
    let now = time::now();
    let got = store::with(|c| store::search(c, &ids, t, 200)).unwrap_or_default();
    let (mut ahead, mut past, mut open): Got = Default::default();
    for h in &got {
        let mine = cals.iter().find(|k| k.id == h.cal).map(|k| me(&accounts, k)).unwrap_or_default();
        match h.item.next(now) {
            Some(o) => {
                let v = views::slots_of(h, &cals, &mine, o.start.at() - 1, o.end.at() + 1);
                let Some(s) = v.into_iter().find(|s| s.day == o.key()) else { continue };
                if s.to >= time::local(now) || s.task && !s.done { ahead.push(s) } else { past.push(s) }
            }
            None => {
                // a task without a day
                if let Some(e) = h.item.events.first() {
                    let k = cals.iter().find(|k| k.id == h.cal);
                    open.push(Slip { id: ss(format!("{}|", h.id)), title: ss(&e.title), hours: "No day".into(), task: true, done: e.done > 0, tint: i32::from(k.map_or(1, |k| k.tint)), calendar: ss(k.map_or("", |k| k.name.as_str())), ..Default::default() });
                }
            }
        }
    }
    views::sort(&mut ahead);
    past.sort_by_key(|s| std::cmp::Reverse(s.from));
    (ahead, past, open)
}

/// What was looked for: what's still to come first.
fn find() {
    let g = m();
    let p = prefs::get();
    let t = g.get_line().trim().to_string();
    r(|q| q.find = t.clone());
    g.set_list_more(false);
    if t.is_empty() {
        g.set_list(vm(vec![]));
        g.set_list_none("Search your events and tasks".into());
        return;
    }
    let names = names();
    let (ahead, past, open) = look_for(&t);
    let mut out = vec![];
    if let Some(d) = date_in(&t) {
        out.push(ListLine { kind: "note".into(), key: "go".into(), label: ss(format!("Go to {}", views::day_words(d, true))), note: if cfg!(phone) { ss(d.format("%Y-%m-%d").to_string()) } else { "Enter".into() }, ..Default::default() });
    }
    out.extend(by_day(&ahead, &p, &names));
    if !past.is_empty() {
        out.push(ListLine { kind: "note".into(), key: "past".into(), label: "Earlier".into(), ..Default::default() });
        out.extend(by_day(&past, &p, &names));
    }
    if !open.is_empty() {
        out.push(ListLine { kind: "note".into(), key: "open".into(), label: "Tasks without a day".into(), ..Default::default() });
        out.extend(open.into_iter().map(|s| ListLine { kind: "slip".into(), slip: s, ..Default::default() }));
    }
    g.set_list_none(ss(format!("Nothing with \u{201c}{}\u{201d}", short(&t))));
    rows!(g, get_list, set_list, out);
}

// ── words and files ─────────────────────────────────────────────────────────

/// An event as somebody would write it in a message.
pub fn as_words(f: &Found) -> String {
    let e = f.event();
    let (from, to, whole) = times_of(&e);
    let p = prefs::get();
    let mut v = vec![e.title.clone()];
    if e.start.is_some() {
        v.push(views::when_words(from, to, whole, p.twelve, false));
    }
    if let Some((r, s)) = f.item.main().and_then(|m| m.rule.as_ref().zip(m.start)) {
        v.push(r.words(s.naive()));
    }
    let call = f.call();
    for x in [e.place.clone(), if call == e.place { String::new() } else { call }] {
        if !x.is_empty() {
            v.push(x);
        }
    }
    v.join("\n")
}

fn copy(key: &str) {
    if let Some(f) = found(key) {
        actions::copy(&as_words(&f));
        toast::say("Copied");
    }
}

/// The free times of some days, to be sent to somebody.
fn copy_free(first: NaiveDate, days: i64) {
    let p = prefs::get();
    let (cals, accounts) = r(|q| (q.cals.iter().filter(|k| k.shown && !k.off).cloned().collect::<Vec<_>>(), q.accounts.clone()));
    let first = first.max(time::today());
    let slots = store::with(|c| views::on_days(c, &cals, &|k| me(&accounts, k), first, days)).unwrap_or_default();
    let now = time::local(time::now());
    let mut out = vec![];
    for i in 0..days {
        let d = first + Duration::days(i);
        if days > 1 && is_rest(d) {
            continue;
        }
        let v = views::free(&slots, d, p.begin, p.till, 30, now);
        if !v.is_empty() {
            out.push(format!("{}: {}", d.format("%A %-d %B"), v.iter().map(|(a, b)| views::hours_words(a.time(), b.time(), p.twelve)).collect::<Vec<_>>().join(", ")));
        }
    }
    if out.is_empty() {
        return toast::say("No free half hour in your day then");
    }
    out.push(format!("({} time)", time::town(time::here())));
    actions::copy(&out.join("\n"));
    toast::say(if days == 1 { "Copied that day's free times" } else { "Copied your free times on these days" });
}

/// The days on the page as words.
fn copy_days() {
    let p = prefs::get();
    let (first, days, slots, view) = r(|q| (q.first, q.days, q.slots.clone(), q.view.clone()));
    let days = if view == "agenda" { days.min(14) } else { days };
    let mut out = vec![];
    for i in 0..days {
        let d = first + Duration::days(i);
        let on: Vec<String> = slots
            .iter()
            .filter(|s| s.days().0 <= d && s.days().1 >= d && !s.off())
            .map(|s| {
                let when = if s.whole || s.days().0 < d { String::new() } else { format!("{}  ", views::hours_words(s.from.time(), s.to.time(), p.twelve)) };
                let place = if s.place.is_empty() || s.place.starts_with("http") { String::new() } else { format!(", {}", s.place) };
                format!("  {when}{}{place}", title_of(s))
            })
            .collect();
        if !on.is_empty() {
            out.push(format!("{}\n{}", views::day_words(d, false), on.join("\n")));
        }
    }
    if out.is_empty() {
        return toast::say("There's nothing on these days");
    }
    actions::copy(&out.join("\n\n"));
    toast::say("Copied these days");
}

fn to_file(key: &str) {
    let Some(f) = found(key) else { return };
    let text = io::to_share(&f.item);
    files::save(format!("{}.ics", io::file_name(&f.event().title)), "Save the event", move || Ok(text.into_bytes()));
}

/// One calendar, or all of them, as a file.
pub fn export(id: Option<i64>, kind: &str) {
    let kind = kind.to_string();
    let cals: Vec<Cal> = store::with(store::calendars).unwrap_or_default().into_iter().filter(|k| id.is_none_or(|i| i == k.id) && !k.off).collect();
    let Some(first) = cals.first() else { return toast::say("There's no calendar yet") };
    let name = match (id, kind.as_str()) {
        (Some(_), _) => format!("{}.ics", io::file_name(&first.name)),
        (_, k) => format!("Calendars {}.{k}", time::today().format("%Y-%m-%d")),
    };
    files::save(name, "Save the calendars", move || {
        let c = store::open().map_err(|e| e.to_string())?;
        let all: Vec<(String, u8, Vec<super::event::Item>)> = cals.iter().map(|k| (k.name.clone(), k.tint, store::all_in(&c, k.id))).collect();
        match kind.as_str() {
            "zip" => io::to_zip(&all).map_err(|e| e.to_string()),
            "csv" => {
                let now = time::now();
                Ok(io::to_csv(&all, now - 366 * 86_400, now + 366 * 86_400).into_bytes())
            }
            _ => Ok(all.first().map(|(n, t, v)| io::to_ics(n, *t, v)).unwrap_or_default().into_bytes()),
        }
    });
}

pub fn import() {
    r(|q| q.into = String::new());
    import_into();
}

fn import_into() {
    files::pick("A calendar to import", "Calendars", &settings::FILES, bring_file);
}

/// Reads a file; what's in it is shown before anything is done with it.
pub fn bring_file(p: std::path::PathBuf) {
    pool::spawn(move || {
        let res = settings::read(&p);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || match res {
            Ok(v) => brought(name, v),
            Err(e) => toast::bad(&e),
        });
    });
}

fn brought(name: String, v: Vec<io::Found>) {
    let n: usize = v.iter().map(|f| f.items.len()).sum();
    if n == 0 {
        return toast::bad("There's nothing in that file that goes in a calendar.");
    }
    if crate::section() != "calendar" {
        nav::go("calendar");
    }
    if m().get_panel() == "edit" {
        edit::close();
    }
    let tasks: usize = v.iter().flat_map(|f| &f.items).filter(|i| i.task()).count();
    let count = |n: usize, w: &str| if n == 1 { format!("1 {w}") } else { format!("{n} {w}s") };
    let what = match (n - tasks, tasks) {
        (e, 0) => count(e, "event"),
        (0, t) => count(t, "task"),
        (e, t) => format!("{} and {}", count(e, "event"), count(t, "task")),
    };
    let g = m();
    g.set_bring_file(ss(&name));
    g.set_bring_words(ss(if v.len() > 1 { format!("{what} in {} calendars. What you have already isn't doubled.", v.len()) } else { format!("{what}. What you have already isn't doubled.") }));
    let new = if v.len() > 1 { "A new calendar for each".to_string() } else { "A new calendar".into() };
    let mut list = vec![choice("new", &new, "")];
    list.extend(cals().iter().filter(|k| k.takes(false) || k.takes(true)).map(|k| choice(&k.id.to_string(), &k.name, "")));
    r(|q| {
        q.found = v;
        if q.into.is_empty() || !list.iter().any(|c| c.key == q.into.as_str()) {
            q.into = "new".into();
        }
    });
    g.set_bring_into(vm(list));
    g.set_panel("bring".into());
    bring_to();
}

fn bring_to() {
    let g = m();
    let into = r(|q| q.into.clone());
    g.set_bring_to(ss(&into));
    let label = g.get_bring_into().iter().find(|c| c.key == into.as_str()).map(|c| c.label).unwrap_or_default();
    g.set_bring_to_words(label);
}

fn bring() {
    let (found, into) = r(|q| (std::mem::take(&mut q.found), q.into.clone()));
    if found.is_empty() {
        return;
    }
    let to: Option<i64> = into.parse().ok();
    let got = store::with(|c| io::bring_in(c, &found, to));
    close_panel();
    let Some((new, there, made)) = got.filter(|g| g.0 + g.1 > 0) else { return toast::bad("Couldn't import it.") };
    work::poke();
    changed();
    let words = match (new, there) {
        (0, _) => "Everything in it was here already".to_string(),
        (n, 0) => format!("Imported {n}"),
        (n, t) => format!("Imported {n}, and {t} were here already"),
    };
    if made.is_empty() {
        return toast::say(&words);
    }
    toast::offer(&words, "Undo", move || {
        store::with(|c| made.iter().for_each(|id| store::forget_calendar(c, *id)));
        changed();
    });
}

fn do_it(k: &str) {
    match k {
        "sync" => sync_now(),
        "free" => {
            let (first, days, view) = r(|q| (q.first, q.days, q.view.clone()));
            copy_free(first, if view == "year" || view == "agenda" { 14 } else { days });
        }
        "print" => copy_days(),
        "import" => import(),
        "export" => export(None, "zip"),
        "accounts" => nav::go("settings:calendar"),
        "aside" => {
            // the page itself decides what that means when it's narrow
            prefs::edit(|p| p.aside = !p.aside);
            m().set_aside(prefs::get().aside);
        }
        "small-back" | "small-on" => {
            let n = if k == "small-on" { 1 } else { -1 };
            r(|q| q.small = Some(time::add_months(time::month_start(q.small.unwrap_or(q.on)), n)));
            small(&prefs::get());
        }
        _ => {}
    }
}

fn sync_now() {
    if r(|q| q.accounts.is_empty() && !q.cals.iter().any(Cal::feed)) {
        return toast::say("Nothing to sync: no calendar has an account");
    }
    work::look(None, true);
}

// ── news, and the clock ─────────────────────────────────────────────────────

pub fn news(n: work::News) {
    match n {
        work::News::Changed => changed(),
        work::News::Busy(id, on) => {
            r(|q| if on { q.busy.insert(id) } else { q.busy.remove(&id) });
            state();
            rows!(m(), get_calendars, set_calendars, cal_lines());
            if crate::section() == "settings" {
                settings::shown();
            }
        }
        work::News::Accounts => changed(),
        work::News::Refused(id, why) => {
            changed();
            let title = store::with(|c| store::kept(c, id)).flatten().and_then(|k| store::item(k.id, k.rev, &k.text)).map(|i| short(&i.events[0].title)).unwrap_or_default();
            toast::offer(&format!("{title}: the server wouldn't have your change. {why}"), "Show it", move || {
                nav::go(&format!("calendar:event:{id}|"));
            });
        }
    }
}

pub fn minute() {
    clock();
    // the day turned, or what's over fades
    if r(|q| q.here) {
        later();
    } else {
        bells::later();
        later();
    }
}

// ── keys ────────────────────────────────────────────────────────────────────

/// The slips on the page in the order they're read, for the keys.
fn order() -> Vec<String> {
    let g = m();
    let v = r(|q| q.view.clone());
    if v == "agenda" || g.get_line_mode() == "find" {
        return g.get_list().iter().filter(|l| l.kind == "slip").map(|l| l.slip.id.to_string()).collect();
    }
    if g.get_panel() == "day" {
        return g.get_day_slips().iter().map(|s| s.id.to_string()).collect();
    }
    r(|q| q.slots.iter().map(Slot::key).collect())
}

fn walk(n: i64) {
    let v = order();
    if v.is_empty() {
        return;
    }
    let now = m().get_chosen().to_string();
    let i = match v.iter().position(|k| *k == now) {
        Some(i) => (i as i64 + n).clamp(0, v.len() as i64 - 1),
        None => {
            // the first that isn't over
            let t = time::local(time::now());
            r(|q| q.slots.iter().position(|s| s.to > t)).filter(|i| *i < v.len()).unwrap_or(0) as i64
        }
    };
    open(&v[i as usize]);
}

pub fn key(text: &str, shift: bool) -> bool {
    use slint::platform::Key;
    use tubcal_core::keys::is;
    let g = m();
    if !g.get_ask().is_empty() {
        if is(text, Key::Escape) {
            answered("");
        } else if let Some(c) = text.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| g.get_ask_answers().row_data(i)) {
            answered(&c.key);
        }
        return true;
    }
    if g.get_here_menu().row_count() > 0 {
        if is(text, Key::Escape) {
            g.set_here_menu(vm(vec![]));
        }
        return true;
    }
    let chosen = g.get_chosen().to_string();
    match text {
        t if is(t, Key::Escape) || is(t, Key::Backspace) => {
            if g.get_line_mode() == "find" || !g.get_line().is_empty() {
                leave_line();
            } else if g.get_panel() != "" {
                close_panel();
            } else {
                return false;
            }
        }
        t if is(t, Key::Tab) => return false,
        t if is(t, Key::LeftArrow) => step(-1),
        t if is(t, Key::RightArrow) => step(1),
        "h" => step(-1),
        "l" => step(1),
        "t" => today(),
        "d" => go("day"),
        "w" => go("week"),
        "m" => go("month"),
        "y" => go("year"),
        "a" => go("agenda"),
        "1" => go("day"),
        "7" => go("week"),
        "2" | "3" | "4" | "5" | "6" => {
            prefs::edit(|p| p.days = text.parse().unwrap_or(3));
            go("days");
        }
        "n" | "c" => focus_line("add"),
        "N" => edit::new(),
        "T" => edit::task(),
        "/" => focus_line("find"),
        "s" => do_it("aside"),
        "r" => sync_now(),
        "z" | "u" => take_back(),
        "+" | "=" => zoomed(1.0),
        "-" => zoomed(-1.0),
        "j" => walk(1),
        "k" => walk(-1),
        "e" if !chosen.is_empty() => edit::open(&chosen),
        "x" if !chosen.is_empty() => {
            if found(&chosen).is_some_and(|f| f.item.task()) {
                tick(&chosen);
            }
        }
        "o" if !chosen.is_empty() => {
            // the call, if it has one
            if let Some(u) = found(&chosen).map(|f| f.call()).filter(|u| !u.is_empty()) {
                actions::open_web(&u);
            }
        }
        "#" if !chosen.is_empty() => remove(&chosen),
        t if is(t, Key::Delete) && !chosen.is_empty() => remove(&chosen),
        t if is(t, Key::Return) && !chosen.is_empty() => {
            if g.get_panel() == "peek" { edit::open(&chosen) } else { open(&chosen) }
        }
        _ => return shift && text.is_empty(),
    }
    true
}

/// Keys with Ctrl, wherever the cursor is.
pub fn grab(text: &str, ctrl: bool) -> Option<bool> {
    if crate::section() != "calendar" {
        return None;
    }
    if m().get_panel() == "edit" {
        return edit::key(text, ctrl);
    }
    None
}

/// Esc and Back, before the window goes anywhere.
pub fn back() -> bool {
    if !m().get_ask().is_empty() {
        answered("");
        return true;
    }
    false
}

fn zoomed(by: f32) {
    let z = (prefs::get().zoom * if by > 0.0 { 1.12 } else { 1.0 / 1.12 }).clamp(26.0, 140.0);
    m().set_zoom(z);
    prefs::edit(|p| p.zoom = z);
}

// ── the beginning ───────────────────────────────────────────────────────────

pub fn wire() {
    let g = m();
    g.on_go(|v| go(&v));
    g.on_step(step);
    g.on_today(today);
    g.on_open_day(|k| _ = day(&k).map(open_day));
    g.on_show_day(|k| {
        if let Some(d) = day(&k) {
            if r(|q| q.view == "year") { open_day(d) } else { show_day(d) }
        }
    });
    g.on_list_day(|k| _ = day(&k).map(list_day));
    g.on_open_month(|k| {
        if let Some(d) = day(&k) {
            r(|q| q.on = d);
            go("month");
        }
    });
    g.on_wheel(wheel);
    g.on_zoomed(zoomed);
    g.on_room(|n| {
        let n = n.clamp(0, 60) as usize;
        if r(|q| std::mem::replace(&mut q.lines, n)) != n {
            later();
        }
    });
    g.on_more(|| {
        r(|q| q.list += LIST);
        later();
    });
    g.on_take(|id, part, x, y| take(&id, &part, x, y));
    g.on_pull(pull);
    g.on_let_go(let_go);
    g.on_twice(|x, y| edit::on_day(at(x, y).0.date(), false));
    g.on_menu_at(|id, x, y, px, py| menu_at(&id, x, y, px, py));
    g.on_menu_picked(|k| menu_picked(&k));
    g.on_menu_close(|| m().set_here_menu(vm(vec![])));
    g.on_typed(|t| typed(&t));
    g.on_enter(enter);
    g.on_mode(|k| focus_line(&k));
    g.on_leave_line(leave_line);
    g.on_open(|k| open(&k));
    g.on_edit(|k| edit::open(&k));
    g.on_remove(|k| remove(&k));
    g.on_tick(|k| tick(&k));
    g.on_answer(|k, n| answer(&k, n));
    g.on_copy(|k| copy(&k));
    g.on_again(|k| edit::again(&k));
    g.on_to_file(|k| to_file(&k));
    g.on_try_again(|k| {
        if let Some(f) = found(&k) {
            store::with(|c| store::change(c, f.kept.id, &f.item));
            work::poke();
            toast::say("Trying again");
            changed();
        }
    });
    g.on_drop_mine(|k| {
        if let Some((id, _)) = deeds::split(&k) {
            store::with(|c| store::give_up(c, id));
            changed();
        }
    });
    g.on_web(|u| actions::open_web(&u));
    g.on_map(|p| {
        if let Ok(u) = url::Url::parse_with_params("https://www.openstreetmap.org/search", [("query", p.as_str())]) {
            actions::open_web(u.as_str());
        }
    });
    g.on_close_panel(close_panel);
    g.on_add_task(|t| {
        let text = format!("task {t}");
        let q = quick_of(&text);
        let mut e = q.event.clone();
        if e.title.is_empty() {
            e.title = t.to_string();
        }
        let cal = calendar_for(&q);
        if let Some(d) = store::with(|c| deeds::add(c, cal, &e)) {
            // the day it was heard to be for
            let when = e.start.map(|_| times_of(&e)).map(|(from, to, whole)| format!(", {}", lower_near(&views::when_words(from, to, whole, prefs::get().twelve, true))));
            did(&format!("Task: {}{}", short(&e.title), when.unwrap_or_default()), d.undo);
        }
    });
    g.on_add_on_day(|| edit::on_day(r(|q| q.day), false));
    g.on_toggle_done(|| {
        prefs::edit(|p| p.tasks_done = !p.tasks_done);
        later();
    });
    g.on_show_calendar(|id, on| {
        store::with(|c| store::show_calendar(c, i64::from(id), on));
        r(|q| q.before_only = None);
        changed();
    });
    g.on_only(|id| only(i64::from(id)));
    g.on_calendar(|id| about(i64::from(id)));
    g.on_new_calendar(new_calendar);
    g.on_look(sync_now);
    g.on_do(|k| do_it(&k));
    g.on_tint(|n| edit_calendar(r(|q| q.about), |k| k.tint = n as u8));
    g.on_rename(|t| {
        let t = t.trim().to_string();
        if !t.is_empty() {
            edit_calendar(r(|q| q.about), |k| k.name = t);
        }
    });
    g.on_set_about(|k, v| set_about(&k, &v));
    g.on_forget_calendar(forget_calendar);
    g.on_bring_pick(|k| {
        r(|q| q.into = k.to_string());
        bring_to();
    });
    g.on_bring(bring);
    g.on_answered(|k| answered(&k));
    g.on_bell(|i, k| bells::pressed(i as usize, &k));
    g.on_month_at(|k, n| {
        let d = day(&k).unwrap_or_else(time::today);
        let p = prefs::get();
        small_month(time::add_months(time::month_start(d), n), &[], (d, d), &p)
    });
}

/// For the tests of the window, and for looking at the pages: `calendar …`.
pub fn drive(cmd: &str, arg: &str) -> bool {
    match cmd {
        "view" => go(arg),
        "on" => _ = day(arg).map(show_day),
        "add" | "find" => {
            focus_line(cmd);
            m().set_line(ss(arg));
            typed(arg);
        }
        "enter" => enter(arg == "more"),
        "open" => {
            let k = r(|q| q.slots.iter().find(|s| s.title.to_lowercase().contains(&arg.to_lowercase())).map(Slot::key));
            _ = k.map(|k| open(&k));
        }
        "edit" => edit::open(&m().get_chosen()),
        "new" => edit::new(),
        "task" => edit::task(),
        "about" => {
            let k = r(|q| q.cals.iter().find(|k| k.name.contains(arg)).map(|k| k.id));
            _ = k.map(about);
        }
        "import" => bring_file(arg.into()),
        "bring" => bring(),
        "export" => {
            // where it's put is asked for in a window that can't be driven
            let (kind, to) = arg.split_once(' ').unwrap_or(("ics", arg));
            let all: Vec<_> = store::with(|c| store::calendars(c).iter().map(|k| (k.name.clone(), k.tint, store::all_in(c, k.id))).collect()).unwrap_or_default();
            let b = match kind {
                "zip" => io::to_zip(&all).unwrap_or_default(),
                "csv" => io::to_csv(&all, 0, i64::MAX / 4).into_bytes(),
                _ => all.first().map(|(n, t, v)| io::to_ics(n, *t, v)).unwrap_or_default().into_bytes(),
            };
            let _ = std::fs::write(to, b);
        }
        "answer" => answered(arg),
        "undo" => take_back(),
        "ring" => bells::pose(),
        "state" => {
            let (view, first, days, n, chosen) = r(|q| (q.view.clone(), q.first, q.days, q.slots.len(), m().get_chosen()));
            eprintln!("calendar: {view} {first} +{days}, {n} things, chosen {chosen:?}, panel {:?}, busy {:?}", m().get_panel(), m().get_busy());
            r(|q| q.slots.iter().take(40).for_each(|s| eprintln!("  {} {} – {} {}", s.key(), s.from, s.to, s.title)));
        }
        _ => return false,
    }
    true
}


//! Where everything goes on the pages: the hours of a day or a week, the weeks of a
//! month, the months of a year, a list of days. Only places are worked out here, in
//! shares of what the page has; the page draws them.

use super::event::{Answer, State};
use super::store::{self, Cal, Here};
use super::time::{self, When};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use rusqlite::Connection;

/// One time that something is on, with what a page says of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub item: i64,
    pub cal: i64,
    /// Which day of a repeating one (`event::key`).
    pub day: String,
    pub tint: u8,
    pub title: String,
    pub place: String,
    pub start: When,
    pub end: When,
    /// On the clock here.
    pub from: NaiveDateTime,
    pub to: NaiveDateTime,
    pub whole: bool,
    pub task: bool,
    pub done: bool,
    pub free: bool,
    pub state: State,
    /// What you said, if you were asked.
    pub answer: Option<Answer>,
    pub repeats: bool,
    pub call: String,
    pub trouble: bool,
    pub fixed: bool,
}

impl Slot {
    /// "12|20260301": the item, and which of its days.
    pub fn key(&self) -> String {
        format!("{}|{}", self.item, self.day)
    }
    /// It takes no time of yours: called off, or you're not going.
    pub fn off(&self) -> bool {
        self.state == State::Off || self.answer == Some(Answer::No)
    }
    /// Not settled: by who asks, or by you.
    pub fn open(&self) -> bool {
        !self.off() && (self.state == State::Maybe || matches!(self.answer, Some(Answer::Waiting | Answer::Maybe)))
    }
    /// It fills the time it's on, as far as others are concerned.
    pub fn busy(&self) -> bool {
        !self.task && !self.free && !self.off() && self.to > self.from
    }
    /// The first and the last day it's on.
    pub fn days(&self) -> (NaiveDate, NaiveDate) {
        let a = self.from.date();
        (a, super::event::last_day(self.from, self.to).max(a))
    }
    /// Drawn as a bar over its days, not at its hours.
    pub fn band(&self) -> bool {
        self.whole || self.to - self.from >= Duration::hours(24)
    }
}

pub fn slots_of(h: &Here, cals: &[Cal], mine: &[String], from: i64, to: i64) -> Vec<Slot> {
    let k = cals.iter().find(|k| k.id == h.cal);
    let repeats = h.item.repeats();
    h.item
        .occs(from, to)
        .into_iter()
        .map(|o| {
            let e = &h.item.events[o.which];
            Slot {
                item: h.id,
                cal: h.cal,
                day: o.key(),
                tint: if e.tint > 0 { e.tint } else { k.map_or(1, |k| k.tint) },
                title: e.title.clone(),
                place: e.place.clone(),
                start: o.start,
                end: if e.task { o.start } else { o.end },
                from: o.start.local(),
                to: if e.task { o.start.local() } else { o.end.local() },
                whole: o.start.is_day(),
                task: e.task,
                done: e.done > 0,
                free: e.free,
                state: e.state,
                answer: store::my_answer(e, mine),
                repeats,
                call: e.call(Some(h.item.comp(o.which))),
                trouble: h.error,
                fixed: k.is_some_and(|k| k.fixed),
            }
        })
        .collect()
}

/// Everything on those days, in the order it's read: whole days first, then by the hour.
pub fn on_days(c: &Connection, cals: &[Cal], mine: &dyn Fn(&Cal) -> Vec<String>, first: NaiveDate, days: i64) -> Vec<Slot> {
    let ids: Vec<i64> = cals.iter().map(|k| k.id).collect();
    let (from, to) = (time::day_start(first), time::day_start(first + Duration::days(days)));
    let me: std::collections::HashMap<i64, Vec<String>> = cals.iter().map(|k| (k.id, mine(k))).collect();
    let none = Vec::new();
    // a whole day is on at midnight wherever you are, so a day's room on both sides
    let mut out: Vec<Slot> = store::between(c, &ids, from - 86_400, to + 86_400)
        .iter()
        .flat_map(|h| slots_of(h, cals, me.get(&h.cal).unwrap_or(&none), from, to))
        .collect();
    sort(&mut out);
    out
}

pub fn sort(v: &mut [Slot]) {
    v.sort_by(|a, b| (a.from.date(), !a.whole, a.from, b.to, &a.title, a.item).cmp(&(b.from.date(), !b.whole, b.from, a.to, &b.title, b.item)));
}

// ── a day's hours ───────────────────────────────────────────────────────────

/// Things side by side that are on at once. Each gets its left side and its width, as
/// shares of the day's. `least`: how long the shortest is drawn, in hours.
pub fn beside(times: &[(f32, f32)], least: f32) -> Vec<(f32, f32)> {
    let mut order: Vec<usize> = (0..times.len()).collect();
    let end = |i: usize| times[i].1.max(times[i].0 + least);
    order.sort_by(|a, b| times[*a].0.total_cmp(&times[*b].0).then(end(*b).total_cmp(&end(*a))).then(a.cmp(b)));
    let mut out = vec![(0.0, 1.0); times.len()];
    let mut at = 0;
    while at < order.len() {
        // everything that hangs together
        let mut until = end(order[at]);
        let mut n = at + 1;
        while n < order.len() && times[order[n]].0 < until - 0.001 {
            until = until.max(end(order[n]));
            n += 1;
        }
        let group = &order[at..n];
        let mut lanes: Vec<Vec<usize>> = Vec::new();
        for i in group {
            match lanes.iter_mut().find(|l| l.iter().all(|j| end(*j) <= times[*i].0 + 0.001)) {
                Some(l) => l.push(*i),
                None => lanes.push(vec![*i]),
            }
        }
        let w = 1.0 / lanes.len() as f32;
        for (l, lane) in lanes.iter().enumerate() {
            for i in lane {
                // as wide as what's to the right leaves it
                let more = lanes[l + 1..].iter().take_while(|o| o.iter().all(|j| end(*j) <= times[*i].0 + 0.001 || times[*j].0 >= end(*i) - 0.001)).count();
                out[*i] = (l as f32 * w, w * (1 + more) as f32);
            }
        }
        at = n;
    }
    out
}

/// A piece of something in one day's hours.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub slot: usize,
    pub day: usize,
    pub x: f32,
    pub w: f32,
    /// How much of its width nothing covers where its name is.
    pub clear: f32,
    /// From when, and for how long, in hours.
    pub from: f32,
    pub long: f32,
    /// It began on the day before, or goes on into the next.
    pub begun: bool,
    pub goes_on: bool,
}

fn hour(t: NaiveTime) -> f32 {
    t.num_seconds_from_midnight() as f32 / 3600.0
}

pub fn hours(slots: &[Slot], first: NaiveDate, days: usize, least: f32) -> Vec<Piece> {
    let mut out = Vec::new();
    for day in 0..days {
        let d = first + Duration::days(day as i64);
        let (a, b) = (d.and_time(NaiveTime::MIN), (d + Duration::days(1)).and_time(NaiveTime::MIN));
        let here: Vec<(usize, f32, f32, bool, bool)> = slots
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.band() && s.from < b && (s.to > a || s.from >= a))
            .map(|(i, s)| {
                let from = if s.from < a { 0.0 } else { hour(s.from.time()) };
                let to = if s.to >= b { 24.0 } else { hour(s.to.time()) };
                // what's drawn longer than it is doesn't leave the day
                (i, from.min(24.0 - least), to, s.from < a, s.to > b)
            })
            .collect();
        // what's called off lies under the others and takes no room from them
        let (off, on): (Vec<_>, Vec<_>) = here.into_iter().partition(|h| slots[h.0].off());
        let at = beside(&on.iter().map(|h| (h.1, h.2)).collect::<Vec<_>>(), least);
        let whole = off.iter().map(|_| (0.0, 1.0, 1.0));
        let on_top = over(&on.iter().map(|h| (h.1, h.2.max(h.1 + least))).collect::<Vec<_>>(), &at);
        let mut v: Vec<Piece> = off.iter().chain(&on).zip(whole.chain(on_top)).map(|(h, (x, w, clear))| Piece { slot: h.0, day, x, w, clear, from: h.1, long: (h.2 - h.1).max(least), begun: h.3, goes_on: h.4 }).collect();
        v[off.len()..].sort_by(|a, b| a.x.total_cmp(&b.x).then(a.from.total_cmp(&b.from)));
        out.append(&mut v);
    }
    out
}

/// A half or a third of a day is narrow for a name: each goes on under the one to its
/// right, which lies over it. Gives the left side, the width, and what's left of that
/// for the name.
fn over(times: &[(f32, f32)], at: &[(f32, f32)]) -> Vec<(f32, f32, f32)> {
    (0..times.len())
        .map(|i| {
            let (x, w) = at[i];
            let wide = (w * 1.6).min(1.0 - x).max(w);
            // the name stands in the first half hour or so
            let clear = (0..times.len()).filter(|j| at[*j].0 > x + 0.001 && times[*j].0 < times[i].0 + 0.7 && times[*j].1 > times[i].0).map(|j| at[j].0 - x).fold(wide, f32::min);
            (x, wide, clear)
        })
        .collect()
}

/// A bar over some days: its line, and the days it's drawn over.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub slot: usize,
    pub line: usize,
    pub from: usize,
    pub days: usize,
    pub begun: bool,
    pub goes_on: bool,
}

/// The bars over a row of days, each on the first line that's free. Those that `take`
/// says are drawn as bars; long ones come first, so that they hold their line.
pub fn bars(slots: &[Slot], first: NaiveDate, days: usize, take: impl Fn(&Slot) -> bool) -> Vec<Bar> {
    let last = first + Duration::days(days as i64 - 1);
    let mut v: Vec<Bar> = slots
        .iter()
        .enumerate()
        .filter(|(_, s)| take(s))
        .filter_map(|(slot, s)| {
            let (a, b) = s.days();
            (a <= last && b >= first).then(|| {
                let from = (a.max(first) - first).num_days() as usize;
                let to = (b.min(last) - first).num_days() as usize;
                Bar { slot, line: 0, from, days: to - from + 1, begun: a < first, goes_on: b > last }
            })
        })
        .collect();
    v.sort_by_key(|b| (b.from, usize::MAX - b.days, slots[b.slot].task, b.slot));
    let mut full: Vec<Vec<bool>> = Vec::new();
    for b in &mut v {
        let span = b.from..b.from + b.days;
        let line = full.iter().position(|l| !l[span.clone()].iter().any(|x| *x)).unwrap_or_else(|| {
            full.push(vec![false; days]);
            full.len() - 1
        });
        full[line][span].fill(true);
        b.line = line;
    }
    v
}

// ── a month's weeks ─────────────────────────────────────────────────────────

/// A week of a month: bars over the days and lines within them, as far as there's
/// room, and how many more each day has.
pub fn week(slots: &[Slot], first: NaiveDate, days: usize, room: usize) -> (Vec<Bar>, Vec<usize>) {
    let mut all = bars(slots, first, days, |s| s.band() || s.days().0 != s.days().1);
    let mut full: Vec<Vec<bool>> = vec![vec![false; days]; all.iter().map(|b| b.line + 1).max().unwrap_or(0)];
    for b in &all {
        full[b.line][b.from..b.from + b.days].fill(true);
    }
    // what's within one day, in its order, in the gaps
    for (slot, s) in slots.iter().enumerate() {
        let (a, b) = s.days();
        if s.band() || a != b || a < first || a >= first + Duration::days(days as i64) {
            continue;
        }
        let day = (a - first).num_days() as usize;
        let line = full.iter().position(|l| !l[day]).unwrap_or_else(|| {
            full.push(vec![false; days]);
            full.len() - 1
        });
        full[line][day] = true;
        all.push(Bar { slot, line, from: day, days: 1, begun: false, goes_on: false });
    }
    // a day with too many gives its last line to "2 more"
    let count: Vec<usize> = (0..days).map(|d| full.iter().filter(|l| l[d]).count()).collect();
    let lowest: Vec<usize> = (0..days).map(|d| full.iter().rposition(|l| l[d]).map_or(0, |l| l + 1)).collect();
    let mut more = vec![0; days];
    let crowded: Vec<bool> = (0..days).map(|d| lowest[d] > room || count[d] > room).collect();
    all.retain(|b| {
        let most = if (b.from..b.from + b.days).any(|d| crowded[d]) { room.saturating_sub(1) } else { room };
        let fits = b.line < most;
        if !fits {
            for m in &mut more[b.from..b.from + b.days] {
                *m += 1;
            }
        }
        fits
    });
    (all, more)
}

/// The first day shown for a month, and how many weeks it takes.
pub fn month_weeks(on: NaiveDate, first_day: u32) -> (NaiveDate, usize) {
    let a = time::week_start(time::month_start(on), first_day);
    let last = time::month_end(on);
    (a, ((last - a).num_days() / 7 + 1) as usize)
}

/// The number of a week, as most of the world counts them.
pub fn week_number(first: NaiveDate, first_day: u32) -> u32 {
    // the week that Thursday is in
    (first + Duration::days(i64::from((3 + 7 - first_day % 7) % 7))).iso_week().week()
}

// ── free time ───────────────────────────────────────────────────────────────

/// What's free on a day between two hours, at least `least` minutes long. What's
/// already past is left out.
pub fn free(slots: &[Slot], d: NaiveDate, from: u32, to: u32, least: i64, now: NaiveDateTime) -> Vec<(NaiveDateTime, NaiveDateTime)> {
    let at = |h: u32| d.and_time(NaiveTime::MIN) + Duration::hours(i64::from(h));
    let (mut a, end) = (at(from), at(to));
    if now > a {
        // on from the next quarter
        let m = i64::from(now.minute() % 15);
        a = now - Duration::seconds(i64::from(now.second())) + Duration::minutes(if m == 0 { 0 } else { 15 - m });
    }
    let mut busy: Vec<(NaiveDateTime, NaiveDateTime)> = slots.iter().filter(|s| s.busy() && s.from < end && s.to > a).map(|s| (s.from, s.to)).collect();
    busy.sort_unstable();
    let mut out = Vec::new();
    for (f, t) in busy.into_iter().chain([(end, end)]) {
        if (f.min(end) - a).num_minutes() >= least {
            out.push((a, f.min(end)));
        }
        a = a.max(t);
    }
    out
}

/// What else is on while something is, that takes your time.
pub fn clashes<'a>(slots: &'a [Slot], but: &str, from: NaiveDateTime, to: NaiveDateTime) -> Vec<&'a Slot> {
    slots.iter().filter(|s| s.busy() && !s.whole && s.from < to && s.to > from && s.key().split('|').next() != but.split('|').next()).collect()
}

// ── in words ────────────────────────────────────────────────────────────────

/// "Today", "Tomorrow", "Friday", "Friday 3 April", with the year when it's another.
pub fn day_words(d: NaiveDate, near: bool) -> String {
    let today = time::today();
    let n = (d - today).num_days();
    match n {
        0 if near => "Today".into(),
        1 if near => "Tomorrow".into(),
        -1 if near => "Yesterday".into(),
        _ if d.year() == today.year() || n.abs() < 60 => d.format("%A %-d %B").to_string(),
        _ => d.format("%A %-d %B %Y").to_string(),
    }
}

pub fn short_day(d: NaiveDate) -> String {
    if d.year() == time::today().year() { d.format("%a %-d %b").to_string() } else { d.format("%a %-d %b %Y").to_string() }
}

/// "9:00 – 10:30", "9 – 10:30 am".
pub fn hours_words(from: NaiveTime, to: NaiveTime, twelve: bool) -> String {
    let (a, b) = (time::hour_words(from, twelve), time::hour_words(to, twelve));
    if from == to {
        return a;
    }
    // the half of the day once
    match (a.rsplit_once(' '), b.rsplit_once(' ')) {
        (Some((x, p)), Some((_, q))) if p == q => format!("{x} – {b}"),
        _ => format!("{a} – {b}"),
    }
}

/// When it is, in full: "Tuesday 3 March, 15:00 – 16:00", "3 – 5 April".
pub fn when_words(from: NaiveDateTime, to: NaiveDateTime, whole: bool, twelve: bool, near: bool) -> String {
    let last = super::event::last_day(from, to).max(from.date());
    if last == from.date() {
        let d = day_words(from.date(), near);
        return if whole { d } else { format!("{d}, {}", hours_words(from.time(), to.time(), twelve)) };
    }
    let (a, b) = (from.date(), last);
    if whole {
        let same = a.month() == b.month() && a.year() == b.year();
        let left = if same { a.format("%a %-d").to_string() } else { a.format("%a %-d %B").to_string() };
        let year = if b.year() == time::today().year() && a.year() == b.year() { String::new() } else { format!(" {}", b.year()) };
        return format!("{left} – {}{year}", b.format("%a %-d %B"));
    }
    // over midnight
    format!("{}, {} – {}, {}", short_day(a), time::hour_words(from.time(), twelve), short_day(to.date()), time::hour_words(to.time(), twelve))
}

#[cfg(test)]
#[path = "views_tests.rs"]
mod tests;

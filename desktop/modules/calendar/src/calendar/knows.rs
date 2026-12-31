//! What the Calendar can tell somebody who asks: what's on, when you're free, and all
//! there is about one thing. What's to be done to it is in errands.rs.

use super::deeds;
use super::event::{self, Answer, Event};
use super::rule;
use super::store::{self, Account, Cal, Here};
use super::time;
use super::views::{self, Slot};
use super::{edit, errands, post, prefs, remind, room, spans};
use crate::ask::{self, Ask, Day, Days, Done, Errand, Found, List, Page, Plan, Planner, Source, Whole, around, fit, short};
use crate::nav;
use chrono::{Duration, NaiveDate, NaiveDateTime};
use rusqlite::Connection;

pub struct Knows;

const TASKS: List = List { key: "tasks", name: "their open tasks", also: "to-do list, todo list, to do list, task list, tasks, open tasks, to-dos, todos, things to do, reminders" };

const INVITES: List = List { key: "invitations", name: "invitations they haven't answered", also: "invitations, invites, unanswered invitations, open invitations" };

/// So many are told at once; the rest is asked for.
const MOST: usize = 60;

/// The calendars as they are now: a question may come before the room was ever open.
pub(super) fn all(c: &Connection) -> (Vec<Cal>, Vec<Account>) {
    (store::calendars(c).into_iter().filter(|k| !k.off).collect(), store::accounts(c))
}

/// "tomorrow", "in 5 days", "3 days ago"; nothing for what's far off.
pub(super) fn near(d: NaiveDate) -> String {
    match (d - time::today()).num_days() {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        n @ 2..=60 => format!("in {n} days"),
        n @ -60..=-2 => format!("{} days ago", -n),
        _ => String::new(),
    }
}

/// "Friday 1 January 2027 (tomorrow)".
fn day_name(d: NaiveDate) -> String {
    let n = near(d);
    let s = d.format("%A %-d %B %Y").to_string();
    if n.is_empty() { s } else { format!("{s} ({n})") }
}

/// Whole and with the year, so nothing's left to be guessed.
pub(super) fn told_when(from: NaiveDateTime, to: NaiveDateTime, whole: bool) -> String {
    let last = event::last_day(from, to).max(from.date());
    let hours = || views::hours_words(from.time(), to.time(), prefs::get().twelve);
    match (whole, last == from.date()) {
        (true, true) => format!("{}, all day", day_name(from.date())),
        (true, false) => format!("{} to {}", day_name(from.date()), day_name(last)),
        (false, true) => format!("{}, {}", day_name(from.date()), hours()),
        (false, false) => format!("{}, {} to {}, {}", day_name(from.date()), time::hour_words(from.time(), prefs::get().twelve), day_name(to.date()), time::hour_words(to.time(), prefs::get().twelve)),
    }
}

/// What there is to say of it besides when: where, with whom, and how it stands.
fn beside(s: &Slot, e: Option<&Event>, cals: &[Cal]) -> String {
    let mut v = vec![];
    if !s.place.is_empty() {
        let at = s.place.strip_prefix("At ").or_else(|| s.place.strip_prefix("at ")).unwrap_or(&s.place);
        v.push(if s.place.starts_with("http") { "a call online".into() } else { format!("at {at}") });
    } else if !s.call.is_empty() {
        v.push("a call online".into());
    }
    if let Some(e) = e {
        if !e.guests.is_empty() {
            v.push(format!("with {}", rule::and(&e.guests.iter().take(6).map(|g| g.shown()).collect::<Vec<_>>())));
        }
        if let Some(r) = e.rule.as_ref().zip(e.start) {
            v.push(rule_words(r.0, r.1.naive()));
        } else if s.repeats {
            v.push("repeats".into());
        }
    }
    if s.task {
        v.push(if s.done { "done".into() } else { "not done yet".into() });
    }
    match (s.state, s.answer) {
        (event::State::Off, _) => v.push("CANCELLED".into()),
        (_, Some(Answer::No)) => v.push("they said they're not going".into()),
        (_, Some(Answer::Waiting)) => v.push("an invitation they haven't answered".into()),
        (event::State::Maybe, _) | (_, Some(Answer::Maybe)) => v.push("not certain".into()),
        _ => {}
    }
    if let Some(k) = cals.iter().find(|k| k.id == s.cal) {
        v.push(format!("calendar {}", k.name));
    }
    v.join(", ")
}

pub(super) fn rule_words(r: &rule::Rule, start: NaiveDateTime) -> String {
    let w = r.words(start);
    let mut c = w.chars();
    c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// One as it's told in a list of days: its hours come first.
fn in_day(s: &Slot, d: NaiveDate, cals: &[Cal]) -> Found {
    let twelve = prefs::get().twelve;
    let (a, b) = s.days();
    let hours = match () {
        () if s.task && s.whole => "task for this day".to_string(),
        () if s.task => format!("task, due {}", time::hour_words(s.from.time(), twelve)),
        () if s.whole && a == b => "all day".into(),
        () if s.whole => format!("day {} of {}", (d - a).num_days() + 1, (b - a).num_days() + 1),
        () if a == b => views::hours_words(s.from.time(), s.to.time(), twelve),
        () if d == a => format!("from {}", time::hour_words(s.from.time(), twelve)),
        () if d == s.to.date() => format!("until {}", time::hour_words(s.to.time(), twelve)),
        () => "all day".into(),
    };
    let now = time::local(time::now());
    let stands = match () {
        () if s.whole || s.task || d != now.date() => "",
        () if s.to <= now => "OVER already",
        () if s.from <= now => "on right now",
        () => "",
    };
    Found { words: join(&join(&hours, stands), &beside(s, None, cals)), ..found(s, 1.0) }
}

fn join(a: &str, b: &str) -> String {
    [a, b].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

fn found(s: &Slot, score: f32) -> Found {
    Found { id: s.key(), title: short(room::title_of(s), 120), at: if s.whole { 0 } else { s.start.at() }, score, ..Default::default() }
}

/// One by itself, with its day.
fn alone(s: &Slot, e: Option<&Event>, cals: &[Cal], score: f32) -> Found {
    let when = if s.task { format!("due {}", told_when(s.from, s.to, s.whole)) } else { told_when(s.from, s.to, s.whole) };
    let when = if !s.task && s.to <= time::local(time::now()) { format!("{when}, OVER already") } else { when };
    Found { words: join(&when, &beside(s, e, cals)), at: 0, ..found(s, score) }
}

fn undated(h: &Here, cals: &[Cal], score: f32) -> Found {
    let e = &h.item.events[0];
    let k = cals.iter().find(|k| k.id == h.cal).map(|k| format!("calendar {}", k.name)).unwrap_or_default();
    let how = if e.done > 0 { "a task without a day, done" } else { "a task without a day, not done yet" };
    Found { id: format!("{}|", h.id), title: short(if e.title.trim().is_empty() { "Task" } else { &e.title }, 120), words: join(how, &k), score, ..Default::default() }
}

/// The time it's on next, or was last.
fn next(h: &Here, cals: &[Cal], accounts: &[Account], now: i64) -> Option<Slot> {
    let mine = cals.iter().find(|k| k.id == h.cal).map(|k| room::me(accounts, k)).unwrap_or_default();
    let o = h.item.next(now)?;
    views::slots_of(h, cals, &mine, o.start.at() - 1, o.end.at() + 1).into_iter().find(|s| s.day == o.key())
}

fn event_of<'a>(h: &'a Here, s: &Slot) -> Option<&'a Event> {
    h.item.occ(&s.day).map(|o| &h.item.events[o.which])
}

/// By words: what's called so first, what's to come before what's over, the nearest first.
fn search(c: &Connection, ask: &Ask) -> Vec<Found> {
    let (cals, accounts) = all(c);
    let ids: Vec<i64> = cals.iter().map(|k| k.id).collect();
    let now = time::now();
    let stems: Vec<&str> = ask.words.iter().map(|w| ask::stem(w)).collect();
    let mut got = store::search(c, &ids, &stems.join(" "), 80);
    if got.len() < ask.most {
        for w in &stems {
            for h in store::search(c, &ids, w, 40) {
                if !got.iter().any(|g| g.id == h.id) {
                    got.push(h);
                }
            }
        }
    }
    let mut out: Vec<(f32, bool, i64, Found)> = vec![];
    for h in &got {
        let slot = next(h, &cals, &accounts, now);
        let e = slot.as_ref().and_then(|s| event_of(h, s)).unwrap_or(&h.item.events[0]);
        let who = e.guests.iter().chain(&e.host).map(|g| format!("{} {}", g.name, g.email)).collect::<Vec<_>>().join(" ");
        let notes = event::plain(&e.notes);
        let score = fit(&ask.words, &e.title, &format!("{} {who}", e.place), &notes);
        if score <= 0.0 {
            continue;
        }
        let mut f = match &slot {
            Some(s) => alone(s, Some(e), &cals, score),
            None => undated(h, &cals, score),
        };
        let at = slot.as_ref().map_or(i64::MAX, |s| s.start.at());
        if ask.since > 0 && at < ask.since {
            continue;
        }
        if !notes.trim().is_empty() {
            f.words = format!("{}. Notes: {}", f.words, around(&ask.words, &notes, 160));
        }
        let over = slot.as_ref().is_some_and(|s| if s.task { s.done } else { s.end.at() < now });
        out.push((score, over, if over { -at } else { at }, f));
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    out.truncate(ask.most);
    out.into_iter().map(|x| x.3).collect()
}

/// The open tasks: what's late first, then by the day, then those without one.
fn tasks(c: &Connection) -> Vec<(Option<Slot>, Found)> {
    let (cals, accounts) = all(c);
    let ids: Vec<i64> = cals.iter().map(|k| k.id).collect();
    let now = time::now();
    let mut v: Vec<(Option<Slot>, Found)> = store::tasks(c, &ids)
        .iter()
        .filter_map(|h| match next(h, &cals, &accounts, now) {
            Some(s) if s.done => None,
            Some(s) => {
                let f = alone(&s, event_of(h, &s), &cals, 1.0);
                Some((Some(s), f))
            }
            None => (h.item.events[0].done == 0).then(|| (None, undated(h, &cals, 1.0))),
        })
        .collect();
    v.sort_by_key(|(s, _)| s.as_ref().map_or(i64::MAX, |s| s.start.at()));
    v
}

/// Invitations to what's still to come, that weren't answered.
fn invites(c: &Connection) -> Vec<Found> {
    let (cals, accounts) = all(c);
    let slots = views::on_days(c, &cals, &|k| room::me(&accounts, k), time::today(), 400);
    let mut v: Vec<Found> = vec![];
    for s in slots.iter().filter(|s| s.answer == Some(Answer::Waiting) && !s.off()) {
        // of a series the next
        if !v.iter().any(|f| f.id.split('|').next() == s.key().split('|').next()) {
            v.push(alone(s, None, &cals, 1.0));
        }
    }
    v
}

fn lasting(mins: i64) -> String {
    let n = |n: i64, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    match (mins / 60, mins % 60) {
        (0, m) => n(m, "minute"),
        (h, 0) => n(h, "hour"),
        (h, m) => format!("{} {}", n(h, "hour"), n(m, "minute")),
    }
}

fn late(s: &Slot) -> bool {
    s.task && !s.done && s.from.date() < time::today()
}

/// What's next: the coming week, with the tasks for it and those that are late.
fn coming(c: &Connection, most: usize) -> Vec<Found> {
    let (cals, accounts) = all(c);
    let cals: Vec<Cal> = cals.into_iter().filter(|k| k.shown).collect();
    let now = time::local(time::now());
    let slots = views::on_days(c, &cals, &|k| room::me(&accounts, k), time::today(), 7);
    let mut out: Vec<Found> = tasks(c).into_iter().filter(|(s, _)| s.as_ref().is_some_and(late)).map(|(_, f)| Found { note: "late".into(), ..f }).take(most / 3).collect();
    let open = slots.iter().filter(|s| !s.off() && if s.task { !s.done } else { s.to > now });
    out.extend(open.map(|s| alone(s, None, &cals, 1.0)));
    out.truncate(most);
    out
}

/// "Monday and Tuesday": each of them by itself, when each is a day.
fn days_of(c: &Connection, when: &str) -> Days {
    let text = when.replace(" or ", " and ").replace(", ", " and ");
    let parts: Vec<&str> = text.split(" and ").map(str::trim).filter(|p| !p.is_empty()).collect();
    let now = time::local(time::now());
    let range = when.to_lowercase().contains("between");
    if !range && (2..=5).contains(&parts.len()) && parts.iter().all(|p| super::quick::read(p, now, 60).day) {
        let mut out = Days::default();
        let mut before: Option<NaiveDate> = None;
        for p in parts {
            // "wednesday and thursday" are next to each other, whatever today is
            let q = super::quick::read(p, now, 60);
            let on = q.event.start.map(|s| s.local().date());
            let later = on.zip(before).filter(|(on, b)| on < b && !q.hour && spans::by_weekday(p, *b, *b).is_some()).map(|(on, _)| (on + Duration::days(7)).to_string());
            before = later.as_ref().map_or(on, |_| on.map(|d| d + Duration::days(7)));
            let d = days(c, later.as_deref().unwrap_or(p));
            out.text = join_lines(&out.text, &d.text);
            for d in d.days {
                if !out.days.iter().any(|x| x.name == d.name) {
                    out.days.push(d);
                }
            }
        }
        return out;
    }
    days(c, when)
}

fn join_lines(a: &str, b: &str) -> String {
    if b.is_empty() || a.contains(b) { a.into() } else { [a, b].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n") }
}

/// What's on in the days some words are about.
fn days(c: &Connection, when: &str) -> Days {
    let p = prefs::get();
    let now = time::local(time::now());
    let span = spans::span(when, now, p.week).unwrap_or(spans::Span { first: now.date(), days: 7, part: None });
    let (cals, accounts) = all(c);
    let (cals, hidden): (Vec<Cal>, Vec<Cal>) = cals.into_iter().partition(|k| k.shown);
    let slots = views::on_days(c, &cals, &|k| room::me(&accounts, k), span.first, span.days);
    let mut text = vec![];
    if let Some((a, b)) = span.part {
        let hours = format!("{} {}", span.first.format("%A %-d %B"), views::hours_words(a.time(), b.time(), p.twelve).replace(" – 0:00", " – 24:00"));
        let on: Vec<String> = views::clashes(&slots, "", a, b).iter().map(|s| format!("{} ({})", room::title_of(s), views::hours_words(s.from.time(), s.to.time(), p.twelve))).collect();
        // what's all day long leaves the hours free, and may still be a trip
        let day: Vec<String> = slots.iter().filter(|s| s.whole && !s.task && !s.off() && s.days().0 <= a.date() && s.days().1 >= a.date()).map(|s| room::title_of(s).to_string()).collect();
        let day = if day.is_empty() { String::new() } else { format!(" All that day: {}.", rule::and(&day)) };
        text.push(match on.as_slice() {
            [] => format!("{hours}: nothing is on, they're FREE then.{day}"),
            _ => {
                use chrono::Timelike;
                let till = if b.date() > a.date() { 24 } else { b.hour() + u32::from(b.minute() > 0) };
                let timed: Vec<Slot> = slots.iter().filter(|s| !s.whole).cloned().collect();
                let gaps: Vec<String> = views::free(&timed, a.date(), a.hour(), till, 30, now).iter().map(|(a, b)| views::hours_words(a.time(), b.time(), p.twelve)).collect();
                let gaps = if gaps.is_empty() || (b - a).num_minutes() <= 60 { String::new() } else { format!(" Free in between: {}.", gaps.join(", ")) };
                format!("{hours}: NOT free all of it, there is {}.{gaps}{day}", rule::and(&on))
            }
        });
    }
    // what's next is worked out here: a model takes the first of the list
    if (span.first..span.first + Duration::days(span.days)).contains(&now.date()) {
        let next = slots.iter().filter(|s| !s.whole && !s.task && !s.off() && s.from > now && s.answer != Some(Answer::No)).min_by_key(|s| s.from);
        text.push(format!("It's {} now.{}", time::hour_words(now.time(), p.twelve), next.map(|s| format!(" The next event is {}, {}, {}.", room::title_of(s), day_name(s.from.date()), views::hours_words(s.from.time(), s.to.time(), p.twelve))).unwrap_or_default()));
    }
    // so is how much it is: a model adds up badly
    let on: Vec<&Slot> = slots.iter().filter(|s| !s.whole && !s.task && !s.off()).collect();
    if on.len() > 2 {
        let mins: i64 = on.iter().map(|s| (s.to - s.from).num_minutes()).sum();
        let each: Vec<String> = cals.iter().filter_map(|k| {
            let v: Vec<&&Slot> = on.iter().filter(|s| s.cal == k.id).collect();
            let mins: i64 = v.iter().map(|s| (s.to - s.from).num_minutes()).sum();
            (!v.is_empty() && v.len() < on.len()).then(|| format!("{} in {} ({})", v.len(), k.name, lasting(mins)))
        }).collect();
        let each = if each.is_empty() { String::new() } else { format!(": {}", each.join(", ")) };
        text.push(format!("With an hour there are {} events in these days, {} together{each}.", on.len(), lasting(mins)));
    }
    let hours: Vec<Slot> = slots.iter().filter(|s| !s.whole).cloned().collect();
    let mut out = vec![];
    let mut n = 0;
    for i in 0..span.days {
        let d = span.first + Duration::days(i);
        let mut on: Vec<Found> = slots.iter().filter(|s| s.days().0 <= d && s.days().1 >= d).map(|s| in_day(s, d, &cals)).collect();
        n += on.len();
        on.truncate((MOST + on.len()).saturating_sub(n));
        // a day with nothing is told when there are few of them
        if on.is_empty() && span.days > 7 {
            continue;
        }
        let free = if span.days > 7 || d < now.date() {
            String::new()
        } else {
            let v = views::free(&hours, d, p.begin, p.till, 30, now);
            if v.is_empty() { "nothing".into() } else { v.iter().map(|(a, b)| views::hours_words(a.time(), b.time(), p.twelve)).collect::<Vec<_>>().join(", ") }
        };
        out.push(Day { name: day_name(d), on, free });
    }
    if n > MOST {
        text.push(format!("There are {n} things on these days, and only the first {MOST} are here. Ask for fewer days to see the rest."));
    }
    if out.is_empty() {
        text.push(format!("Nothing is on from {} to {}.", day_name(span.first), day_name(span.first + Duration::days(span.days - 1))));
    }
    let today = now.date();
    if span.first <= today && today < span.first + Duration::days(span.days) {
        let late: Vec<Found> = tasks(c).into_iter().filter(|(s, _)| s.as_ref().is_some_and(late)).map(|(_, f)| f).take(10).collect();
        if !late.is_empty() {
            out.push(Day { name: "Tasks that are late".into(), on: late, free: String::new() });
        }
    }
    if !hidden.is_empty() {
        text.push(format!("Not looked at, because they're hidden in the Calendar: {}.", rule::and(&hidden.iter().map(|k| k.name.clone()).collect::<Vec<_>>())));
    }
    Days { text: text.join("\n"), days: out }
}

/// All there is about one.
fn whole(f: &deeds::Found) -> String {
    let e = f.event();
    let mut v = vec![];
    if e.start.is_some() {
        let (from, to, whole) = room::times_of(&e);
        let over = if !e.task && to <= time::local(time::now()) { ". It's OVER already" } else { "" };
        v.push(format!("{}: {}{over}", if e.task { "Due" } else { "When" }, told_when(from, to, whole)));
    } else {
        v.push("A task without a day.".into());
    }
    if e.task {
        v.push(if e.done > 0 { "It's done.".into() } else { "It isn't done yet.".into() });
    }
    if let Some((r, s)) = f.item.main().and_then(|m| m.rule.as_ref().zip(m.start)) {
        v.push(format!("Repeats: {}", rule_words(r, s.naive())));
        let after: Vec<String> = f.item.occs(f.at().end.at() + 1, time::now().max(f.at().end.at()) + 400 * 86_400).iter().take(4).map(|o| o.start.local().format("%a %-d %B %Y").to_string()).collect();
        if !after.is_empty() {
            v.push(format!("After that: {}", after.join("; ")));
        }
    }
    if !e.place.is_empty() {
        v.push(format!("Where: {}", e.place));
    }
    let call = f.call();
    if !call.is_empty() && call != e.place {
        v.push(format!("The call: {call}"));
    }
    if let Some(h) = &e.host {
        v.push(format!("Asked by: {}", h.shown()));
    }
    if !e.guests.is_empty() {
        let how = |a: Answer| match a {
            Answer::Yes => "is coming",
            Answer::No => "isn't coming",
            Answer::Maybe => "may come",
            Answer::Waiting => "hasn't answered",
        };
        v.push(format!("With: {}", e.guests.iter().map(|g| format!("{} ({})", g.shown(), how(g.answer))).collect::<Vec<_>>().join("; ")));
    }
    if e.state == event::State::Off {
        v.push("It's CANCELLED.".into());
    }
    if !e.alarms.is_empty() {
        v.push(format!("Reminder: {}", rule::and(&e.alarms.iter().map(|m| remind::before(*m, e.is_day())).collect::<Vec<_>>())));
    }
    v.push(format!("Calendar: {}{}", f.cal.name, if f.cal.fixed { " (can only be read)" } else { "" }));
    let notes = event::plain(&e.notes);
    if !notes.trim().is_empty() {
        v.push(format!("Notes:\n{}", notes.trim()));
    }
    v.join("\n")
}

fn gone<T>() -> Result<T, String> {
    Err("The calendars on this computer can't be opened.".into())
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their calendars: appointments, meetings, birthdays, trips, and their tasks"
    }
    fn also(&self) -> &'static str {
        "calendar, calendars, agenda, schedule, diary, appointment, appointments, meeting, meetings, event, events, task, tasks, todo, to-do, reminder, reminders"
    }
    fn private(&self) -> bool {
        true
    }
    fn names(&self) -> Vec<String> {
        store::with(|c| {
            let (cals, _) = all(c);
            let ids: Vec<i64> = cals.iter().map(|k| k.id).collect();
            let now = time::now();
            let mut v: Vec<String> = store::between(c, &ids, now - 7 * 86_400, now + 60 * 86_400).iter().flat_map(|h| h.item.events.iter().flat_map(|e| std::iter::once(e.title.clone()).chain(e.guests.iter().map(|g| g.name.clone())))).filter(|n| !n.trim().is_empty() && n.chars().count() < 80).collect();
            v.sort();
            v.dedup();
            v.truncate(300);
            v
        })
        .unwrap_or_default()
    }
    fn lists(&self) -> &'static [List] {
        &[TASKS, INVITES]
    }
    fn list(&self, key: &str, most: usize, done: Done<Whole>) {
        if key == INVITES.key {
            return done(store::with(|c| match invites(c) {
                v if v.is_empty() => "None in the calendar. An invitation that's only in a mail isn't counted here: look for \"invitation\" in the mail before you say there are none.".into(),
                v => Whole::list(INVITES.name, v, most),
            }).map_or_else(gone, Ok));
        }
        done(store::with(|c| Whole::list(TASKS.name, tasks(c).into_iter().map(|(s, f)| if s.as_ref().is_some_and(late) { Found { note: "late".into(), ..f } } else { f }).collect(), most)).map_or_else(gone, Ok));
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        done(
            store::with(|c| {
                let v = search(c, &ask);
                let words = ask.words.join(" ");
                // "friday": a day is no word of what's on it
                if v.is_empty() && spans::span(&words, time::local(time::now()), prefs::get().week).is_some() {
                    return days(c, &words).days.into_iter().flat_map(|d| d.on.into_iter().map(move |f| Found { from: d.name.clone(), score: 0.5, ..f })).take(ask.most).collect();
                }
                v
            })
            .map_or_else(gone, Ok),
        );
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        done(store::with(|c| coming(c, ask.most)).map_or_else(gone, Ok));
    }
    fn read(&self, id: &str, _about: &str, done: Done<Whole>) {
        done(room::found(id).map(|f| whole(&f).into()).ok_or_else(|| "It isn't in the calendar any more.".into()));
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        if room::found(id).is_none() {
            return Err("It isn't in the calendar any more.".into());
        }
        nav::go(&format!("calendar:event:{id}"));
        Ok(())
    }
    fn pages(&self) -> Vec<Page> {
        let view = |name: &str, also: &'static str, v: &str| Page::at(name, also, &format!("calendar:view:{v}"));
        vec![
            Page::with("Calendar", "calendars, agenda, schedule, diary, appointments, meetings, plans", "a day, a week or a month", |all, rest| {
                let at = spans::span(if rest.is_empty() { all } else { rest }, time::local(time::now()), prefs::get().week);
                nav::go("calendar");
                if let Some(s) = at {
                    room::show_span(s.first, s.days);
                }
            }),
            view("Day view", "my day, today, the day", "day"),
            view("Week view", "my week, this week, the week", "week"),
            view("Month view", "my month, this month, the month", "month"),
            view("Year view", "my year, this year, the year", "year"),
            view("List of what's coming", "agenda view, upcoming events, list view", "agenda"),
            Page::done("New event", "new appointment, create an event, add an event, event editor", || {
                nav::go("calendar");
                edit::new();
            }),
            Page::done("New task", "create a task, add a task", || {
                nav::go("calendar");
                edit::task();
            }),
        ]
    }
    fn planner(&self) -> Option<&'static dyn Planner> {
        Some(&Knows)
    }
}

impl Planner for Knows {
    fn days(&self, when: &str) -> Result<Days, String> {
        store::with(|c| days_of(c, when)).map_or_else(gone, Ok)
    }
    fn timed(&self, words: &str) -> bool {
        spans::span(words, time::local(time::now()), prefs::get().week).is_some()
    }
    fn calendars(&self) -> Vec<String> {
        store::with(|c| all(c).0.into_iter().filter(|k| k.takes(false) || k.takes(true)).map(|k| k.name).collect()).unwrap_or_default()
    }
    fn meant(&self, name: &str) -> Vec<Found> {
        store::with(|c| errands::meant(c, name)).unwrap_or_default()
    }
    fn plan(&self, e: &Errand) -> Result<Plan, String> {
        errands::plan(e)
    }
    fn keep(&self, id: u64) -> Result<String, String> {
        errands::keep(id)
    }
    fn edit(&self, id: u64) -> Result<(), String> {
        errands::edit(id)
    }
}

/// Who hears of a change to something with these guests, and how; nothing when there are
/// none.
pub(super) fn told(e: &Event, k: &Cal, accounts: &[Account], new: bool) -> String {
    let me = room::me(accounts, k);
    let who: Vec<String> = e.guests.iter().filter(|g| !me.iter().any(|m| g.is(m))).map(|g| g.shown()).collect();
    if who.is_empty() {
        return String::new();
    }
    if e.host.as_ref().is_some_and(|h| !me.iter().any(|m| h.is(m))) {
        return format!("It's {}'s event: only your copy changes.", e.host.as_ref().map(|h| h.shown()).unwrap_or_default());
    }
    let names = rule::and(&who.iter().take(4).cloned().chain((who.len() > 4).then(|| format!("{} more", who.len() - 4))).collect::<Vec<_>>());
    let (are, get) = if who.len() == 1 { ("is", "gets") } else { ("are", "get") };
    if post::told_by_server(k, accounts) || !post::addresses().is_empty() { if new { format!("{names} {get} an invitation by mail.") } else { format!("{names} {are} told by mail.") } } else { format!("{names} {are}n't told: there's no mail account to tell them from.") }
}

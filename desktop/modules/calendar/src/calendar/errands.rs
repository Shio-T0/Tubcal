//! What the calendar can be asked to do by somebody who only speaks: something new,
//! moved, changed, taken out, ticked off. An errand becomes a plan, which is shown; only
//! a yes to that keeps it, and then it goes the way it would from the page, with the
//! same Undo and the same letters to guests.

use super::deeds::{self, Found as Kept};
use super::event::{Event, Reach};
use super::knows::{all, near, rule_words, told, told_when};
use super::quick;
use super::store::{self, Account, Cal};
use super::time;
use super::views::{self, Slot};
use super::{edit, post, prefs, room, spans};
use crate::ask::{self, Errand, Found, Plan, What};
use crate::nav;
use chrono::{Duration, NaiveDateTime};
use rusqlite::Connection;
use std::cell::{Cell, RefCell};

/// What a plan does once it's kept.
#[derive(Clone)]
enum Deed {
    Add(i64, Event),
    Change { key: String, new: Event, reach: Reach, to: Option<i64> },
    Delete(String, Reach),
    Done(String),
}

thread_local! {
    static PLANS: RefCell<Vec<(u64, Plan, Deed)>> = const { RefCell::new(Vec::new()) };
    static LAST: Cell<u64> = const { Cell::new(0) };
}

fn now() -> NaiveDateTime {
    time::local(time::now())
}

// ── which one ───────────────────────────────────────────────────────────────

/// Words for what it is, not for which.
const KINDS: &[&str] = &["my", "the", "that", "this", "our", "on", "at", "appointment", "event", "meeting", "task", "todo", "reminder", "thing", "entry", "calendar", "one", "session", "date"];

/// What a name could mean: "the dentist", "friday's meeting", "my 3 o'clock tomorrow". One
/// that repeats is meant the next time it's on, or on the day that was said.
pub fn meant(c: &Connection, name: &str) -> Vec<Found> {
    let p = prefs::get();
    let text = spans::tidy(name).replace("'s ", " ").replace("’s ", " ");
    let span = spans::span(&text, now(), p.week);
    let rest = if span.is_some() { quick::read(&text, now(), 60).event.title } else { text.clone() };
    let all_words = ask::terms(&rest);
    let telling: Vec<String> = all_words.iter().filter(|w| !KINDS.contains(&ask::stem(w))).cloned().collect();
    let words = if telling.is_empty() && span.is_none() { all_words } else { telling };
    if words.is_empty() && span.is_none() {
        return vec![];
    }
    let (cals, accounts) = all(c);
    let ids: Vec<i64> = cals.iter().map(|k| k.id).collect();
    let short = words.join(" ");
    let score = |e: &Event| -> f32 {
        if words.is_empty() {
            return 1.0;
        }
        let near = format!("{} {} {}", e.title, e.place, e.guests.iter().map(|g| g.shown()).collect::<Vec<_>>().join(" "));
        let whole = ask::called(&e.title, &rest).max(ask::called(&e.title, &short));
        if whole >= 1.4 { whole } else if ask::named(&short, &near) { 1.4 } else { 0.0 }
    };
    let at = time::now();
    let mut out: Vec<(f32, bool, i64, Slot)> = vec![];
    let mut take = |s: Slot, e: &Event| {
        let n = score(e);
        if n > 0.0 && !out.iter().any(|x| x.3.item == s.item) {
            let over = if s.task { s.done } else { s.end.at() < at };
            out.push((n, over, if over { -s.start.at() } else { s.start.at() }, s));
        }
    };
    let me = |k: &Cal| room::me(&accounts, k);
    let mut undated = vec![];
    match &span {
        Some(sp) => {
            for s in views::on_days(c, &cals, &me, sp.first, sp.days) {
                // "my 3 o'clock" begins at 3; in "friday evening" it only has to be on
                if sp.part.is_some_and(|(a, b)| if b - a <= Duration::hours(1) { s.from != a } else { s.whole || s.from >= b || s.to <= a }) {
                    continue;
                }
                if let Some(f) = deeds::find(c, &s.key()) {
                    take(s, &f.event());
                }
            }
        }
        None => {
            let mut got = store::search(c, &ids, &words.iter().map(|w| ask::stem(w)).collect::<Vec<_>>().join(" "), 80);
            if got.is_empty() {
                got = words.iter().filter(|w| w.chars().count() > 3).flat_map(|w| store::search(c, &ids, ask::stem(w), 40)).collect();
            }
            for h in &got {
                let mine = cals.iter().find(|k| k.id == h.cal).map(me).unwrap_or_default();
                match h.item.next(at) {
                    Some(o) => {
                        if let Some(s) = views::slots_of(h, &cals, &mine, o.start.at() - 1, o.end.at() + 1).into_iter().find(|s| s.day == o.key()) {
                            take(s, &h.item.events[o.which]);
                        }
                    }
                    None => {
                        let e = &h.item.events[0];
                        if e.done == 0 && score(e) > 0.0 {
                            undated.push(Found { id: format!("{}|", h.id), title: e.title.clone(), words: "a task without a day".into(), score: score(e), ..Default::default() });
                        }
                    }
                }
            }
        }
    }
    // what's over is only meant when nothing that's to come is
    if out.iter().any(|x| !x.1) || !undated.is_empty() {
        out.retain(|x| !x.1);
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));
    let mut v: Vec<Found> = out.into_iter().map(|(n, _, _, s)| Found { id: s.key(), title: room::title_of(&s).into(), words: told_when(s.from, s.to, s.whole), score: n, ..Default::default() }).collect();
    v.extend(undated);
    v.sort_by(|a, b| b.score.total_cmp(&a.score));
    v.truncate(8);
    v
}

// ── what it comes to ────────────────────────────────────────────────────────

pub fn plan(e: &Errand) -> Result<Plan, String> {
    let (mut plan, deed) = match e.what {
        What::Add => add(e)?,
        What::Change => change(e)?,
        What::Delete => delete(e)?,
        What::Done => done(e)?,
    };
    plan.id = LAST.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    plan.what = e.what;
    PLANS.with(|p| {
        let mut p = p.borrow_mut();
        p.push((plan.id, plan.clone(), deed));
        if p.len() > 16 {
            p.remove(0);
        }
    });
    Ok(plan)
}

/// An event's time in words, as one says it.
fn when_of(e: &Event) -> String {
    if e.start.is_none() {
        return "Without a day".into();
    }
    let (from, to, whole) = room::times_of(e);
    if e.task && !whole {
        return format!("{}, {}", views::day_words(from.date(), false), time::hour_words(from.time(), prefs::get().twelve));
    }
    views::when_words(from, to, whole, prefs::get().twelve, false)
}

/// The same, and how far off that is.
fn when_off(e: &Event) -> String {
    let off = e.start.map(|_| near(room::times_of(e).0.date())).unwrap_or_default();
    lines(vec![when_of(e), off], "  ·  ")
}

fn lines(v: Vec<String>, by: &str) -> String {
    v.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(by)
}

/// The calendar that's called so.
fn named(c: &Connection, name: &str, task: bool) -> Result<Option<Cal>, String> {
    let name = ask::fold(name.trim());
    let name = name.trim_end_matches(" calendar").trim_start_matches("my ").trim();
    if name.is_empty() || matches!(name, "calendar" | "default" | "main" | "none") {
        return Ok(None);
    }
    let cals: Vec<Cal> = all(c).0;
    let is = |k: &&Cal, f: &dyn Fn(&str) -> bool| f(&ask::fold(&k.name));
    let k = cals.iter().find(|k| is(k, &|n| n == name)).or_else(|| cals.iter().find(|k| is(k, &|n| n.contains(name) || name.contains(n))));
    let what = if task { "tasks" } else { "events" };
    match k {
        Some(k) if k.fixed => Err(format!("The calendar {} can only be read.", k.name)),
        Some(k) if !k.takes(task) => Err(format!("The calendar {} takes no {what}.", k.name)),
        Some(k) => Ok(Some(k.clone())),
        None => Err(format!("There's no calendar called \"{name}\". Those that take {what}: {}.", cals.iter().filter(|k| k.takes(task)).map(|k| k.name.clone()).collect::<Vec<_>>().join(", "))),
    }
}

/// What was said, as the line one types: with the words that were asked for beside it.
fn read(e: &Errand) -> Result<quick::Quick, String> {
    let long = prefs::get().long;
    let words = spans::tidy(&e.when);
    let todo = if e.task { "todo " } else { "" };
    let title = e.title.trim();
    let mut q = if words.is_empty() {
        quick::read(&format!("{todo}{title}"), now(), long)
    } else {
        // "at 3", and "3" alone
        let x = quick::usual(title).map_or("x", |u| u.0);
        let q = [format!("{todo}{x} {words}"), format!("{todo}{x} at {words}")].iter().map(|l| quick::read(l, now(), long)).find(|q| q.dated);
        let mut q = q.ok_or_else(|| format!("\"{words}\" isn't understood as a time. Say it like \"tuesday 15:00\", \"8 january\" or \"every friday 18:00 to 19:00\"."))?;
        // "friday 9": a number that's left over can only be the hour
        let w: Vec<&str> = words.split_whitespace().collect();
        for i in 0..w.len() {
            if q.hour || !w[i].parse::<u32>().is_ok_and(|n| n < 24) {
                continue;
            }
            let at = quick::read(&format!("{todo}{x} {} at {}", w[..i].join(" "), w[i..].join(" ")), now(), long);
            if at.hour && at.day && at.event.start.map(|s| s.local().date()) == q.event.start.map(|s| s.local().date()) {
                q = at;
            }
        }
        q.event.title = quick::capital(title.to_string());
        q.event.place.clear();
        q
    };
    if q.event.task {
        // "remind me tomorrow to call"
        if let Some(t) = q.event.title.strip_prefix("To ").or_else(|| q.event.title.strip_prefix("to ")) {
            q.event.title = quick::capital(t.to_string());
        }
    }
    if q.event.title.trim().is_empty() {
        return Err("It has no name. Ask the user what it is.".into());
    }
    if !q.dated && !q.event.task {
        return Err("It has no day. Ask the user when it is.".into());
    }
    if let Some(day) = said_day(&e.said, &words)
        && let Some(s) = q.event.start
        && q.event.rule.is_none()
        && s.local().date() != day
    {
        q.event = deeds::moved(&q.event, s.with(day.and_time(s.naive().time())));
    }
    Ok(q)
}

/// The day the question named, when a date was made of it that it hadn't: a model counts
/// days badly, and "friday" is only one day.
fn said_day(said: &str, words: &str) -> Option<chrono::NaiveDate> {
    let a_date = |t: &str| {
        let l = quick::Line::new(t, now().date());
        (0..l.w.len()).any(|i| quick::month(l.at(i)).is_some() || l.at(i).contains(['/']) || l.at(i).split('-').count() == 3)
    };
    if said.is_empty() || !a_date(words) || a_date(said) {
        return None;
    }
    let q = quick::read(&spans::tidy(said), now(), 60);
    // "on friday, and the day after": two days are the model's to tell apart
    let more = quick::read(&q.event.title, now(), 60).day;
    (q.day && !more && q.event.rule.is_none()).then(|| q.event.start.map(|s| s.local().date())).flatten()
}

fn reminder(words: &str, e: &mut Event, k: &Cal) {
    let none = ["none", "no", "never", "without"].iter().any(|n| ask::fold(words).split(' ').any(|w| w == *n));
    let told = quick::read(&format!("x friday 10:00 remind me {}", words.trim().trim_end_matches("before").trim()), now(), 60).event.alarms;
    let at_once = !words.trim().is_empty() && ["time", "start", "moment", "0"].iter().any(|n| words.to_lowercase().contains(n));
    e.alarms = match () {
        () if none => vec![],
        () if !told.is_empty() => told,
        () if e.start.is_none() => vec![],
        // "remind me at ten to …" is heard at ten
        () if e.task && !e.is_day() || at_once && !e.is_day() => vec![0],
        () if e.alarms.is_empty() => deeds::usual_bells(k, e.is_day()),
        () => return,
    };
}

fn clash(but: &str, e: &Event) -> String {
    let (from, to, whole) = room::times_of(e);
    if whole || e.task || e.free {
        return String::new();
    }
    let days = (to.date() - from.date()).num_days() + 1;
    let slots = store::with(|c| {
        let (cals, accounts) = all(c);
        let cals: Vec<Cal> = cals.into_iter().filter(|k| k.shown).collect();
        views::on_days(c, &cals, &|k| room::me(&accounts, k), from.date(), days)
    });
    room::clash_of(&slots.unwrap_or_default(), but, from, to)
}

fn over(e: &Event) -> String {
    let past = e.start.is_some_and(|s| if s.is_day() { s.local().date() < now().date() && e.end.is_none_or(|x| x.local().date() <= now().date()) } else { s.at() < time::now() - 60 });
    if past && e.rule.is_none() { "That's in the past.".into() } else { String::new() }
}

fn repeats(e: &Event) -> String {
    e.rule.as_ref().zip(e.start).map(|(r, s)| rule_words(r, s.naive())).unwrap_or_default()
}

fn add(e: &Errand) -> Result<(Plan, Deed), String> {
    let mut e = e.clone();
    // a time nobody said is the model's clock: "put it on my list" is for no time
    if let Some(s) = read(&e)?.event.start.filter(|s| !s.is_day())
        && !e.said.is_empty()
        && !e.when.trim().is_empty()
        && (s.local() - now()).num_minutes().abs() <= 5
        && spans::span(&e.said, now(), 0).is_none()
        && !ask::fold(&e.said).split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "now" | "right" | "agora"))
    {
        e.when.clear();
    }
    let e = &e;
    let q = read(e)?;
    let mut x = q.event;
    if !e.place.trim().is_empty() {
        x.place = e.place.trim().into();
    }
    // "every week" is lost on the way more often than not
    if x.rule.is_none()
        && ask::fold(&e.said).split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "every" | "each" | "weekly" | "daily" | "monthly" | "yearly" | "annually" | "fortnightly"))
        && e.said.split(" and ").filter(|p| quick::read(&spans::tidy(p), now(), 60).dated).count() < 2
        && let Some(r) = quick::read(&spans::tidy(&e.said), now(), 60).event.rule
        && let Some(s) = x.start
        && (r.days.is_empty() || r.days.iter().any(|d| d.day == chrono::Datelike::weekday(&s.local())))
    {
        x.rule = Some(r);
    }
    x.notes = e.notes.trim().into();
    x.guests.extend(e.with.iter().filter_map(|w| edit::guest_in(w)));
    let p = prefs::get();
    let name = if e.calendar.trim().is_empty() { q.calendar } else { e.calendar.clone() };
    let got = store::with(|c| {
        let k = match named(c, &name, x.task)? {
            Some(k) => k,
            None => {
                let id = deeds::home(c, if x.task { p.usual_tasks } else { p.usual }, x.task);
                store::calendar(c, id).ok_or("There's no calendar to put it in.")?
            }
        };
        Ok::<(Cal, Vec<Account>), String>((k, store::accounts(c)))
    });
    let (k, accounts) = got.unwrap_or_else(|| Err("The calendars on this computer can't be opened.".into()))?;
    reminder(&e.remind, &mut x, &k);
    post::host(&mut x, &k, &accounts);
    let (when, again) = (when_of(&x), repeats(&x));
    // the same once more is seldom wanted: "make it at four" is a move
    let more = ask::fold(&e.said).split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "another" | "second" | "again" | "too" | "also" | "twice"));
    if let Some(s) = x.start.filter(|_| !more) {
        let day = store::with(|c| views::on_days(c, &all(c).0, &|_| vec![], s.local().date(), 1)).unwrap_or_default();
        if let Some(o) = day.iter().find(|o| !o.off() && ask::fold(&o.title) == ask::fold(&x.title)) {
            return Err(match o.from == s.local() {
                true => format!("\"{}\" is in the calendar already, at that time. Tell the user so.", x.title),
                false => format!("\"{}\" is in the calendar already that day, {}. If the user wants it at another time, call change_event for it.", x.title, views::hours_words(o.from.time(), o.to.time(), p.twelve)),
            });
        }
    }
    let who: Vec<String> = x.guests.iter().map(|g| g.shown()).collect();
    let what = if x.task { "Task" } else { "Event" };
    let plan = Plan {
        kind: what.into(),
        title: x.title.clone(),
        when: when_off(&x),
        more: lines(vec![again.clone(), if x.place.is_empty() { String::new() } else { format!("at {}", x.place) }, if who.is_empty() { String::new() } else { format!("with {}", who.join(", ")) }, k.name.clone()], "  ·  "),
        warn: lines(vec![clash("", &x), over(&x), told(&x, &k, &accounts, true)], "\n"),
        question: match (x.start, x.task) {
            (None, _) => format!("Shall I add the task \"{}\"?", x.title),
            (_, true) => format!("Shall I add the task \"{}\" for {when}{}?", x.title, if again.is_empty() { String::new() } else { format!(", {again}") }),
            _ => format!("Shall I add \"{}\" on {when}{}?", x.title, if again.is_empty() { String::new() } else { format!(", {again}") }),
        },
        ..Default::default()
    };
    Ok((plan, Deed::Add(k.id, x)))
}

fn find(e: &Errand) -> Result<Kept, String> {
    let f = room::found(&e.id).ok_or("It isn't in the calendar any more.")?;
    if f.cal.fixed {
        return Err(format!("The calendar {} can only be read, so nothing in it can be changed.", f.cal.name));
    }
    Ok(f)
}

/// Which of its days a change is for, and what's said of that.
fn reach(f: &Kept, every: bool) -> (Reach, String) {
    match (f.item.repeats(), every) {
        (false, _) => (Reach::All, String::new()),
        (true, true) => (Reach::All, "All of them.".into()),
        (true, false) => (Reach::This, "Only this one; the others stay.".into()),
    }
}

fn change(e: &Errand) -> Result<(Plan, Deed), String> {
    let f = find(e)?;
    let old = f.event();
    let mut new = old.clone();
    let mut said = vec![];
    let mut every = e.every;
    if !e.when.trim().is_empty() {
        let again = quick::read(&format!("x {}", spans::tidy(&e.when)), now(), prefs::get().long);
        if let Some(r) = again.event.rule {
            // "every week": from the day it's on, unless another was said
            if again.hour || !r.days.is_empty() || old.start.is_none() {
                new.start = again.event.start;
                new.end = again.event.end.filter(|_| !old.task);
            }
            new.rule = Some(r);
            every = true;
        } else if old.start.is_none() {
            // a task that gets its day
            let q = quick::read(&format!("todo x {}", spans::tidy(&e.when)), now(), 60);
            new.start = q.event.start.filter(|_| q.dated);
        } else {
            new = spans::moved(&e.when, &old, now(), prefs::get().long).unwrap_or(new);
            if let Some(day) = said_day(&e.said, &e.when).map(|d| old.start.and_then(|s| spans::by_weekday(&e.said, s.local().date(), now().date())).unwrap_or(d))
                && let Some(s) = new.start
                && s.local().date() != day
            {
                new = deeds::moved(&new, s.with(day.and_time(s.naive().time())));
            }
        }
        if new.start == old.start && new.end == old.end && new.rule == old.rule {
            return Err(match quick::read(&format!("x at {}", spans::tidy(&e.when)), now(), 60).dated {
                true => format!("It's at that time already: {}.", when_of(&old)),
                false => format!("\"{}\" isn't understood as a time. Say it like \"friday 15:00\" or \"an hour later\".", e.when.trim()),
            });
        }
    }
    let title = e.title.trim();
    if !title.is_empty() && title != old.title {
        said.push(format!("was called {}", room::short(&old.title)));
        new.title = title.into();
    }
    if !e.place.trim().is_empty() && e.place.trim() != old.place {
        new.place = e.place.trim().into();
        said.push(format!("at {}", new.place));
    }
    if !e.notes.trim().is_empty() {
        new.notes = lines(vec![crate::calendar::event::plain(&old.notes), e.notes.trim().into()], "\n");
        said.push("with a note".into());
    }
    for g in e.with.iter().filter_map(|w| edit::guest_in(w)) {
        if !new.guests.iter().any(|x| x.is(&g.email)) {
            said.push(format!("with {}", g.shown()));
            new.guests.push(g);
        }
    }
    let to = store::with(|c| named(c, &e.calendar, old.task)).unwrap_or(Ok(None))?.filter(|k| k.id != f.cal.id);
    if let Some(k) = &to {
        said.push(format!("in {}", k.name));
    }
    let accounts = room::accounts();
    if !e.remind.trim().is_empty() {
        reminder(&e.remind, &mut new, &f.cal);
        if new.alarms != old.alarms {
            said.push(match new.alarms.first() {
                Some(m) => format!("reminder {}", super::remind::before(*m, new.is_day())),
                None => "without a reminder".into(),
            });
        }
    }
    if new == old && to.is_none() {
        return Err(format!("Nothing would change: \"{}\" is {}.", old.title, when_of(&old)));
    }
    post::host(&mut new, to.as_ref().unwrap_or(&f.cal), &accounts);
    let (reach, which) = reach(&f, every);
    let moved = new.start != old.start || new.end != old.end;
    let (when, was) = (when_of(&new), when_of(&old));
    if new.rule != old.rule {
        said.insert(0, repeats(&new));
    }
    let plan = Plan {
        kind: if old.task { "Task" } else { "Event" }.into(),
        title: new.title.clone(),
        when: when_off(&new),
        was: if moved { was } else { String::new() },
        warn: lines(vec![which.clone(), if moved { clash(&e.id, &new) } else { String::new() }, over(&new).chars().filter(|_| moved).collect(), told(&new, &f.cal, &accounts, false)], "\n"),
        question: match moved {
            true => format!("Shall I move \"{}\" to {when}?", room::short(&old.title)),
            false => format!("Shall I change \"{}\": {}?", room::short(&old.title), said.join(", ")),
        },
        more: said.join("  ·  "),
        ..Default::default()
    };
    Ok((plan, Deed::Change { key: e.id.clone(), new, reach, to: to.map(|k| k.id) }))
}

fn delete(e: &Errand) -> Result<(Plan, Deed), String> {
    let f = find(e)?;
    let x = f.event();
    let (reach, which) = reach(&f, e.every);
    let when = when_of(&x);
    let plan = Plan {
        kind: if x.task { "Task" } else { "Event" }.into(),
        title: room::short(&x.title),
        question: match (x.start.is_some(), reach == Reach::All && f.item.repeats()) {
            (_, true) => format!("Shall I delete \"{}\", every time it's on?", room::short(&x.title)),
            (true, _) => format!("Shall I delete \"{}\" on {when}?", room::short(&x.title)),
            _ => format!("Shall I delete \"{}\"?", room::short(&x.title)),
        },
        when: when_off(&x),
        more: f.cal.name.clone(),
        warn: lines(vec![which, told(&x, &f.cal, &room::accounts(), false)], "\n"),
        ..Default::default()
    };
    Ok((plan, Deed::Delete(e.id.clone(), reach)))
}

fn done(e: &Errand) -> Result<(Plan, Deed), String> {
    let f = find(e)?;
    let x = f.event();
    if !x.task {
        return Err(format!("\"{}\" is an event, not a task: it can't be ticked off.", x.title));
    }
    if x.done > 0 {
        return Err(format!("\"{}\" is done already.", x.title));
    }
    let plan = Plan { kind: "Task".into(), title: x.title.clone(), when: when_off(&x), more: f.cal.name.clone(), question: format!("Shall I tick off \"{}\"?", room::short(&x.title)), ..Default::default() };
    Ok((plan, Deed::Done(e.id.clone())))
}

// ── your answer ─────────────────────────────────────────────────────────────

fn take(id: u64) -> Option<(Plan, Deed)> {
    PLANS.with(|p| {
        let mut p = p.borrow_mut();
        let i = p.iter().position(|x| x.0 == id)?;
        let (_, plan, deed) = p.remove(i);
        Some((plan, deed))
    })
}

/// You said yes.
pub fn keep(id: u64) -> Result<String, String> {
    let (plan, deed) = take(id).ok_or("That was a while ago. Ask for it again.")?;
    let title = room::short(&plan.title);
    let gone = "It isn't in the calendar any more.";
    let (d, words) = match deed {
        Deed::Add(cal, e) => (store::with(|c| deeds::add(c, cal, &e)).ok_or("The calendar can't be written to.")?, lines(vec![format!("Added {title}"), e.start.map(|_| when_of(&e)).unwrap_or_default()], ": ")),
        Deed::Change { key, new, reach, to } => {
            let words = if plan.was.is_empty() { format!("Changed {title}") } else { format!("Moved {title}: {}", when_of(&new)) };
            (room::rewrite(&key, &new, reach, to).ok_or(gone)?, words)
        }
        Deed::Delete(key, reach) => (store::with(|c| deeds::remove(c, &key, reach)).flatten().ok_or(gone)?, format!("Deleted {title}")),
        Deed::Done(key) => (store::with(|c| deeds::tick(c, &key, true)).flatten().ok_or(gone)?, format!("Done: {title}")),
    };
    post::changed(&d);
    room::did(&words, d.undo);
    Ok(format!("{words}."))
}

/// Finished by hand instead, in the editor.
pub fn edit(id: u64) -> Result<(), String> {
    let (_, deed) = take(id).ok_or("That was a while ago. Ask for it again.")?;
    match deed {
        Deed::Add(cal, e) => {
            nav::go("calendar");
            if let Some(s) = e.start {
                room::show_day(s.local().date());
            }
            edit::with(e, cal);
        }
        Deed::Change { key, new, to, .. } => {
            nav::go(&format!("calendar:event:{key}"));
            let cal = to.or_else(|| room::found(&key).map(|f| f.cal.id)).unwrap_or(0);
            edit::changed(&key, new, cal);
        }
        Deed::Delete(key, _) | Deed::Done(key) => nav::go(&format!("calendar:event:{key}")),
    }
    Ok(())
}

#[cfg(test)]
#[path = "errands_tests.rs"]
mod tests;

//! What can be done to something in a calendar, each with what takes it back. No
//! window here: the room, the editor, the invitations in a mail and the Assistant all
//! come through this.

use super::event::{self, Answer, Event, Item, Occ, Reach};
use super::store::{self, Cal, Kept};
use super::time::{self, When};
use super::{io, post, tint};
use rusqlite::Connection;
use std::rc::Rc;

/// What was there before, and what's new since.
#[derive(Clone, Debug, Default)]
pub struct Undo {
    pub was: Vec<Kept>,
    pub made: Vec<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct Done {
    pub undo: Undo,
    /// Where it's found now (`views::Slot::key`); empty when it's gone.
    pub key: String,
}

/// Something by its key: "12|20260301", or "12|" for what's only on once.
pub struct Found {
    pub kept: Kept,
    pub cal: Cal,
    pub item: Rc<Item>,
    /// None for a task without a day.
    pub occ: Option<Occ>,
}

pub fn split(key: &str) -> Option<(i64, &str)> {
    let (id, day) = key.split_once('|').unwrap_or((key, ""));
    Some((id.parse().ok()?, day))
}

pub fn find(c: &Connection, key: &str) -> Option<Found> {
    let (id, day) = split(key)?;
    let kept = store::kept(c, id).filter(|k| k.state != store::Sync::Gone)?;
    let cal = store::calendar(c, kept.cal)?;
    let item = store::item(kept.id, kept.rev, &kept.text)?;
    let occ = item.occ(day);
    // a day that's been taken out of the series since
    if occ.is_none() && !day.is_empty() {
        return None;
    }
    Some(Found { kept, cal, item, occ })
}

impl Found {
    /// The time it's about; a task without a day has one that says nothing.
    pub fn at(&self) -> Occ {
        self.occ.clone().unwrap_or_else(|| Occ { which: 0, rid: None, start: When::Day(time::today()), end: When::Day(time::today()) })
    }
    /// As it is on that day.
    pub fn event(&self) -> Event {
        match &self.occ {
            Some(o) => self.item.as_shown(o),
            None => self.item.events[0].clone(),
        }
    }
    pub fn call(&self) -> String {
        let o = self.at();
        self.item.events[o.which].call(Some(self.item.comp(o.which)))
    }
}

/// The key of what begins at a time.
fn key_at(id: i64, it: &Item, start: Option<When>) -> String {
    let day = start.filter(|_| it.repeats()).and_then(|s| it.occs(s.at() - 1, s.at() + 1).into_iter().find(|o| o.start.at() == s.at())).map(|o| o.key());
    format!("{id}|{}", day.unwrap_or_default())
}

pub fn add(c: &Connection, cal: i64, e: &Event) -> Done {
    put(c, cal, &Item::make(e))
}

pub fn put(c: &Connection, cal: i64, it: &Item) -> Done {
    let id = store::add(c, cal, it);
    let start = it.events.first().and_then(|e| e.start);
    Done { undo: Undo { was: vec![], made: vec![id] }, key: key_at(id, it, start) }
}

/// Writes a change: `new` is what `Found::event` became. `to` is another calendar for it.
pub fn change(c: &Connection, key: &str, new: &Event, reach: Reach, to: Option<i64>) -> Option<Done> {
    let f = find(c, key)?;
    let o = f.at();
    let id = f.kept.id;
    let (a, b) = f.item.change(&o, new, reach);
    let mut undo = Undo { was: vec![f.kept.clone()], made: vec![] };
    let Some(to) = to.filter(|t| *t != f.cal.id) else {
        store::change(c, id, &a);
        let key = match b {
            Some(b) => {
                let n = store::add(c, f.cal.id, &b);
                undo.made.push(n);
                key_at(n, &b, new.start)
            }
            None => key_at(id, &a, new.start),
        };
        return Some(Done { undo, key });
    };
    // in another calendar it's something new
    let mine: Vec<String> = store::accounts(c).into_iter().flat_map(|a| a.mine).chain(post::addresses()).collect();
    let moved = match b {
        _ if reach == Reach::This && f.item.repeats() => {
            let mut e = new.clone();
            (e.rule, e.rid, e.more, e.except, e.uid) = (None, None, vec![], vec![], event::new_uid());
            match f.item.without(&o, Reach::This) {
                Some(left) => store::change(c, id, &left),
                None => store::take_out(c, id),
            }
            Item::make(&e)
        }
        Some(b) => {
            store::change(c, id, &a);
            b
        }
        None => {
            store::take_out(c, id);
            match a.quiet(&mine) {
                // whoever asked goes on knowing it by the name it had
                Some(name) => io::copy_of(&a).as_copy(&name),
                None => io::copy_of(&a),
            }
        }
    };
    let moved = asked_from(c, moved, to, &mine);
    let n = store::add(c, to, &moved);
    undo.made.push(n);
    Some(Done { undo, key: key_at(n, &moved, new.start) })
}

/// An event of yours with guests is asked from the address of the calendar it's in.
fn asked_from(c: &Connection, mut it: Item, to: i64, mine: &[String]) -> Item {
    let Some(k) = store::calendar(c, to) else { return it };
    let there = store::accounts(c).into_iter().find(|a| a.id == k.account).map(|a| a.mine).unwrap_or_default();
    let Some(me) = there.first().cloned().or(Some(k.whose).filter(|w| !w.is_empty())) else { return it };
    let away = |e: &Event| e.host.as_ref().is_some_and(|h| mine.iter().any(|m| h.is(m)) && !there.iter().any(|m| h.is(m)));
    let which: Vec<usize> = (0..it.events.len()).filter(|i| away(&it.events[*i])).collect();
    if which.is_empty() {
        return it;
    }
    which.into_iter().for_each(|i| it.comp_mut(i).set(super::ics::Prop::new("ORGANIZER", format!("mailto:{me}"))));
    Item::of(it.tree.clone()).unwrap_or(it)
}

/// An event of yours at another time: whoever said yes said it to the old one, and
/// is asked again.
pub fn asked_anew(was: &Event, new: &mut Event, me: &[String]) {
    let mine = new.host.as_ref().is_none_or(|h| me.iter().any(|m| h.is(m)));
    if !mine || (new.start == was.start && new.end == was.end && new.rule == was.rule) {
        return;
    }
    for g in new.guests.iter_mut().filter(|g| !me.iter().any(|m| g.is(m)) && !new.host.as_ref().is_some_and(|h| h.is(&g.email))) {
        g.answer = Answer::Waiting;
    }
}

pub fn remove(c: &Connection, key: &str, reach: Reach) -> Option<Done> {
    let f = find(c, key)?;
    match f.item.without(&f.at(), reach) {
        Some(left) => store::change(c, f.kept.id, &left),
        None => store::take_out(c, f.kept.id),
    }
    Some(Done { undo: Undo { was: vec![f.kept], made: vec![] }, key: String::new() })
}

pub fn tick(c: &Connection, key: &str, done: bool) -> Option<Done> {
    let f = find(c, key)?;
    let it = f.item.ticked(done);
    store::change(c, f.kept.id, &it);
    Some(Done { undo: Undo { was: vec![f.kept.clone()], made: vec![] }, key: format!("{}|", f.kept.id) })
}

pub fn answer(c: &Connection, key: &str, me: &[String], say: Answer, reach: Reach) -> Option<Done> {
    let f = find(c, key)?;
    let o = f.at();
    let it = f.item.answered(me, say, (reach == Reach::This).then_some(&o));
    store::change(c, f.kept.id, &it);
    Some(Done { undo: Undo { was: vec![f.kept], made: vec![] }, key: key.into() })
}

pub fn take_back(c: &Connection, u: &Undo) {
    for id in &u.made {
        store::take_out(c, *id);
    }
    for k in &u.was {
        store::put_back(c, k);
    }
}

/// The same thing moved to begin at another time, as long as it was.
pub fn moved(e: &Event, start: When) -> Event {
    let mut n = e.clone();
    n.start = Some(start);
    if !e.task {
        n.end = Some(event::ending(start, e));
    }
    n
}

/// The calendar something new goes into: the one that was chosen for it, else the
/// first that takes it. There's always one: the first is made when it's needed.
pub fn home(c: &Connection, usual: i64, task: bool) -> i64 {
    let all = store::calendars(c);
    let fits = |k: &&Cal| k.takes(task);
    if let Some(k) = all.iter().find(|k| k.id == usual).filter(fits).or_else(|| all.iter().filter(|k| k.shown).find(fits)).or_else(|| all.iter().find(fits)) {
        return k.id;
    }
    // the first of a phone and the first of the computer it's linked with are one
    store::put_calendar(c, &Cal { name: "Personal".into(), remote: "personal".into(), ..blank_calendar(c) })
}

/// A new one, only on this computer: in a colour that isn't taken, and it reminds you ten
/// minutes before.
pub fn blank_calendar(c: &Connection) -> Cal {
    let taken: Vec<u8> = store::calendars(c).iter().map(|k| k.tint).collect();
    Cal { tint: tint::unused(&taken), shown: true, events: true, tasks: true, remind: true, usual: vec![10], ..Default::default() }
}

/// The reminders something new gets in a calendar.
pub fn usual_bells(k: &Cal, whole: bool) -> Vec<i64> {
    match &k.bells {
        Some(b) => b[usize::from(whole)].clone(),
        None if whole => vec![],
        None => k.usual.clone(),
    }
}

#[cfg(test)]
#[path = "deeds_tests.rs"]
mod tests;

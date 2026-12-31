//! Invitations between the calendar and the mail. What a mail brought goes in the
//! calendar and is answered (`Desk`, asked by Mail through `agenda`); what you ask
//! others goes out by mail when the calendar's own server doesn't tell them. A letter
//! waits a few seconds, so that Undo takes it back too.

use super::deeds::{Done, Undo};
use super::event::{Answer, Event, Guest, Item, Reach};
use super::room::{self, short};
use super::store::{self, Account, Cal, Kept, Kind};
use super::time;
use super::{deeds, letters, prefs, views};
use crate::agenda::{self, Letter, Look, Say};
use crate::{nav, toast};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long a letter waits: as long as "Undo" is in sight, and a little more.
const WAIT: Duration = Duration::from_secs(9);

struct Held {
    item: i64,
    due: Instant,
    /// The first that's said of it: called off meanwhile, nobody hears a thing.
    first: bool,
    letter: Letter,
}

thread_local! {
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(vec![]) };
    static TICK: slint::Timer = slint::Timer::default();
}

/// The addresses mail can go out from.
pub fn addresses() -> Vec<String> {
    agenda::sender().map(|s| s.addresses()).unwrap_or_default()
}

/// The calendar's own server tells the others.
pub(super) fn told_by_server(k: &Cal, accounts: &[Account]) -> bool {
    accounts.iter().any(|a| a.id == k.account && a.sends)
}

/// Whoever asks others is named as the one who does.
pub fn host(e: &mut Event, k: &Cal, accounts: &[Account]) {
    let me = room::me(accounts, k);
    let mine = e.host.as_ref().is_none_or(|h| me.iter().any(|m| h.is(m)));
    if !mine {
        return;
    }
    if e.guests.is_empty() {
        e.host = None;
    } else if e.host.is_none() {
        e.host = me.first().map(|m| Guest { email: m.clone(), ..Default::default() });
    }
}

/// How the people who are asked get to know.
/// `copy`: its server has it without the guests (`Item::copied`).
pub fn how(k: &Cal, accounts: &[Account], copy: bool) -> String {
    if let Some(a) = accounts.iter().find(|a| a.id == k.account && a.sends && !copy) {
        return format!("{} sends the invitations when you save.", a.name);
    }
    match (agenda::sender(), room::me(accounts, k).first()) {
        (Some(s), me) if !s.addresses().is_empty() => {
            let from = from(&s.addresses(), me.map(String::as_str).unwrap_or(""));
            format!("The invitations go out by mail from {from} when you save.")
        }
        (Some(_), _) => "Nobody is told: there's no account in Mail to send invitations from.".into(),
        _ => "Nobody is told: the invitations go out by mail, and Mail isn't installed.".into(),
    }
}

fn from(all: &[String], me: &str) -> String {
    all.iter().find(|a| a.eq_ignore_ascii_case(me)).or_else(|| all.first()).cloned().unwrap_or_default()
}

fn hold(item: i64, first: bool, letter: Letter) {
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        // the newest word on it is the one that counts
        let mut first = first;
        h.retain(|x| {
            let same = x.item == item && x.letter.to.iter().any(|t| letter.to.contains(t)) && x.letter.method != "REPLY";
            first |= same && x.first;
            !same || letter.method == "REPLY"
        });
        if letter.method == "REPLY" {
            h.retain(|x| x.item != item || x.letter.method != "REPLY");
        }
        if letter.method == "CANCEL" && first {
            return;
        }
        h.push(Held { item, due: Instant::now() + WAIT, first, letter });
    });
    TICK.with(|t| {
        if !t.running() {
            t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || send(false));
        }
    });
}

fn send(all: bool) {
    let now = Instant::now();
    let due: Vec<Held> = HELD.with(|h| h.borrow_mut().extract_if(.., |x| all || x.due <= now).collect());
    for x in due {
        let Some(s) = agenda::sender() else { continue };
        if let Err(e) = s.send(x.letter) {
            toast::bad(&format!("The invitation didn't go out. {e}"));
        }
    }
    if HELD.with(|h| h.borrow().is_empty()) {
        TICK.with(slint::Timer::stop);
    }
}

/// Who hears of a change by mail, once it can't be undone any more.
pub fn telling(u: &Undo) -> String {
    let ids: Vec<i64> = u.made.iter().copied().chain(u.was.iter().map(|k| k.id)).collect();
    let mut to: Vec<(String, String)> = HELD.with(|h| h.borrow().iter().filter(|x| ids.contains(&x.item)).flat_map(|x| x.letter.to.clone()).collect());
    to.sort_by_key(|t| t.1.to_lowercase());
    to.dedup_by_key(|t| t.1.to_lowercase());
    match &to[..] {
        [] => String::new(),
        [(name, mail)] => format!("{} gets a mail", if name.trim().is_empty() { mail } else { name.trim() }),
        all => format!("{} people get a mail", all.len()),
    }
}

/// Tubcal closes: what waits goes now.
pub fn flush() {
    send(true);
}

/// Taken back: the letters of it don't go. Those that went are followed by another.
pub fn hold_back(u: &Undo) {
    let ids: Vec<i64> = u.made.iter().copied().chain(u.was.iter().map(|k| k.id)).collect();
    let n = HELD.with(|h| {
        let mut h = h.borrow_mut();
        let n = h.len();
        h.retain(|x| !ids.contains(&x.item));
        n - h.len()
    });
    if n > 0 {
        return;
    }
    // as it is now, against how it'll be
    let now: Vec<(i64, Option<Kept>)> = ids.iter().map(|id| (*id, store::with(|c| store::kept(c, *id)).flatten())).collect();
    for (id, k) in now {
        let will = u.was.iter().find(|w| w.id == id);
        let Some(cal) = will.or(k.as_ref()).map(|k| k.cal) else { continue };
        compare(cal, id, k.as_ref().filter(|k| k.state != store::Sync::Gone).and_then(read).as_deref(), will.and_then(read).as_deref());
    }
}

fn read(k: &Kept) -> Option<Rc<Item>> {
    Item::read(&k.text).map(Rc::new)
}

/// Something was made, changed or deleted: whoever is asked hears of it.
pub fn changed(d: &Done) {
    for id in &d.undo.made {
        let k = store::with(|c| store::kept(c, *id)).flatten();
        if let Some(k) = k {
            compare(k.cal, *id, None, read(&k).as_deref());
        }
    }
    for was in &d.undo.was {
        let now = store::with(|c| store::kept(c, was.id)).flatten().filter(|k| k.state != store::Sync::Gone);
        compare(was.cal, was.id, read(was).as_deref(), now.as_ref().and_then(read).as_deref());
    }
}

fn compare(cal: i64, id: i64, was: Option<&Item>, now: Option<&Item>) {
    let accounts = room::accounts();
    let Some(k) = store::with(|c| store::calendar(c, cal)).flatten() else { return };
    let any = |i: &Item| i.events.iter().any(|e| !e.guests.is_empty());
    let copy = now.or(was).is_some_and(|i| i.copied().is_some());
    if told_by_server(&k, &accounts) && !copy || !was.is_some_and(any) && !now.is_some_and(any) {
        return;
    }
    let Some(s) = agenda::sender() else { return };
    let mails = s.addresses();
    let me = room::me(&accounts, &k);
    let host = now.or(was).and_then(|i| i.events.iter().find_map(|e| e.host.clone()));
    // an event of somebody else's is theirs to tell
    if mails.is_empty() || host.as_ref().is_some_and(|h| !me.iter().any(|m| h.is(m))) {
        return;
    }
    let from = from(&mails, host.as_ref().map_or("", |h| &h.email));
    let all = |i: Option<&Item>| -> Vec<Guest> {
        let mut v: Vec<Guest> = vec![];
        for g in i.iter().flat_map(|i| &i.events).flat_map(|e| &e.guests) {
            if !g.email.is_empty() && !me.iter().any(|m| g.is(m)) && !v.iter().any(|x| x.is(&g.email)) {
                v.push(g.clone());
            }
        }
        v
    };
    let (before, after) = (all(was), all(now));
    let to = |v: &[Guest]| v.iter().map(|g| (g.name.clone(), g.email.clone())).collect::<Vec<_>>();
    let gone: Vec<Guest> = before.iter().filter(|g| !after.iter().any(|a| a.is(&g.email))).cloned().collect();
    if let Some(i) = was.filter(|_| !gone.is_empty()) {
        let e = &i.events[0];
        let ics = letters::cancel(i, &gone);
        hold(id, false, Letter { from: from.clone(), to: to(&gone), subject: format!("Cancelled: {}", short(&e.title)), words: format!("This is off.\n\n{}", letters::words(e, "")), ics, method: "CANCEL" });
    }
    let Some(i) = now.filter(|_| !after.is_empty()) else { return };
    if was.is_some_and(|w| !letters::differs(w, i)) {
        return;
    }
    let e = i.main().unwrap_or(&i.events[0]);
    let repeats = e.rule.as_ref().zip(e.start).map(|(r, s)| r.words(s.naive())).unwrap_or_default();
    let new = before.is_empty();
    let subject = format!("{}: {}, {}", if new { "Invitation" } else { "Changed" }, short(&e.title), letters::when(e));
    hold(id, new, Letter { from, to: to(&after), subject, words: letters::words(e, &repeats), ics: letters::request(i), method: "REQUEST" });
}

/// Your answer was put in: the one who asked hears of it.
pub fn answered(d: &Done, say: Answer) {
    let Some(was) = d.undo.was.first() else { return };
    let accounts = room::accounts();
    let Some(k) = store::with(|c| store::calendar(c, was.cal)).flatten() else { return };
    let Some(f) = room::found(&d.key) else { return };
    if told_by_server(&k, &accounts) && f.item.copied().is_none() {
        return;
    }
    let which = f.occ.as_ref().map_or(0, |o| o.which);
    tell_host(was.id, &f.item, which, &room::me(&accounts, &k), say);
}

/// Writes the answer. False: nobody can be told from here.
fn tell_host(id: i64, it: &Item, which: usize, me: &[String], say: Answer) -> bool {
    let e = &it.events[which];
    let (Some(host), Some(mine)) = (e.host.clone(), e.guests.iter().find(|g| me.iter().any(|m| g.is(m))).cloned()) else { return false };
    let mails = addresses();
    if mails.is_empty() || host.email.is_empty() {
        toast::say(&format!("Your answer is in the calendar. {} hasn't been told: there's no mail account to write from", host.shown()));
        return false;
    }
    let (word, line) = match say {
        Answer::Yes => ("Accepted", "I'm coming."),
        Answer::Maybe => ("Maybe", "I may come."),
        _ => ("Declined", "I can't come."),
    };
    hold(id, false, Letter {
        from: from(&mails, &mine.email),
        to: vec![(host.name.clone(), host.email.clone())],
        subject: format!("{word}: {}", short(&e.title)),
        words: format!("{line}\n\n{}", letters::words(&Event { notes: String::new(), ..e.clone() }, "")),
        ics: letters::reply(it, which, &mine, say),
        method: "REPLY",
    });
    true
}

// ── what a mail brought ─────────────────────────────────────────────────────

pub struct Desk;

/// The addresses that are yours: the mail's, and the calendars'.
fn all_mine(me: &[String]) -> Vec<String> {
    let mut v = me.to_vec();
    v.extend(room::accounts().into_iter().flat_map(|a| a.mine));
    v.extend(addresses());
    v
}

/// The copy that's in a calendar, one that can be changed before one that can't.
fn here(uid: &str) -> Option<(Kept, Rc<Item>)> {
    let k = store::with(|c| store::by_uid(c, uid)).unwrap_or_default().into_iter().next()?;
    let i = store::item(k.id, k.rev, &k.text)?;
    Some((k, i))
}

fn key_of(k: &Kept, i: &Item, day: Option<super::time::When>) -> String {
    let d = day.filter(|_| i.repeats()).map(|w| super::event::key(&w)).unwrap_or_default();
    format!("{}|{d}", k.id)
}

impl agenda::Keeper for Desk {
    fn look(&self, ics: &str, me: &[String], sender: &str) -> Option<Look> {
        let inv = letters::read(ics)?;
        let e = inv.event();
        if e.task {
            return None;
        }
        let p = prefs::get();
        let s = e.start?;
        let (from, to, whole) = room::times_of(e);
        let me = all_mine(me);
        let there = here(&e.uid);
        let mut l = Look { title: e.title.clone(), when: views::when_words(from, to, whole, p.twelve, true), place: e.place.clone(), ..Default::default() };
        if let Some((r, s)) = e.rule.as_ref().zip(e.start) {
            l.when = format!("{}. {}", l.when, r.words(s.naive()));
        }
        if let Some((k, _)) = &there {
            l.there = true;
            l.calendar = room::cals().into_iter().find(|c| c.id == k.cal).map(|c| c.name).unwrap_or_default();
        }
        if let Some(g) = inv.reply() {
            l.note = format!("{} {}", g.shown(), match g.answer {
                Answer::Yes => "is coming",
                Answer::Maybe => "may come",
                Answer::No => "isn't coming",
                Answer::Waiting => "hasn't decided",
            });
            let (k, i) = there?;
            // the time is the calendar's: what comes back with an answer may be any
            let occ = inv.one_day().and_then(|d| i.occ(&super::event::key(&d)));
            let now = occ.as_ref().map(|o| i.as_shown(o)).or(i.main().cloned()).unwrap_or_else(|| i.events[0].clone());
            let (from, to, whole) = room::times_of(&now);
            (l.title, l.when, l.place) = (now.title.clone(), views::when_words(from, to, whole, p.twelve, true), now.place.clone());
            let was = now.guests.iter().find(|x| x.is(&g.email))?.answer;
            l.old = older(&inv, &i);
            l.noted = was == g.answer;
            // the first answer of the one it's from; another is asked about, because an
            // older mail may be looked at after a newer one
            let fixed = store::with(|c| store::calendar(c, k.cal)).flatten().is_none_or(|c| c.fixed);
            if was == Answer::Waiting && !l.noted && !l.old && !fixed && g.is(sender) {
                l.noted = true;
                let (ics, me) = (ics.to_string(), me.clone());
                slint::Timer::single_shot(std::time::Duration::ZERO, move || _ = letters::read(&ics).map(|inv| take(&inv, &me, None)));
            }
            return Some(l);
        }
        l.off = letters::off(&inv);
        let mine = |e: &Event| store::my_answer(e, &me);
        let host_is_me = e.host.as_ref().is_some_and(|h| me.iter().any(|m| h.is(m)));
        l.host = e.host.as_ref().map(|h| h.email.clone()).unwrap_or_default();
        l.asks = !l.off && inv.method == "REQUEST" && mine(e).is_some() && !host_is_me;
        if let Some((_, i)) = &there {
            // the same day of it, or the whole
            let old = inv.one_day().and_then(|d| i.events.iter().find(|x| x.rid.as_ref().map(super::event::key) == Some(super::event::key(&d)))).or(i.main()).unwrap_or(&i.events[0]);
            l.answer = match mine(old) {
                Some(Answer::Yes) => "yes",
                Some(Answer::Maybe) => "maybe",
                Some(Answer::No) => "no",
                _ => "",
            };
            let same = |a: &Event, b: &Event| a.start.map(|s| s.at()) == b.start.map(|s| s.at()) && a.end.map(|s| s.at()) == b.end.map(|s| s.at()) && a.place == b.place && a.title == b.title;
            l.old = older(&inv, i);
            l.changed = !l.off && !l.old && inv.one_day().is_none() && !same(old, e);
            if l.changed && old.start.map(|s| s.at()) != e.start.map(|s| s.at()) {
                let (from, to, whole) = room::times_of(old);
                l.was = views::when_words(from, to, whole, p.twelve, true);
            }
            (l.asks, l.off) = (l.asks && !l.old, l.off && !l.old);
        }
        if !l.off && !l.old && !whole && s.at() > time::now() - 86_400 {
            // over what's here, but not over itself
            let but = there.as_ref().map(|(k, i)| key_of(k, i, inv.one_day().or(Some(s)))).unwrap_or_else(|| "0|".into());
            let w = room::clash_words(&but, from, to);
            l.clash = !w.is_empty();
            l.day = if w.is_empty() { "You're free then".into() } else { w };
        }
        Some(l)
    }

    fn put(&self, ics: &str, me: &[String], say: Option<Say>, done: agenda::Done) {
        let Some(inv) = letters::read(ics) else { return done(Err("It can't be read.".into())) };
        let answer = say.map(|s| match s {
            Say::Yes => Answer::Yes,
            Say::Maybe => Answer::Maybe,
            Say::No => Answer::No,
        });
        done(take(&inv, me, answer));
    }

    fn open(&self, ics: &str) {
        let Some(inv) = letters::read(ics) else { return };
        match here(&inv.event().uid) {
            Some((k, i)) => nav::go(&format!("calendar:event:{}", key_of(&k, &i, inv.one_day().or(inv.event().start)))),
            None => {
                if let Some(s) = inv.event().start {
                    nav::go(&format!("calendar:day:{}", s.local().date().format("%Y-%m-%d")));
                }
            }
        }
    }
}

/// The calendar has heard something newer than this.
fn older(inv: &letters::Invite, i: &Item) -> bool {
    let day = inv.one_day();
    inv.item.sequence(day.as_ref()) < i.sequence(day.as_ref())
}

fn take(inv: &letters::Invite, me: &[String], say: Option<Answer>) -> Result<String, String> {
    let e = inv.event();
    let me_all = all_mine(me);
    let there = here(&e.uid);
    let lost = || "The calendar couldn't be opened.".to_string();
    if let Some((k, _)) = &there {
        let cal = store::with(|c| store::calendar(c, k.cal)).flatten().ok_or_else(lost)?;
        if cal.fixed {
            return Err(format!("It's in {}, which can only be read.", cal.name));
        }
    }
    if inv.reply().is_none() && there.as_ref().is_some_and(|(_, i)| older(inv, i)) {
        return Err("It has changed since this mail.".into());
    }
    // somebody answered you
    if let Some(g) = inv.reply() {
        let (k, i) = there.ok_or("It isn't in your calendar any more.")?;
        let occ = inv.one_day().and_then(|d| i.occ(&super::event::key(&d)));
        let it = i.answered(std::slice::from_ref(&g.email), g.answer, occ.as_ref());
        store::with(|c| store::change(c, k.id, &it)).ok_or_else(lost)?;
        let words = format!("{}: {}", g.shown(), match g.answer {
            Answer::Yes => "coming",
            Answer::Maybe => "maybe",
            Answer::No => "not coming",
            Answer::Waiting => "not decided",
        });
        room::did(&words, Undo { was: vec![k], made: vec![] });
        return Ok(words);
    }
    if letters::off(inv) {
        let (k, i) = there.ok_or("It isn't in your calendar.")?;
        let reach = if inv.one_day().is_some() { Reach::This } else { Reach::All };
        let d = store::with(|c| deeds::remove(c, &key_of(&k, &i, inv.one_day()), reach)).flatten().ok_or_else(lost)?;
        room::did(&format!("Took out {}", short(&e.title)), d.undo);
        return Ok("Taken out of the calendar".into());
    }
    let new = there.is_none();
    let (d, id, cal) = match there {
        Some((k, i)) => {
            let it = letters::joined(&i, &inv.item);
            // an answer that was given stays when only words have changed
            let it = match store::my_answer(&i.events[0], &me_all) {
                Some(a) if a != Answer::Waiting && say.is_none() => it.answered(&me_all, a, None),
                _ => it,
            };
            store::with(|c| store::change(c, k.id, &it)).ok_or_else(lost)?;
            let id = k.id;
            let cal = k.cal;
            (Done { undo: Undo { was: vec![k], made: vec![] }, key: format!("{id}|") }, id, cal)
        }
        None => {
            // the calendar of the address that was asked, else where new things go
            let accounts = room::accounts();
            let cal = room::cals()
                .iter()
                .filter(|k| k.takes(false) && !k.account.is_empty())
                .find(|k| {
                    let a = accounts.iter().find(|a| a.id == k.account).map(|a| a.mine.clone()).unwrap_or_default();
                    let whose = if k.whose.is_empty() { a } else { vec![k.whose.clone()] };
                    whose.iter().any(|w| e.guests.iter().any(|g| g.is(w)))
                })
                .map(|k| k.id);
            let cal = match cal {
                Some(k) => k,
                None => store::with(|c| deeds::home(c, prefs::get().usual, false)).ok_or_else(lost)?,
            };
            let d = store::with(|c| deeds::put(c, cal, &inv.item)).ok_or_else(lost)?;
            let id = d.undo.made.first().copied().unwrap_or(0);
            (d, id, cal)
        }
    };
    if let Some(say) = say {
        let k = store::with(|c| store::kept(c, id)).flatten().ok_or_else(lost)?;
        let i = store::item(k.id, k.rev, &k.text).ok_or_else(lost)?;
        let occ = inv.one_day().and_then(|d| i.occ(&super::event::key(&d)));
        let it = i.answered(&me_all, say, occ.as_ref());
        store::with(|c| store::change(c, id, &it)).ok_or_else(lost)?;
        let accounts = room::accounts();
        let k = store::with(|c| store::calendar(c, cal)).flatten().unwrap_or_default();
        // Google and Microsoft don't answer for something that's only just put in
        let server = told_by_server(&k, &accounts) && it.copied().is_none() && (!new || accounts.iter().any(|a| a.id == k.account && a.kind == Kind::Caldav));
        if !server {
            let which = occ.as_ref().map_or(0, |o| it.events.iter().position(|e| e.rid == o.rid).unwrap_or(0));
            tell_host(id, &it, which, &me_all, say);
        }
    }
    let name = store::with(|c| store::calendar(c, cal)).flatten().map(|k| k.name).unwrap_or_default();
    let words = match say {
        Some(Answer::Yes) => "You're going".to_string(),
        Some(Answer::Maybe) => "You may go".into(),
        Some(Answer::No) => "You're not going".into(),
        _ if new => format!("Put in {name}"),
        _ => format!("Brought up to date in {name}"),
    };
    room::did(&words, d.undo);
    Ok(words)
}

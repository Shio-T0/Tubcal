//! Keeping in step with the servers: a thread for each account and one for the
//! calendars that are only read from an address. Your changes go out a few seconds
//! after you make them; what's new there is looked for every few minutes.

use super::net::Trouble;
use super::store::{self, Account, Cal, Kind, Sync};
use super::sync::{self, Remote};
use super::{oauth, time};
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// What the pages are told.
#[derive(Clone, Debug)]
pub enum News {
    /// Something in the calendars is different.
    Changed,
    /// An account is being looked at, or no longer.
    Busy(String, bool),
    /// An account's state is different: signed out, in trouble, or well again.
    Accounts,
    /// A server wouldn't have a change of yours: the event, and why.
    Refused(i64, String),
}

type Tell = Box<dyn Fn(News) + Send + std::marker::Sync>;
static TELL: OnceLock<Tell> = OnceLock::new();

pub fn on_news(f: Tell) {
    let _ = TELL.set(f);
}

fn tell(n: News) {
    if let Some(f) = TELL.get() {
        f(n);
    }
}

#[derive(Default, Clone)]
struct Order {
    /// Look now, whatever the clock says.
    look: bool,
    /// And ask for the list of calendars too.
    whole: bool,
    /// There may be something to send.
    send: bool,
    stop: bool,
    running: bool,
    /// It's at it.
    busy: bool,
}

static ORDERS: Mutex<Option<HashMap<String, Order>>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();
/// Minutes between looks; 0 only when asked.
static EVERY: Mutex<i64> = Mutex::new(5);
/// Nothing's looked for by the clock meanwhile; what's asked for is done.
static RESTING: AtomicBool = AtomicBool::new(false);

/// The calendars read from an address, as if they were an account.
pub const FEEDS: &str = "feeds";

fn orders<T>(f: impl FnOnce(&mut HashMap<String, Order>) -> T) -> T {
    let mut o = ORDERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(o.get_or_insert_with(HashMap::new))
}

pub fn set_every(mins: i64) {
    *EVERY.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = mins;
    WAKE.notify_all();
}

/// Tubcal on a phone isn't on the screen, or it is again.
#[cfg(phone)]
pub fn rest(on: bool) {
    RESTING.store(on, Ordering::Relaxed);
    WAKE.notify_all();
}

/// Waits until everything that was asked for is done, or for `most`.
#[cfg(phone)]
pub fn settle(most: Duration) {
    let until = std::time::Instant::now() + most;
    while orders(|o| o.values().any(|x| x.running && (x.busy || x.look || x.send))) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Starts what isn't running yet: at the start, and after an account is added.
pub fn start(accounts: &[Account]) {
    for id in accounts.iter().map(|a| a.id.clone()).chain([FEEDS.to_string()]) {
        let new = orders(|o| {
            let x = o.entry(id.clone()).or_default();
            let new = !x.running;
            x.running = true;
            x.stop = false;
            new
        });
        if new {
            let name = id.clone();
            if std::thread::Builder::new().name("calendar".into()).spawn(move || run(&id)).is_err() {
                orders(|o| o.entry(name).or_default().running = false);
            }
        }
    }
}

pub fn stop(id: &str) {
    orders(|o| {
        if let Some(x) = o.get_mut(id) {
            x.stop = true;
        }
    });
    WAKE.notify_all();
}

/// Looks at one account, or at all of them.
pub fn look(id: Option<&str>, whole: bool) {
    orders(|o| {
        for (k, x) in o.iter_mut() {
            if id.is_none_or(|i| i == k) {
                x.look = true;
                x.whole |= whole;
            }
        }
    });
    WAKE.notify_all();
}

/// Something of yours changed: it goes out once it can't be undone any more.
pub fn poke() {
    orders(|o| o.values_mut().for_each(|x| x.send = true));
    WAKE.notify_all();
}

fn run(id: &str) {
    let Ok(c) = store::open() else {
        orders(|o| o.entry(id.into()).or_default().running = false);
        return;
    };
    let mut last = 0;
    let mut last_list = 0;
    let mut fails = 0u32;
    loop {
        orders(|o| o.entry(id.into()).or_default().busy = false);
        let kind = store::account(&c, id).map(|a| a.kind);
        // Notion gives everything each time, and a published calendar seldom changes
        let step = || match (*EVERY.lock().unwrap_or_else(std::sync::PoisonError::into_inner), kind) {
            _ if RESTING.load(Ordering::Relaxed) => i64::MAX / 16,
            (0, _) => i64::MAX / 16,
            (every, Some(Kind::Notion)) => (every * 60).max(600),
            (every, None) => (every * 60).max(3600),
            (every, _) => every * 60,
        };
        let next = |last: i64, fails: u32| last + step() * i64::from(1 + fails.min(5));
        let order = {
            let mut o = ORDERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            loop {
                let x = o.get_or_insert_with(HashMap::new).entry(id.to_string()).or_default();
                if x.stop || x.look || x.send || time::now() >= next(last, fails) {
                    let got = x.clone();
                    (x.look, x.whole, x.send, x.busy) = (false, false, false, true);
                    if x.stop {
                        x.running = false;
                    }
                    break got;
                }
                // a computer that slept wakes up to a clock that went on: look at it now and then
                let left = (next(last, fails) - time::now()).clamp(1, 60) as u64;
                (o, _) = WAKE.wait_timeout(o, Duration::from_secs(left)).unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        };
        if order.stop {
            return;
        }
        let due = order.look || time::now() >= next(last, fails);
        if id == FEEDS {
            if due {
                feeds(&c, order.look);
                last = time::now();
            }
            continue;
        }
        let Some(a) = store::account(&c, id) else {
            orders(|o| o.entry(id.into()).or_default().running = false);
            return;
        };
        if order.send && !due {
            // only once the last change has had its time to be undone
            loop {
                let first = store::next_out(&c, id);
                let left = first - time::now();
                if first == 0 || left <= 0 {
                    break;
                }
                std::thread::sleep(Duration::from_secs(left.clamp(1, store::HOLD) as u64));
                if orders(|o| o.get(id).is_none_or(|x| x.stop)) {
                    break;
                }
            }
        }
        if a.shut && !order.look {
            last = time::now();
            continue;
        }
        let list = due && (order.whole || last_list == 0 || time::now() - last_list > 3600);
        tell(News::Busy(id.into(), true));
        let went = pass(&c, &a, due, list);
        tell(News::Busy(id.into(), false));
        match went {
            Ok(()) => {
                fails = 0;
                if list {
                    last_list = time::now();
                }
            }
            Err(_) => fails += 1,
        }
        if due {
            last = time::now();
        }
    }
}

/// One round with an account: what's yours goes out first, then what's new comes in.
pub fn pass(c: &Connection, a: &Account, look: bool, list: bool) -> Result<(), Trouble> {
    let went = sync::of(a).and_then(|r| round(c, r.as_ref(), a, look, list));
    let before = (a.trouble.clone(), a.shut);
    let (trouble, shut) = match &went {
        Ok(()) => (String::new(), false),
        Err(Trouble::SignIn(w)) => (w.clone(), true),
        Err(e) => (e.words(), false),
    };
    store::edit_account(c, &a.id, |x| {
        (x.trouble, x.shut) = (trouble.clone(), shut);
        if went.is_ok() && look {
            x.looked = time::now();
        }
    });
    if before != (trouble, shut) || a.looked == 0 {
        tell(News::Accounts);
    }
    went
}

pub fn round(c: &Connection, r: &dyn Remote, a: &Account, look: bool, list: bool) -> Result<(), Trouble> {
    if list {
        let theirs = r.calendars()?;
        let new = !store::calendars(c).iter().any(|k| k.account == a.id);
        store::set_calendars(c, &a.id, &theirs);
        if new {
            store::once_only(c, a);
        }
        tell(News::Changed);
    }
    send(c, r, a)?;
    if !look {
        return Ok(());
    }
    let mut worst = None;
    for cal in store::calendars(c).into_iter().filter(|k| k.account == a.id && !k.off) {
        if orders(|o| o.get(&a.id).is_some_and(|x| x.stop)) {
            break;
        }
        match look_at(c, r, &cal) {
            Ok(()) => {}
            Err(e @ (Trouble::SignIn(_) | Trouble::Away(_))) => {
                store::looked(c, cal.id, None, "");
                worst = Some(e);
                break;
            }
            Err(e) => {
                // this one can't be read; the others can
                store::looked(c, cal.id, None, &e.words());
                tell(News::Accounts);
            }
        }
    }
    worst.map_or(Ok(()), Err)
}

fn look_at(c: &Connection, r: &dyn Remote, cal: &Cal) -> Result<(), Trouble> {
    let was = store::rev(c);
    let seen = store::mark(c);
    let token = match r.look(c, cal, seen) {
        Err(Trouble::Gone) if !cal.token.is_empty() => {
            // too long since the last look: from the start
            let fresh = Cal { token: String::new(), ..cal.clone() };
            r.look(c, &fresh, store::mark(c))?
        }
        t => t?,
    };
    store::looked(c, cal.id, Some(&token), "");
    if store::rev(c) > was + 2 {
        tell(News::Changed);
    }
    Ok(())
}

/// Sends what waits. A change that crossed with another is laid over it and sent again.
fn send(c: &Connection, r: &dyn Remote, a: &Account) -> Result<(), Trouble> {
    for k in store::waiting(c, &a.id, time::now()) {
        let Some(cal) = store::calendar(c, k.cal) else { continue };
        let mut k = k;
        for again in 0..4 {
            match r.send(c, &cal, &k) {
                Ok(()) => {
                    tell(News::Changed);
                    break;
                }
                Err(Trouble::Changed | Trouble::Gone) if again < 3 => match store::kept(c, k.id).filter(|n| n.state != Sync::Same) {
                    Some(n) => k = n,
                    None => break,
                },
                Err(Trouble::Refused(w)) => {
                    store::unsent(c, k.id, &w, true);
                    tell(News::Refused(k.id, w));
                    break;
                }
                Err(e @ (Trouble::Away(_) | Trouble::SignIn(_))) => {
                    store::unsent(c, k.id, "", false);
                    return Err(e);
                }
                Err(e) => {
                    store::unsent(c, k.id, &e.words(), true);
                    tell(News::Refused(k.id, e.words()));
                    break;
                }
            }
        }
    }
    Ok(())
}

fn feeds(c: &Connection, asked: bool) {
    for cal in store::calendars(c).into_iter().filter(|k| k.feed() && !k.off) {
        if !asked && time::now() - cal.looked < 3000 {
            continue;
        }
        let was = store::rev(c);
        if let Err(e) = sync::feed::look(c, &cal) {
            store::looked(c, cal.id, None, &e.words());
        }
        if store::rev(c) > was + 1 || !cal.trouble.is_empty() {
            tell(News::Changed);
        }
    }
}

/// An account goes: its thread ends, and what was kept to sign in goes. Off the
/// interface thread; `store::forget_account` takes the copies out.
pub fn forget_ways(id: &str) {
    stop(id);
    oauth::forget(id);
    oauth::SECRETS.forget(id, &oauth::WHATS);
}

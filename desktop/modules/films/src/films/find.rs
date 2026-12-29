//! What there is to play, looked up once and shared by a title's page and the
//! player's column. Kept in memory for ten minutes: some add-ons' addresses don't
//! last much longer.

use super::meta::Title;
use super::ways::{self, Look, Ways};
use super::{region_item, store};
use crate::player::ladder::Want;
use crate::{fmt, pool};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const KEPT: i64 = 600;

type Then = Box<dyn FnOnce(Rc<Ways>)>;

#[derive(Default)]
struct Entry {
    at: i64,
    ways: Option<Rc<Ways>>,
    title: Option<Title>,
    waiting: Vec<Then>,
    turn: u64,
}

thread_local! {
    static W: RefCell<(u64, HashMap<String, Entry>)> = RefCell::new(Default::default());
}

fn how() -> Look {
    let (archive, off) = store::read(|d| (d.archive, d.disable_p2p));
    let cap = match Want::from_setting(&crate::local::get("film_quality")) {
        Want::Max(h) => h,
        Want::Auto => 0,
    };
    Look { cap, peers: !off && crate::backend::movie::peers().is_some(), country: region_item(), archive }
}

/// What's known already.
pub fn now(plays: &str) -> Option<Rc<Ways>> {
    W.with(|w| w.borrow().1.get(plays).filter(|e| fmt::now() - e.at < KEPT)?.ways.clone())
}

/// What there is to play, now or once everybody asked has answered.
pub fn ways(plays: &str, title: Option<Title>, then: impl FnOnce(Rc<Ways>) + 'static) {
    if let Some(known) = now(plays) {
        then(known);
        return;
    }
    let looking = W.with(|w| {
        let mut w = w.borrow_mut();
        let e = w.1.entry(plays.to_string()).or_default();
        let looking = !e.waiting.is_empty();
        e.waiting.push(Box::new(then));
        e.title = title.or(e.title.take());
        looking
    });
    if !looking {
        look(plays);
    }
}

fn look(plays: &str) {
    let (turn, title) = W.with(|w| {
        let mut w = w.borrow_mut();
        w.0 += 1;
        let turn = w.0;
        let e = w.1.entry(plays.to_string()).or_default();
        e.turn = turn;
        e.ways = None;
        (turn, e.title.clone())
    });
    let (how, plays) = (how(), plays.to_string());
    pool::interactive(
        move || {
            let found = ways::look(&plays, title.as_ref(), &how);
            (plays, found)
        },
        move |(plays, found)| {
            let found = Rc::new(found);
            let waiting = W.with(|w| {
                let mut w = w.borrow_mut();
                let e = w.1.get_mut(&plays).filter(|e| e.turn == turn)?;
                e.at = fmt::now();
                e.ways = Some(found.clone());
                Some(std::mem::take(&mut e.waiting))
            });
            waiting.into_iter().flatten().for_each(|then| then(found.clone()));
        },
    );
}

/// Nothing found before counts any more. What somebody waits for is asked again.
pub fn forget() {
    let asked: Vec<String> = W.with(|w| {
        let mut w = w.borrow_mut();
        w.1.retain(|_, e| !e.waiting.is_empty());
        w.1.keys().cloned().collect()
    });
    asked.iter().for_each(|p| look(p));
}

/// Only this one again.
pub fn drop(plays: &str) {
    W.with(|w| w.borrow_mut().1.retain(|k, e| k != plays || !e.waiting.is_empty()));
}

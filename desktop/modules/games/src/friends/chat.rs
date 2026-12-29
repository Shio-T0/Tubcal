//! Games through the Chat module: a letter is an encrypted message in a
//! conversation you already have. The first one can be read there by anybody
//! with any Matrix program; the moves don't show.

use super::{came, invited, sit_down};
use crate::chess::game::{Foe, Game, new_id};
use crate::chess::letter::{self, Letter, News};
use crate::chess::{keep, table};
use crate::room;
use serde_json::Value;
use slint::Timer;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;
use tubcal_core::{fmt, nav, post, toast};

const ASKING: &str = "Would you like a game of chess? It opens in Tubcal, under Minigames.";
/// An invitation older than this isn't one any more.
const FRESH: i64 = 21 * 86_400;
/// How often conversations with a game in them are read again, in minutes.
const EVERY: u32 = 10;

struct Post;

thread_local! {
    static MINUTES: Cell<u32> = const { Cell::new(0) };
    /// When a letter was last written again because they'd missed one.
    static REPEATED: RefCell<HashMap<String, i64>> = RefCell::default();
}

pub fn init() {
    post::read(&Post);
}

pub fn start() {
    // Chat has its accounts to open first
    Timer::single_shot(Duration::from_secs(20), look_all);
}

pub fn minute() {
    let n = MINUTES.with(|m| {
        m.set(m.get() + 1);
        m.get()
    });
    if n % EVERY == 0 {
        look_all();
    }
}

/// Conversations are read again now and then: a letter whose key came late is
/// found that way.
fn look_all() {
    let mut talks: Vec<String> =
        keep::with(|k| k.games.iter().filter(|g| g.over.is_none()).filter_map(|g| if let Foe::Chat { talk, .. } = &g.foe { Some(talk.clone()) } else { None }).collect());
    talks.sort();
    talks.dedup();
    for t in talks {
        look(&t);
    }
    let lost: Vec<String> = keep::with(|k| k.games.iter().filter(|g| g.tie.lost).map(|g| g.id.clone()).collect());
    lost.iter().for_each(|id| once_more(id));
}

/// A letter that couldn't go out is tried again.
pub fn once_more(id: &str) {
    let Some(g) = keep::game(id).filter(|g| g.tie.lost) else { return };
    if let Foe::Chat { talk, .. } = &g.foe {
        // the first one is the invitation
        send(talk, &letter::again(&g, ""), (g.tie.sent == 1 && !g.tie.joined).then_some(ASKING));
    }
}

/// Says once that they haven't got it. It's written again later.
fn lose(id: &str, why: &str) {
    if keep::edit(id, |g| std::mem::replace(&mut g.tie.lost, true)) == Some(false) {
        toast::bad(format!("Your friend hasn’t got your last move. {why}").trim_end());
        table::reseat();
    }
}

pub fn look(talk: &str) {
    if let Some(c) = post::carrier() {
        c.look(talk);
    }
}

pub fn send(talk: &str, l: &Letter, words: Option<&str>) {
    let Some(c) = post::carrier() else {
        lose(&l.id, &format!("Chat is no longer installed on this {}.", crate::HERE));
        return;
    };
    let id = l.id.clone();
    let Ok(body) = serde_json::to_value(l) else { return };
    c.send(
        talk,
        body,
        words.map(str::to_string),
        Box::new(move |r| match r {
            Ok(()) => {
                if keep::edit(&id, |g| std::mem::take(&mut g.tie.lost)) == Some(true) {
                    table::reseat();
                }
            }
            Err(e) => lose(&id, &e),
        }),
    );
}

/// Asks somebody to a game, and says which it is.
pub fn invite(talk: &str, who: &str, name: &str, white: bool) -> String {
    let g = Game::new(new_id(), Foe::Chat { talk: talk.into(), who: who.into() }, letter::plain(name), white, fmt::now());
    let id = g.id.clone();
    keep::put(g);
    super::send(&id, Some(ASKING));
    id
}

fn read(l: &post::Letter) -> Option<Letter> {
    serde_json::from_value::<Letter>(l.body.clone()).ok().filter(letter::sound)
}

/// They're who you play this game with. The conversation may be another one by
/// now: you signed in again, or the two of you began a new one.
fn is_between(g: &Game, l: &post::Letter) -> bool {
    let Foe::Chat { talk, who } = &g.foe else { return false };
    if *who != l.who {
        return false;
    }
    if *talk != l.talk {
        keep::edit(&g.id, |g| g.foe = Foe::Chat { talk: l.talk.clone(), who: l.who.clone() });
    }
    true
}

fn as_game(l: &post::Letter, x: &Letter) -> Option<Game> {
    letter::invited(x, Foe::Chat { talk: l.talk.clone(), who: l.who.clone() }, letter::plain(&l.name), l.at)
}

impl post::Reader for Post {
    fn mine(&self, body: &Value) -> bool {
        body.get("game").and_then(Value::as_str) == Some("chess") && body.get("id").is_some_and(Value::is_string)
    }

    fn letter(&self, l: post::Letter) {
        let Some(x) = read(&l) else { return };
        let known = keep::game(&x.id);
        if l.mine {
            // you answered on another device: the game is there
            if known.is_some_and(|g| g.asked) {
                keep::drop_game(&x.id);
                room::relist();
            }
            return;
        }
        match known {
            Some(g) if is_between(&g, &l) => {
                let news = came(&x.id, &x);
                // they wrote something new without having read your last: once more
                if news.len() > 1 && news.contains(&News::Behind) {
                    let now = fmt::now();
                    let lately = REPEATED.with(|r| r.borrow().get(&x.id).is_some_and(|t| now - t < 120));
                    if !lately && let Some(g) = keep::game(&x.id) {
                        REPEATED.with(|r| r.borrow_mut().insert(x.id.clone(), now));
                        send(&l.talk, &letter::again(&g, ""), None);
                    }
                }
            }
            Some(_) => {}
            None => {
                if !keep::is_gone(&x.id)
                    && fmt::now() - l.at < FRESH
                    && let Some(g) = as_game(&l, &x)
                {
                    invited(g);
                }
            }
        }
    }

    fn unsent(&self, talk: &str, why: &str) {
        // the last one written there
        let last = keep::with(|k| k.games.iter().filter(|g| matches!(&g.foe, Foe::Chat { talk: t, .. } if t == talk)).max_by_key(|g| g.at).map(|g| g.id.clone()));
        if let Some(id) = last {
            lose(&id, why);
        }
    }

    fn label(&self) -> &'static str {
        "Open the board"
    }

    fn open(&self, l: post::Letter) {
        let Some(x) = read(&l) else { return };
        if keep::game(&x.id).is_some() {
            sit_down(&x.id);
            return;
        }
        if l.mine {
            toast::say(&format!("This game isn’t saved on this {}.", crate::HERE));
            return;
        }
        match as_game(&l, &x) {
            Some(g) if !keep::is_gone(&x.id) => {
                keep::put(g);
                sit_down(&x.id);
            }
            _ => {
                toast::say("That game has ended.");
                if table::shown().is_none() {
                    nav::go("chess");
                }
            }
        }
    }
}

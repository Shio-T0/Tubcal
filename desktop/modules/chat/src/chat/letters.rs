//! Carrying letters for the modules that have something to say to a friend
//! (`tubcal_core::post`): a chess move goes out as an encrypted message.

use super::*;
use crate::matrix::letters::{self, Letter};
use tubcal_core::post;

pub struct Us;

pub fn init() {
    post::carry(&Us);
}

pub fn start() {
    letters::want(post::anybody());
}

fn as_post(l: Letter) -> post::Letter {
    post::Letter { talk: list::key(&l.account, &l.room), who: l.sender, name: l.name, mine: l.mine, at: l.at, body: l.body }
}

pub fn came(all: Vec<Letter>) {
    all.into_iter().map(as_post).for_each(post::deliver);
}

pub fn unsent(account: &str, room: &str, why: &str) {
    post::unsent(&list::key(account, room), why);
}

/// What the button under a message says that has a letter with it.
pub fn label(m: &crate::matrix::talk::Message) -> &'static str {
    m.letter.as_ref().and_then(post::label).unwrap_or_default()
}

pub fn open(m: crate::matrix::talk::Message) {
    let (Some((account, room)), Some(body)) = (talk::place(), m.letter) else { return };
    post::open(post::Letter { talk: list::key(&account, &room), who: m.sender, name: m.name, mine: m.mine, at: m.at, body });
}

impl post::Carrier for Us {
    fn trouble(&self) -> Option<String> {
        let g = ui().global::<Chat>();
        if g.get_locked() {
            return Some("Chat is locked. Give it your passphrase first.".into());
        }
        if !g.get_trouble().is_empty() {
            return Some(g.get_trouble().into());
        }
        if ACCOUNTS.with(|m| m.row_count()) == 0 {
            return Some(if g.get_ready() { "You aren’t signed in to Chat yet. It needs a Matrix account, and so does your friend." } else { "Chat is still opening. Try again in a moment." }.into());
        }
        engine::lives().is_empty().then(|| "Chat isn’t connected yet. Try again in a moment.".into())
    }

    fn people(&self) -> Vec<post::Person> {
        let mut all: Vec<_> = list::cards().into_iter().filter(|c| c.direct && c.encrypted && c.invite.is_none() && c.moved.is_none() && c.joined == 2).collect();
        all.sort_by_key(|c| std::cmp::Reverse(c.at));
        all.into_iter().filter_map(|c| Some(post::Person { talk: list::key(&c.account, &c.id), who: c.other?, name: c.name })).collect()
    }

    fn send(&self, talk: &str, body: serde_json::Value, words: Option<String>, done: post::Done) {
        let Some((account, room)) = list::split(talk) else { return done(Err("That conversation isn’t there any more.".into())) };
        engine::ask(letters::send(account, room, body, words), done);
    }

    fn look(&self, talk: &str) {
        let Some((account, room)) = list::split(talk) else { return };
        engine::ask(letters::look(account, room), |r| {
            if let Ok(all) = r {
                came(all);
            }
        });
    }

    fn open(&self, talk: &str) {
        nav::go(&format!("chat:{talk}"));
    }
}

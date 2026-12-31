//! Invitations, between a mail and the Calendar. A mail with a calendar file in it
//! shows what the Calendar says of it (`card`), and is answered or put in from here
//! (`act`). `Post` sends what the Calendar has to tell others. The two meet in
//! `core/src/agenda.rs`; without the Calendar a mail only says what it's about.

use super::parse;
use super::store::{self, Msg};
use super::{account, accounts, invites, ss};
use crate::agenda::{self, Letter, Say};
use crate::{MailDate, toast};

/// The addresses of the account a mail came to.
fn mine(msg: &Msg) -> Vec<String> {
    account(&msg.account).map(|a| a.identities().into_iter().map(|i| i.address).collect()).unwrap_or_default()
}

pub fn card(ics: &str, msg: &Msg) -> Option<MailDate> {
    if ics.is_empty() {
        return None;
    }
    let c = agenda::keeper()?.look(ics, &mine(msg), &msg.from.addr)?.card(&msg.from.addr);
    Some(MailDate {
        known: true,
        head: ss(c.head),
        title: ss(c.title),
        when: ss(c.when),
        place: ss(c.place),
        day: ss(c.day),
        clash: c.clash,
        there: ss(c.there),
        answer: ss(c.answer),
        asks: c.asks,
        act: ss(c.act),
        note: ss(c.note),
    })
}

/// A press on the card.
pub fn act(id: i64, what: &str) {
    let got = store::with(|db| Some((store::msg(db, id)?, store::body(db, id)?))).flatten();
    let Some((msg, raw)) = got else { return };
    let (Some(k), Some(inv)) = (agenda::keeper(), parse::letter(&raw).invite) else { return };
    let say = match what {
        "open" => return k.open(&inv.ics),
        "yes" => Some(Say::Yes),
        "maybe" => Some(Say::Maybe),
        "no" => Some(Say::No),
        _ => None,
    };
    k.put(&inv.ics, &mine(&msg), say, Box::new(|r| {
        // what was done is said by the Calendar, with its Undo
        if let Err(e) = r {
            toast::bad(&e);
        }
        super::refresh_letters_soon();
    }));
}

pub struct Post;

impl agenda::Sender for Post {
    fn addresses(&self) -> Vec<String> {
        invites::addresses(&accounts())
    }

    fn send(&self, l: Letter) -> Result<(), String> {
        invites::send(&accounts(), &l)
    }
}

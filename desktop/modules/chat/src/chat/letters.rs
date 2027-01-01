//! Carrying letters for the modules that have something to say to a friend
//! (`tubcal_core::post`): a chess move goes out as an encrypted message, an anime as
//! a card in the conversation, and who's watching what from device to device.

use super::*;
use crate::matrix::letters::{self, Letter};
use crate::matrix::rooms::Card;
use crate::matrix::talk::Message;
use crate::matrix::whisper::{self, Whisper};
use crate::{ChatCard, ChatPress};
use tubcal_core::post::{self, Device};

pub struct Us;

pub fn init() {
    post::carry(&Us);
    let pen = ui().global::<Pen>();
    pen.on_give(|| {
        if let (Some(g), Some(t)) = (post::giver(), talk::place().and_then(|(a, r)| talk_of(&list::key(&a, &r)))) {
            g.give(t);
        }
    });
    tubcal_core::ui().global::<tubcal_core::Party>().on_crest_of(|who| crest::image(&who));
}

pub fn start() {
    letters::want(post::anybody());
    // the button where you write, when another module has something to send
    ui().global::<Pen>().set_gives(post::giver().map(|g| g.label()).unwrap_or_default().into());
}

fn address(account: &str, avatar: Option<&str>) -> String {
    avatar.map(|a| media::face(account, a)).unwrap_or_default()
}

fn as_post(l: Letter) -> post::Letter {
    post::Letter {
        talk: list::key(&l.account, &l.room),
        who: l.sender,
        name: l.name,
        face: address(&l.account, l.avatar.as_deref()),
        mine: l.mine,
        at: l.at,
        body: l.body,
        sealed: l.sealed,
        two: l.two,
    }
}

pub fn came(all: Vec<Letter>) {
    all.into_iter().map(as_post).for_each(post::deliver);
}

pub fn whispered(w: Whisper) {
    post::overheard(post::Whisper {
        talk: list::key(&w.account, &w.room),
        face: address(&w.account, w.avatar.as_deref()),
        from: Device { who: w.who, device: w.device },
        name: w.name,
        came: w.came,
        body: w.body,
    });
}

pub fn unsent(account: &str, room: &str, body: &serde_json::Value, why: &str) {
    post::unsent(&list::key(account, room), body, why);
}

/// The letter that comes with a message, as whoever reads it wants it.
fn letter(key: &str, m: &Message) -> Option<post::Letter> {
    let body = m.letter.clone()?;
    let (account, _) = list::split(key)?;
    let c = list::card(key);
    Some(post::Letter {
        talk: key.into(),
        who: m.sender.clone(),
        name: m.name.clone(),
        face: address(&account, m.avatar.as_deref()),
        mine: m.mine,
        at: m.at,
        body,
        sealed: c.as_ref().is_some_and(|c| c.encrypted),
        two: c.is_some_and(|c| c.direct && c.members <= 2),
    })
}

/// What the button under a message says that has a letter with it, and no card.
pub fn label(key: &str, m: &Message) -> &'static str {
    letter(key, m).as_ref().and_then(post::button).unwrap_or_default()
}

pub fn card(key: &str, m: &Message) -> Option<post::Card> {
    post::card(&letter(key, m)?)
}

/// What a message is called in a line: the card's title, if it has one.
pub fn title(key: &str, m: &Message) -> Option<String> {
    card(key, m).map(|c| format!("{}: {}", c.kind, c.title))
}

/// A card as it's drawn. Its words may be anybody's.
pub fn drawn(c: &post::Card) -> ChatCard {
    let clean = |s: &str| ss(crate::matrix::rooms::clean(s));
    ChatCard {
        shown: true,
        kind: clean(&c.kind),
        picture: images::get(&c.picture, images::Size::Thumb),
        picture_url: ss(&c.picture),
        round: c.round,
        title: clean(&c.title),
        line: clean(&c.line),
        state: clean(&c.state),
        live: c.live,
        note: ss(&c.note),
        buttons: model_rc(c.buttons.iter().map(|b| ChatPress { key: ss(&b.key), label: ss(&b.label), main: b.main }).collect()),
    }
}

pub fn open(m: Message) {
    press(m, None);
}

/// One of a card's buttons, the card itself (""), or the button under a letter.
pub fn press(m: Message, key: Option<&str>) {
    let Some(l) = talk::place().and_then(|(a, r)| letter(&list::key(&a, &r), &m)) else { return };
    match key {
        Some(k) => post::press(l, k),
        None => post::open(l),
    }
}

/// You can say something there.
fn open_to(c: &Card) -> bool {
    !c.space && c.invite.is_none() && c.moved.is_none() && c.joined > 1
}

fn as_talk(c: &Card) -> post::Talk {
    post::Talk { talk: list::key(&c.account, &c.id), name: c.name.clone(), direct: c.direct, sealed: c.encrypted }
}

pub fn talk_of(key: &str) -> Option<post::Talk> {
    list::card(key).map(|c| as_talk(&c))
}

/// Every conversation something can be sent to, the latest first.
pub fn places() -> Vec<Card> {
    let mut all: Vec<_> = list::cards().into_iter().filter(open_to).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    all
}

impl post::Carrier for Us {
    fn trouble(&self) -> Option<String> {
        let g = ui().global::<Chat>();
        if g.get_locked() {
            return Some("Chat is locked. Enter your passphrase first.".into());
        }
        if !g.get_trouble().is_empty() {
            return Some(g.get_trouble().into());
        }
        if ACCOUNTS.with(|m| m.row_count()) == 0 {
            return Some(if g.get_ready() { "Sign in to Chat first. You and your friend both need a Matrix account." } else { "Chat is still opening. Try again in a moment." }.into());
        }
        engine::lives().is_empty().then(|| "Chat isn’t connected yet. Try again in a moment.".into())
    }

    fn people(&self) -> Vec<post::Person> {
        places()
            .into_iter()
            .filter(|c| c.direct && c.encrypted && c.joined == 2)
            .filter_map(|c| Some(post::Person { talk: list::key(&c.account, &c.id), who: c.other?, name: c.name }))
            .collect()
    }

    fn send(&self, talk: &str, body: serde_json::Value, words: Option<String>, done: post::Done) {
        let Some((account, room)) = list::split(talk) else { return done(Err("That conversation is no longer here.".into())) };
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

    fn talks(&self) -> Vec<post::Talk> {
        places().iter().map(as_talk).collect()
    }

    fn share(&self, talk: &str, body: serde_json::Value, words: Option<String>, sealed: bool, done: post::Done) {
        let Some((account, room)) = list::split(talk) else { return done(Err("That conversation is no longer here.".into())) };
        engine::ask(letters::share(account, room, body, words, sealed), done);
    }

    fn me(&self, talk: &str) -> Option<Device> {
        let (who, device) = whisper::me(&list::split(talk)?.0)?;
        Some(Device { who, device })
    }

    fn whisper(&self, talk: &str, to: Vec<Device>, body: serde_json::Value, done: post::Said) {
        let Some((account, room)) = list::split(talk) else { return done(Err("That conversation is no longer here.".into())) };
        let to = to.into_iter().map(|d| (d.who, d.device)).collect();
        engine::ask(whisper::say(account, room, to, body), |r| done(r.map(|shut| shut.into_iter().map(|(who, device)| Device { who, device }).collect())));
    }

    fn pick(&self, parcel: post::Parcel) {
        pick::open(parcel);
    }

    fn beside(&self, talk: Option<&str>) {
        beside::follow(talk);
    }

    fn changed(&self) {
        talk::cards_changed();
    }
}

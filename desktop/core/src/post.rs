//! Letters from one person's Tubcal to another's. One module can carry them
//! (Chat, in a conversation you already have), others have something to say in
//! them (Minigames: a game's moves; Anime: a title, or an episode to watch
//! together). Neither knows the other: they meet here, and without a carrier
//! nothing is offered.
//!
//! A letter stays in the conversation. What only counts now goes as a whisper,
//! from one device to another, and is kept nowhere.

use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::time::Instant;

/// Somebody the carrier can reach.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    /// The conversation, in the carrier's own words. It's all that's needed to
    /// write there again.
    pub talk: String,
    /// Who they are, for good: "@anna:example.org".
    pub who: String,
    pub name: String,
}

/// A conversation something can be sent to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    pub talk: String,
    pub name: String,
    /// Between you and one other person.
    pub direct: bool,
    /// What's said there is encrypted.
    pub sealed: bool,
}

/// Somebody, on one device of theirs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Device {
    pub who: String,
    pub device: String,
}

/// A letter that came.
#[derive(Clone, Debug, Default)]
pub struct Letter {
    pub talk: String,
    pub who: String,
    pub name: String,
    /// Their picture, as an address `images` knows; "" without one.
    pub face: String,
    /// It's from an account of yours, on this device or another.
    pub mine: bool,
    /// When it was sent, in seconds.
    pub at: i64,
    pub body: Value,
    /// It came encrypted, from a device of whoever it says it's from.
    pub sealed: bool,
    /// Nobody else is in the conversation.
    pub two: bool,
}

/// Something said from one device to another.
#[derive(Clone, Debug)]
pub struct Whisper {
    pub talk: String,
    pub from: Device,
    pub name: String,
    pub face: String,
    /// When it got here.
    pub came: Instant,
    pub body: Value,
}

/// How a letter looks in the conversation, in place of its words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    /// What it is: "Anime", "Character", "Watch party".
    pub kind: String,
    /// An address `images` knows.
    pub picture: String,
    /// The picture is somebody's face, not a cover.
    pub round: bool,
    pub title: String,
    pub line: String,
    /// What's so now: "Waiting for someone to accept".
    pub state: String,
    /// It's going on at this moment.
    pub live: bool,
    /// What its sender wrote with it.
    pub note: String,
    pub buttons: Vec<Press>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Press {
    pub key: String,
    pub label: String,
    pub main: bool,
}

/// A number to choose with what's sent: which episode.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dial {
    pub label: String,
    pub value: i64,
    pub least: i64,
    pub most: i64,
}

/// Something to send, and the conversation is still to be chosen.
pub struct Parcel {
    /// "Share in Chat"
    pub heading: String,
    /// What the button says: "Send"
    pub button: String,
    pub card: Card,
    /// Only where messages are encrypted.
    pub sealed: bool,
    pub dial: Option<Dial>,
    /// Where it goes, what was written with it, and the number.
    pub send: Box<dyn Fn(&Talk, &str, i64)>,
}

pub type Done = Box<dyn FnOnce(Result<(), String>)>;
/// The devices it couldn't be said to.
pub type Said = Box<dyn FnOnce(Result<Vec<Device>, String>)>;

pub trait Carrier {
    /// What stands in the way: "Sign in to Chat first."
    fn trouble(&self) -> Option<String>;
    /// Everybody you have a conversation of two with, the latest first.
    fn people(&self) -> Vec<Person>;
    /// `words` is what anybody reading the conversation sees; a letter without
    /// them isn't shown there.
    fn send(&self, talk: &str, body: Value, words: Option<String>, done: Done);
    /// Look through the last of a conversation for letters, and hand each over
    /// again, the oldest first.
    fn look(&self, talk: &str);
    /// Show the conversation.
    fn open(&self, talk: &str);

    /// Every conversation you can write in, the latest first.
    fn talks(&self) -> Vec<Talk> {
        Vec::new()
    }
    /// As `send`, in groups too. Without `sealed` it may also go where messages
    /// aren't encrypted.
    fn share(&self, talk: &str, body: Value, words: Option<String>, _sealed: bool, done: Done) {
        self.send(talk, body, words, done);
    }
    /// You, in this conversation, on this device.
    fn me(&self, _talk: &str) -> Option<Device> {
        None
    }
    /// Said to these devices, encrypted, and only to those of people who are in the
    /// conversation.
    fn whisper(&self, _talk: &str, _to: Vec<Device>, _body: Value, done: Said) {
        done(Err("Chat can’t do that here.".into()));
    }
    /// Ask where it goes.
    fn pick(&self, _parcel: Parcel) {}
    /// Keep a conversation beside what plays (the `Party` global), or none.
    fn beside(&self, _talk: Option<&str>) {}
    /// Cards look different now.
    fn changed(&self) {}
}

pub trait Reader {
    /// Whether a letter's body is for this module.
    fn mine(&self, body: &Value) -> bool;
    fn letter(&self, letter: Letter);
    /// Your last letter there couldn't go out, and never will by itself.
    fn unsent(&self, talk: &str, why: &str);
    /// What the button says that opens it, in the conversation.
    fn label(&self) -> &'static str;
    /// The invitation was pressed, in the conversation.
    fn open(&self, letter: Letter);

    /// It also takes letters from groups, and ones that weren't encrypted
    /// (`Letter::sealed`).
    fn anywhere(&self) -> bool {
        false
    }
    /// How a letter looks. None: its words, and the button that opens it.
    fn card(&self, _letter: &Letter) -> Option<Card> {
        None
    }
    /// One of the card's buttons was pressed, or the card itself ("").
    fn press(&self, letter: Letter, _key: &str) {
        self.open(letter);
    }
    fn whisper(&self, _whisper: Whisper) {}
}

/// Somebody who has things to send, for the button where you write.
pub trait Giver {
    /// "Share from Anime"
    fn label(&self) -> &'static str;
    /// The button was pressed in this conversation.
    fn give(&self, to: Talk);
}

thread_local! {
    static CARRIER: Cell<Option<&'static dyn Carrier>> = const { Cell::new(None) };
    static READERS: RefCell<Vec<&'static dyn Reader>> = const { RefCell::new(Vec::new()) };
    static GIVER: Cell<Option<&'static dyn Giver>> = const { Cell::new(None) };
}

pub fn carry(carrier: &'static dyn Carrier) {
    CARRIER.with(|c| c.set(Some(carrier)));
}

pub fn read(reader: &'static dyn Reader) {
    READERS.with(|r| r.borrow_mut().push(reader));
}

pub fn give(giver: &'static dyn Giver) {
    GIVER.with(|g| g.set(Some(giver)));
}

pub fn carrier() -> Option<&'static dyn Carrier> {
    CARRIER.with(|c| c.get())
}

pub fn giver() -> Option<&'static dyn Giver> {
    GIVER.with(|g| g.get())
}

fn readers() -> Vec<&'static dyn Reader> {
    READERS.with(|r| r.borrow().clone())
}

fn reader(body: &Value) -> Option<&'static dyn Reader> {
    readers().into_iter().find(|r| r.mine(body))
}

/// Who reads this one, if it came the way they take them.
fn taker(l: &Letter) -> Option<&'static dyn Reader> {
    reader(&l.body).filter(|r| (l.sealed && l.two) || r.anywhere())
}

/// Somebody here reads letters at all.
pub fn anybody() -> bool {
    !readers().is_empty()
}

/// The words for opening a letter between two people, if somebody here can.
pub fn label(body: &Value) -> Option<&'static str> {
    reader(body).map(|r| r.label())
}

/// What the button says under a letter that has no card.
pub fn button(l: &Letter) -> Option<&'static str> {
    taker(l).map(|r| r.label())
}

pub fn card(l: &Letter) -> Option<Card> {
    taker(l)?.card(l)
}

pub fn press(l: Letter, key: &str) {
    if let Some(r) = taker(&l) {
        r.press(l, key);
    }
}

pub fn unsent(talk: &str, body: &Value, why: &str) {
    if let Some(r) = reader(body) {
        r.unsent(talk, why);
    }
}

pub fn deliver(l: Letter) {
    if let Some(r) = taker(&l) {
        r.letter(l);
    }
}

pub fn open(l: Letter) {
    if let Some(r) = taker(&l) {
        r.open(l);
    }
}

pub fn overheard(w: Whisper) {
    if let Some(r) = reader(&w.body) {
        r.whisper(w);
    }
}

/// Something cards are made of changed.
pub fn changed() {
    if let Some(c) = carrier() {
        c.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    thread_local! {
        static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    struct Of(&'static str, bool);

    impl Reader for Of {
        fn mine(&self, body: &Value) -> bool {
            body.get(self.0).is_some()
        }
        fn letter(&self, l: Letter) {
            HEARD.with(|h| h.borrow_mut().push(format!("{} {}", self.0, l.who)));
        }
        fn unsent(&self, _: &str, _: &str) {}
        fn label(&self) -> &'static str {
            self.0
        }
        fn open(&self, _: Letter) {}
        fn anywhere(&self) -> bool {
            self.1
        }
    }

    fn of(key: &str, sealed: bool, two: bool) -> Letter {
        Letter { who: "@a:x".into(), body: json!({ key: 1 }), sealed, two, ..Default::default() }
    }

    #[test]
    fn each_letter_goes_to_who_reads_it_and_only_the_way_they_take_it() {
        read(&Of("game", false));
        read(&Of("anime", true));
        deliver(of("game", true, true));
        deliver(of("game", true, false));
        deliver(of("game", false, true));
        deliver(of("anime", false, false));
        deliver(of("mail", true, true));
        assert_eq!(HEARD.with(|h| h.borrow().clone()), ["game @a:x", "anime @a:x"]);
        assert_eq!(button(&of("game", true, true)), Some("game"));
        assert_eq!(button(&of("game", true, false)), None);
    }
}

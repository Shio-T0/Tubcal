//! Letters from one person's Tubcal to another's. One module can carry them
//! (Chat, in a conversation the two already have), others have something to say
//! in them (Minigames: a game's moves). Neither knows the other: they meet here,
//! and without a carrier nothing is offered.

use serde_json::Value;
use std::cell::Cell;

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

/// A letter that came.
#[derive(Clone, Debug)]
pub struct Letter {
    pub talk: String,
    pub who: String,
    pub name: String,
    /// It's from an account of yours, on another device.
    pub mine: bool,
    /// When it was sent, in seconds.
    pub at: i64,
    pub body: Value,
}

pub type Done = Box<dyn FnOnce(Result<(), String>)>;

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
}

thread_local! {
    static CARRIER: Cell<Option<&'static dyn Carrier>> = const { Cell::new(None) };
    static READER: Cell<Option<&'static dyn Reader>> = const { Cell::new(None) };
}

pub fn carry(carrier: &'static dyn Carrier) {
    CARRIER.with(|c| c.set(Some(carrier)));
}

pub fn read(reader: &'static dyn Reader) {
    READER.with(|r| r.set(Some(reader)));
}

pub fn carrier() -> Option<&'static dyn Carrier> {
    CARRIER.with(|c| c.get())
}

fn reader(body: &Value) -> Option<&'static dyn Reader> {
    READER.with(|r| r.get()).filter(|r| r.mine(body))
}

/// Somebody here reads letters at all.
pub fn anybody() -> bool {
    READER.with(|r| r.get()).is_some()
}

/// The words for opening a letter, if somebody here can.
pub fn label(body: &Value) -> Option<&'static str> {
    reader(body).map(|r| r.label())
}

pub fn unsent(talk: &str, why: &str) {
    if let Some(r) = READER.with(|r| r.get()) {
        r.unsent(talk, why);
    }
}

pub fn deliver(letter: Letter) {
    if let Some(r) = reader(&letter.body) {
        r.letter(letter);
    }
}

pub fn open(letter: Letter) {
    if let Some(r) = reader(&letter.body) {
        r.open(letter);
    }
}

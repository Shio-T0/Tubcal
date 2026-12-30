//! Calls. One module knows who's in one and holds its keys (Chat, over Matrix);
//! another has the microphone, the camera, the screen and the window you see it in
//! (Calls). Neither knows the other: they meet here. Without the second, the first
//! can still say that somebody's calling.

use std::cell::Cell;
use std::sync::Arc;

/// A call you're about to be in, or have just answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    /// The conversation, in its room's own words: a route that opens it.
    pub key: String,
    pub name: String,
    /// Its picture, as an address the first module fetches.
    pub face: String,
    /// The mark drawn when there's no picture is made of this.
    pub mark: String,
    /// Between you and one other person.
    pub direct: bool,
    /// Others are in it already.
    pub going: bool,
    /// With the camera on.
    pub camera: bool,
    /// You've said yes already: nothing is asked again.
    pub at_once: bool,
    /// What's said and shown is encrypted from one device to the other.
    pub sealed: bool,
}

/// Somebody in the call, on one device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seat {
    pub id: String,
    /// "@anna:example.org"
    pub who: String,
    pub name: String,
    pub face: String,
    pub mine: bool,
    /// What the server that carries the sound may call them.
    pub names: Vec<String>,
    /// Why they and you can't hear each other, if so.
    pub trouble: String,
    /// Why there's no way to them. It only counts while they aren't there: the server
    /// you're on may be theirs too, under another name.
    pub far: String,
}

/// A connection to a server that carries the sound and the pictures.
#[derive(Clone, PartialEq)]
pub struct Way {
    pub id: u32,
    pub url: String,
    /// The pass. Never written down anywhere.
    pub pass: String,
    /// Yours goes out here. The others are only for hearing somebody.
    pub mine: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// Finding the server, and getting in.
    #[default]
    Joining,
    /// You're in, and the others' devices ring.
    Ringing,
    /// You're in, and nobody else is.
    Alone,
    On,
}

/// What the window asks of whoever knows the people. From any thread.
pub trait Line: Send + Sync {
    /// You pressed Call, or Join.
    fn join(&self);
    /// You left, or never went in.
    fn leave(&self);
    /// A connection ended for good, and wants a new pass.
    fn broken(&self, way: u32);
}

/// What the window and its microphone are told. From any thread.
pub trait Media: Send + Sync {
    fn stage(&self, stage: Stage);
    /// The server that carries the call, in words, once it's known.
    fn through(&self, server: String);
    fn seats(&self, seats: Vec<Seat>);
    fn way(&self, way: Way);
    fn unway(&self, id: u32);
    /// The key somebody's sound and pictures are encrypted with, by what the server calls them.
    fn key(&self, names: &[String], index: u8, key: &[u8]);
    /// Yours go out with this one from now on.
    fn seal_with(&self, index: u8);
    /// It ended, and why if that isn't plain.
    fn over(&self, why: Option<String>);
}

/// The module with the microphone. On the interface's thread.
pub trait Engine {
    /// A call's window opens. It asks first, unless you've said yes already.
    fn begin(&self, call: Call, line: Arc<dyn Line>) -> Arc<dyn Media>;
    /// The call there is, by its key.
    fn now(&self) -> Option<String>;
    /// The one there is comes to the front.
    fn show(&self);
    fn hang_up(&self);
    /// The whole window shows a call: nothing else belongs over it.
    fn covers(&self) -> bool;
    /// A key, while it covers the window.
    fn key(&self, text: &str, ctrl: bool) -> bool;
}

thread_local! {
    static ENGINE: Cell<Option<&'static dyn Engine>> = const { Cell::new(None) };
    static WATCH: Cell<Option<fn()>> = const { Cell::new(None) };
}

#[cfg(not(phone))]
thread_local! {
    static MARKS: Cell<Option<fn(&str) -> slint::Image>> = const { Cell::new(None) };
}

pub fn offer(engine: &'static dyn Engine) {
    ENGINE.with(|e| e.set(Some(engine)));
}

pub fn engine() -> Option<&'static dyn Engine> {
    ENGINE.with(|e| e.get())
}

/// Who can draw a mark for somebody without a picture (Chat's crests).
#[cfg(not(phone))]
pub fn draws_marks(how: fn(&str) -> slint::Image) {
    MARKS.with(|m| m.set(Some(how)));
}

#[cfg(not(phone))]
pub fn mark(of: &str) -> slint::Image {
    MARKS.with(|m| m.get()).map(|f| f(of)).unwrap_or_default()
}

/// Who wants to know when you're in a call, and when no more (Chat).
pub fn watch(f: fn()) {
    WATCH.with(|w| w.set(Some(f)));
}

/// The engine says that `now` may be another one.
pub fn changed() {
    if let Some(f) = WATCH.with(|w| w.get()) {
        f();
    }
}

/// The call you're in, by its key.
pub fn now() -> Option<String> {
    engine().and_then(|e| e.now())
}

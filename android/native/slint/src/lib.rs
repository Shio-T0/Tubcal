//! The little of Slint a room's own work leans on, without a window. Some of the
//! desktop's rooms keep all they do on the interface's thread and put what's to be
//! seen into properties and lists (Minigames). Here they find the same names: one
//! thread of the room's own instead of the window's (`run`), properties that notice
//! they were changed, and Kotlin draws what they hold (`Prop::news`).

mod lists;
mod props;
mod thread;

pub use lists::{Model, ModelRc, VecModel};
pub use props::{Call, ComponentHandle, Given, Global, Image, Prop, Shown};
pub use thread::{EventLoopError, Timer, TimerMode, ask, invoke_from_event_loop, run, spawn_local};

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

pub mod platform {
    /// The keys a room asks for by name. A keyboard can be joined to a phone too.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Key {
        Escape,
        Backspace,
        Tab,
        Return,
        Delete,
        LeftArrow,
        RightArrow,
        Home,
        End,
    }
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SharedString(Arc<str>);

impl SharedString {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl Default for SharedString {
    fn default() -> Self {
        SharedString("".into())
    }
}
impl Deref for SharedString {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl AsRef<str> for SharedString {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
impl From<&str> for SharedString {
    fn from(s: &str) -> Self {
        SharedString(s.into())
    }
}
impl From<String> for SharedString {
    fn from(s: String) -> Self {
        SharedString(s.into())
    }
}
impl From<&String> for SharedString {
    fn from(s: &String) -> Self {
        SharedString(s.as_str().into())
    }
}
impl PartialEq<str> for SharedString {
    fn eq(&self, o: &str) -> bool {
        &*self.0 == o
    }
}
impl PartialEq<&str> for SharedString {
    fn eq(&self, o: &&str) -> bool {
        &*self.0 == *o
    }
}
impl fmt::Display for SharedString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl fmt::Debug for SharedString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

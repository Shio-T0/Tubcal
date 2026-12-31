//! Between the mail and the calendar. A mail can hold an invitation: Mail shows it
//! and asks here what it's about and whether the time is free; the Calendar puts it
//! in and answers. An answer, or an invitation of your own, goes out as a mail when
//! the calendar's own server doesn't send it: that's asked of Mail.
//!
//! Neither module knows the other. They meet here, and without one of them nothing
//! is offered.

use std::cell::Cell;

/// What you say to an invitation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Say {
    Yes,
    Maybe,
    No,
}

/// An invitation, as it stands with your calendar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub title: String,
    pub when: String,
    pub place: String,
    /// How it falls on that day: "Nothing else then", "At the same time: Dentist".
    pub day: String,
    pub clash: bool,
    /// It's in the calendar already, and which.
    pub there: bool,
    pub calendar: String,
    /// "yes", "maybe", "no", or nothing yet.
    pub answer: &'static str,
    /// Somebody asks: it can be answered.
    pub asks: bool,
    /// The address the answer goes to.
    pub host: String,
    /// The one who asked has called it off.
    pub off: bool,
    /// It has changed since it was put in, and when it was until now.
    pub changed: bool,
    pub was: String,
    /// The calendar has a newer word on it than this.
    pub old: bool,
    /// What it says besides: somebody's answer to an invitation of yours, and whether
    /// the calendar has it.
    pub note: String,
    pub noted: bool,
}

/// What a mail shows of an invitation, and what can be done with it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Card {
    /// "INVITATION", "CANCELLED"…
    pub head: &'static str,
    pub title: String,
    pub when: String,
    pub place: String,
    pub day: String,
    pub clash: bool,
    /// The calendar it's in, if it is.
    pub there: String,
    pub answer: &'static str,
    pub asks: bool,
    /// What can be done besides an answer: "Take it out".
    pub act: &'static str,
    pub note: String,
}

impl Look {
    /// `from` wrote the mail it came in.
    pub fn card(self, from: &str) -> Card {
        let l = self;
        let (head, act) = if !l.note.is_empty() && !l.asks {
            ("ANSWER", if l.there && !l.noted && !l.old { "Note it in the calendar" } else { "" })
        } else if l.off {
            ("CANCELLED", if l.there { "Take it out" } else { "" })
        } else if l.old {
            ("INVITATION", "")
        } else if l.changed {
            ("CHANGED", if l.asks { "" } else { "Bring it up to date" })
        } else if l.asks {
            ("INVITATION", if l.there { "" } else { "Only add it" })
        } else {
            ("DATE", if l.there { "" } else { "Add to the calendar" })
        };
        let note = if l.old && !l.note.is_empty() {
            format!("{}. The event has changed since.", l.note)
        } else if l.old {
            "It has changed since this mail.".to_string()
        } else if !l.was.is_empty() {
            format!("In your calendar it's still {}.", l.was)
        } else if l.asks && !l.host.is_empty() && !l.host.eq_ignore_ascii_case(from) {
            // an answer that goes to somebody else than the one who wrote
            format!("Your answer goes to {}.", l.host)
        } else {
            l.note
        };
        Card {
            head,
            title: if l.title.trim().is_empty() { "No title".into() } else { l.title },
            when: l.when,
            place: l.place,
            day: l.day,
            clash: l.clash,
            there: l.calendar,
            // what was said to the old time isn't an answer to the new one
            answer: if l.changed { "" } else { l.answer },
            asks: l.asks,
            act,
            note,
        }
    }
}

pub type Done = Box<dyn FnOnce(Result<String, String>)>;

/// The Calendar.
pub trait Keeper {
    /// What an invitation's file is about. `me` are the addresses the mail was for,
    /// `from` who wrote it: a guest's first answer is noted by looking at it.
    fn look(&self, ics: &str, me: &[String], from: &str) -> Option<Look>;
    /// Puts it in, with an answer if there's one to give, and says what was done.
    /// `me` is the address that was asked: the answer goes out from it.
    fn put(&self, ics: &str, me: &[String], say: Option<Say>, done: Done);
    /// Shows it in the calendar.
    fn open(&self, ics: &str);
}

/// Something about a date that's to go out by mail.
#[derive(Clone, Debug)]
pub struct Letter {
    /// The address it's from: one of `Sender::addresses`.
    pub from: String,
    /// Names and addresses.
    pub to: Vec<(String, String)>,
    pub subject: String,
    pub words: String,
    /// The calendar file, and what it is: "REPLY", "REQUEST" or "CANCEL".
    pub ics: String,
    pub method: &'static str,
}

/// Mail.
pub trait Sender {
    /// Every address of yours a letter can be from.
    fn addresses(&self) -> Vec<String>;
    fn send(&self, letter: Letter) -> Result<(), String>;
}

thread_local! {
    static KEEPER: Cell<Option<&'static dyn Keeper>> = const { Cell::new(None) };
    static SENDER: Cell<Option<&'static dyn Sender>> = const { Cell::new(None) };
}

pub fn keep(keeper: &'static dyn Keeper) {
    KEEPER.with(|k| k.set(Some(keeper)));
}

pub fn send_by(sender: &'static dyn Sender) {
    SENDER.with(|s| s.set(Some(sender)));
}

pub fn keeper() -> Option<&'static dyn Keeper> {
    KEEPER.with(Cell::get)
}

pub fn sender() -> Option<&'static dyn Sender> {
    SENDER.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_mail_shows_of_it() {
        let asked = Look { title: "Tea".into(), asks: true, host: "ana@x.test".into(), ..Default::default() };
        let c = asked.clone().card("Ana@x.test");
        assert_eq!((c.head, c.act, c.note.as_str()), ("INVITATION", "Only add it", ""));
        assert_eq!(asked.clone().card("ben@x.test").note, "Your answer goes to ana@x.test.");
        let moved = Look { there: true, calendar: "Home".into(), answer: "yes", changed: true, was: "Monday".into(), ..asked.clone() }.card("ana@x.test");
        assert_eq!((moved.head, moved.answer, moved.there.as_str(), moved.note.as_str()), ("CHANGED", "", "Home", "In your calendar it's still Monday."));
        let off = Look { there: true, off: true, asks: false, ..asked }.card("ana@x.test");
        assert_eq!((off.head, off.act), ("CANCELLED", "Take it out"));
        let said = Look { there: true, note: "Ben is coming".into(), ..Default::default() }.card("ben@x.test");
        assert_eq!((said.head, said.act, said.title.as_str()), ("ANSWER", "Note it in the calendar", "No title"));
    }
}

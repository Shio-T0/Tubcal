//! A room with days in it, and what it can be asked to do to them. Nothing here is
//! done by asking: a `Plan` is shown to you, and only your yes keeps it.

use super::Found;

/// One day, as it's told.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    /// "Friday 1 January 2027 (tomorrow)".
    pub name: String,
    /// What's on, in order; `Found::words` is its hours and all that belongs to it.
    pub on: Vec<Found>,
    /// When nothing is on, in the hours of your day. Empty when it wasn't worked out.
    pub free: String,
}

/// What some words about time came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Days {
    /// What's to be said first: whether the hour that was asked for is free, and what
    /// was left out.
    pub text: String,
    pub days: Vec<Day>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum What {
    #[default]
    Add,
    Change,
    Delete,
    /// A task is done.
    Done,
}

/// Something to be done to a calendar, in a person's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Errand {
    pub what: What,
    /// What it's done to: a `Found::id`. Empty for something new.
    pub id: String,
    pub title: String,
    /// "tuesday 3pm", "every friday 18:00 to 19:00", "an hour later". Without it, the
    /// title may say when.
    pub when: String,
    pub place: String,
    pub notes: String,
    /// Something to do, not something that's on.
    pub task: bool,
    /// Which calendar, by its name.
    pub calendar: String,
    /// Who to invite: "Anna <anna@example.org>".
    pub with: Vec<String>,
    /// How long before it to be reminded: "30 minutes".
    pub remind: String,
    /// Every day of something that repeats, not only the next.
    pub every: bool,
    /// The question it came from. A model that worked out a date itself is held
    /// against the words that were said.
    pub said: String,
}

/// What it would come to, to be shown before it's done.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The room's own number for it.
    pub id: u64,
    pub what: What,
    /// What it's a plan for: "Event", "Task".
    pub kind: String,
    pub title: String,
    pub when: String,
    /// When it was, if that changes.
    pub was: String,
    /// The place, the calendar, whether it repeats.
    pub more: String,
    /// What to know before you say yes: what else is on then, who's told.
    pub warn: String,
    /// It as one short question: "Shall I add Dentist on Tuesday 5 January, 15:00?"
    pub question: String,
}

/// A room with days in it.
pub trait Planner {
    /// What's on when somebody says so: "tomorrow", "next week", "friday at 3". The
    /// words around it don't matter; without a time in them it's the days to come.
    fn days(&self, when: &str) -> Result<Days, String>;
    /// Whether the words have a day or an hour in them.
    fn timed(&self, words: &str) -> bool;
    /// The calendars something can be put in, by name.
    fn calendars(&self) -> Vec<String>;
    /// What a name could mean, the likeliest first. Those that fit just as well have
    /// the same `Found::score`.
    fn meant(&self, name: &str) -> Vec<Found>;
    /// What an errand comes to. Nothing is changed by it.
    fn plan(&self, errand: &Errand) -> Result<Plan, String>;
    /// You said yes. What was done, in a line.
    fn keep(&self, id: u64) -> Result<String, String>;
    /// Opens it in the room instead, to finish by hand.
    fn edit(&self, id: u64) -> Result<(), String>;
}

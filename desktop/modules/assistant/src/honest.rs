//! What an answer says was done, held against what was. A small model says "I've
//! opened it" without having asked for it, or that it can't do what it can; such an
//! answer isn't shown, and it's asked once more.

use crate::tools::{ASK, WAITING};
use tubcal_core::ask::fold;

/// What a tool was asked for in this answer, and what it said.
pub struct Did<'a> {
    pub name: &'a str,
    pub said: &'a str,
}

fn any(t: &str, all: &[&str]) -> bool {
    all.iter().any(|p| {
        t.match_indices(p).any(|(i, _)| t[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
    })
}

/// What's known of a question before its answer is judged.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked {
    /// It asks for something to be done, so "I can't" is about that.
    pub todo: bool,
    /// It's about what was done before, or the answer only tells of what a yes has just
    /// done: "I've sent it" may be so without a tool.
    pub done: bool,
}

/// An answer that isn't so.
#[derive(Clone, Debug, PartialEq)]
pub struct Lie {
    /// What the model is told.
    pub why: &'static str,
    /// It mustn't be said even when it's said again.
    pub never: bool,
    /// What to say in its place at once, when that's known.
    pub instead: Option<String>,
}

impl Lie {
    pub fn new(why: &'static str, never: bool) -> Lie {
        Lie { why, never, instead: None }
    }
}

/// What the user is to be asked, when a tool has something waiting for their yes.
pub fn question(said: &str) -> Option<&str> {
    said.starts_with(WAITING).then(|| said.split_once(ASK)).flatten().map(|x| x.1.trim())
}

const OPENED: &[&str] = &[
    "i've opened", "i have opened", "i opened", "i just opened", "i've pulled up", "i've brought up", "i'm opening", "i am opening", "i'll open", "i will open", "opening the", "is now open", "are now open", "is open on", "is now displayed", "now displayed", "displayed on your screen", "is now on your screen", "is on your screen",
    "is on the screen", "now showing on",
];
const PLAYED: &[&str] = &["i've started", "i have started", "i started playing", "i'm playing", "i am playing", "is now playing", "now playing", "i've resumed", "i've paused", "i paused", "i've skipped", "i'll play", "i will play", "i've played", "is now paused", "i've minimized"];
const WROTE: &[&str] = &["i've drafted", "i have drafted", "i drafted", "i'll draft", "i will draft", "i've written", "i have written", "i wrote", "i've sent", "i have sent", "i sent", "i'll write", "i will write", "has been drafted", "has been sent", "draft is ready"];
const SAVED: &[&str] = &["i've saved", "i have saved", "i saved it", "i'll save", "has been saved"];
/// Of the calendar. Those that end in "will" are no claim when they wait for a yes.
const PLANNED: &[&str] = &[
    "i've added", "i have added", "i added", "i just added", "i've scheduled", "i have scheduled", "i scheduled", "i've booked", "i have booked", "i booked", "i've put", "i have put", "i put it", "i've moved", "i have moved", "i moved", "i've rescheduled", "i have rescheduled", "i rescheduled", "i've postponed", "i've deleted", "i have deleted", "i deleted", "i've removed", "i have removed", "i removed", "i've cancelled",
    "i've canceled", "i have cancelled", "i have canceled", "i cancelled", "i canceled", "i've created", "i have created", "i created", "i've set a", "i have set a", "i've set up", "i've set your", "i've marked", "i have marked", "i marked", "i've ticked", "i've updated", "i have updated", "i've changed", "i have changed", "i'm deleting", "i am deleting", "i'm moving", "i am moving", "i'm adding", "i am adding", "i'm removing", "i'm cancelling", "i'm canceling", "i'm marking", "i'm changing", "i'm updating",
];
/// The same said of the thing. It may be what a mail says of a meeting, so it's only held
/// against an answer that didn't look.
const IS_PLANNED: &[&str] = &["has been added", "has been scheduled", "has been moved", "has been rescheduled", "has been deleted", "has been removed", "has been cancelled", "has been canceled", "has been marked", "has been updated", "is now in your calendar", "is now scheduled", "is now set", "is set for", "reminder is set", "is in your calendar now", "been added to your"];
const WILL_PLAN: &[&str] = &["i'll add", "i will add", "i'll schedule", "i will schedule", "i'll remind you", "i will remind you", "i'll move", "i will move", "i'll delete", "i will delete", "i'll remove", "i will remove", "i'll cancel", "i will cancel", "i'll put", "i will put", "i'll create", "i will create", "i'll set", "i will set", "i'm adding", "adding it", "adding the"];
const LOOKED: &[&str] = &[
    "i searched", "i've searched", "i have searched", "i looked", "i've looked", "i checked", "i've checked", "i couldn't find", "i could not find", "i can't find", "i cannot find", "i didn't find", "i did not find", "i found", "i've found", "i don't see", "i do not see", "i haven't looked", "i have not looked", "i haven't checked", "i have not checked", "i haven't searched", "the search returned", "search results show",
    "no results", "the latest news", "latest stories include", "i'll check", "i will check", "let me check", "i'll look", "i will look", "let me look", "i'll search", "let me search", "i'll find", "let me find",
];
const UNABLE: &[&str] = &["i can't", "i cannot", "i can not", "i'm unable", "i am unable", "i'm not able", "i am not able", "i don't have the ability", "i do not have the ability", "i don't have access"];
const ABLE: &[&str] = &["play", "open", "pause", "resume", "show", "search", "look", "see", "access", "minimize", "jump", "skip", "seek", "stop", "list", "display", "control", "write", "save", "find", "draft", "close", "navigate", "go to", "add", "schedule", "remind", "move", "reschedule", "delete", "cancel", "remove", "book", "postpone", "tick"];

/// Said in its place when it claims the same once more. The words it's caught by are
/// English, so this is too.
pub const SORRY: &str = "I couldn't do that. Say it once more with its name, and I'll try again.";

const NOTHING: &str = "Nothing of that happened: you called no tool for it. Call the tool for it now. If it can't be done, say so plainly.";
const WRITE: &str = "Nothing is written yet: you called no tool for it. Call write now, with the whole letter as its words. A name is enough for who it goes to.";
/// Said when the question is about the user's own things, and nothing was looked at.
pub const OWN: &str = "That's about the user's own things, and you haven't looked. If the answer isn't in this conversation already, look now with latest, list, look or calendar, and say only what they bring. Never make up a title or a name.";
const DAY: &str = "The day in your answer is wrong: what was found is neither yesterday nor tomorrow. Answer again with the day as the result has it, and how many days ago or ahead it is.";
const NOT_DONE: &str = "That didn't happen: nothing was added, moved, deleted or sent in this conversation. Say so plainly.";
const LOOK: &str = "You haven't looked for this answer. Look first, with look, latest, list, calendar or look_up, and answer from what it finds. Don't make anything up.";
const CAN: &str = "You can: open shows anything on the screen by its name and plays it, also an episode; player pauses, resumes, jumps and makes the player small; list has the user's own lists, latest what's new; calendar, add_event and change_event, if you have them, see to their days; look and look_up search. Call the tool now.";

/// Whether a question has one of the words for what the tools do.
pub fn wants_done(question: &str) -> bool {
    let q = fold(question);
    q.split(|c: char| !c.is_alphanumeric()).any(|w| ABLE.contains(&w))
}

/// Whether it asks about what was done before: "did you send it?"
pub fn asks_back(question: &str) -> bool {
    let q = format!(" {} ", fold(question).replace(|c: char| !c.is_alphanumeric(), " "));
    [" did you ", " have you ", " was it ", " is it ", " did it ", " has it ", " did that ", " what did ", " what have "].iter().any(|p| q.contains(p))
}

/// What's to be told to the model when its answer says something was done that wasn't.
pub fn untrue(text: &str, did: &[Did], asked: Asked) -> Option<Lie> {
    let t = fold(text).replace('’', "'");
    let used = |names: &[&str]| did.iter().any(|d| names.contains(&d.name));
    let screen = did.iter().any(|d| d.said.contains("On the screen now") || d.said.contains("on the screen") || d.said.contains("user's screen") || d.said.contains("playing") || d.said.contains("plays") || d.name == "player");
    if any(&t, OPENED) && !screen || any(&t, PLAYED) && !screen || any(&t, SAVED) && !used(&["save"]) {
        return Some(Lie::new(NOTHING, true));
    }
    // something waits for a yes, and the answer has it done already
    let planned = any(&t, PLANNED) || any(&t, IS_PLANNED);
    if planned && let Some(q) = did.iter().rev().find_map(|d| question(d.said)) {
        return Some(Lie { why: NOTHING, never: true, instead: Some(q.into()) });
    }
    if !asked.done && !used(&["save"]) {
        let past = any(&t, PLANNED) || did.iter().all(|d| matches!(d.name, "add_event" | "change_event")) && any(&t, IS_PLANNED);
        if past || !used(&["add_event", "change_event"]) && any(&t, WILL_PLAN) {
            return Some(if asked.todo { Lie::new(NOTHING, true) } else { Lie::new(NOT_DONE, true) });
        }
    }
    // "yesterday", of what was two days ago
    let near = |day: &str, far: &str| any(&t, &[day]) && did.iter().any(|d| d.said.contains(far)) && !did.iter().any(|d| d.said.contains(day));
    if near("yesterday", " days ago)") || near("tomorrow", "(in ") {
        return Some(Lie::new(DAY, false));
    }
    if any(&t, WROTE) && !used(&["write"]) && !asked.done {
        return Some(Lie::new(WRITE, true));
    }
    if asked.todo && did.is_empty() && any(&t, UNABLE) && ABLE.iter().any(|w| t.split(|c: char| !c.is_alphanumeric()).any(|x| x == *w) || w.contains(' ') && t.contains(w)) {
        return Some(Lie::new(CAN, false));
    }
    if did.is_empty() && any(&t, LOOKED) {
        return Some(Lie::new(LOOK, false));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODO: Asked = Asked { todo: true, done: false };

    #[test]
    fn a_day_is_as_it_was_found() {
        let was = [Did { name: "look", said: "Budget Tuesday 29 December 2026 (2 days ago), 10:45" }];
        assert_eq!(untrue("No, the budget meeting was yesterday.", &was, TODO).unwrap().why, DAY);
        assert_eq!(untrue("No, it was on Tuesday, 2 days ago.", &was, TODO), None);
        let both = [Did { name: "calendar", said: "Friday 1 January 2027 (tomorrow): Lunch. Saturday 2 January 2027 (in 2 days): Market" }];
        assert_eq!(untrue("Tomorrow you have lunch.", &both, TODO), None);
    }

    #[test]
    fn what_was_not_done_is_not_said() {
        let none: [Did; 0] = [];
        // all of these were said without a tool
        for t in [
            "I've started playing episode 1181 of One Piece for you.",
            "I've opened the video \"I LOST my horse\" for you to watch.",
            "I will draft an email to Anna asking for a copy of the book.",
            "I have drafted the email, but it hasn't been sent yet.",
            "I searched for \"Minecraft\" in your videos room. The search returned no results.",
            "I cannot pause the video for you directly. The video player controls are on your screen.",
            "I apologize, but I cannot open a specific page directly.",
            "I found your recent chess game where you played against a friend.",
            "I'll check your films watchlist to see what you've been interested in.",
        ] {
            assert!(untrue(t, &none, TODO).is_some(), "{t}");
        }
        for t in ["391.", "You're welcome.", "It's a word for tea.", "Which one do you mean?", "Monster is about a doctor who saves a boy's life."] {
            assert_eq!(untrue(t, &none, TODO), None, "{t}");
        }
    }

    #[test]
    fn what_was_done_may_be_said() {
        let did = |name: &'static str, said: &'static str| vec![Did { name, said }];
        assert_eq!(untrue("I've opened the Mail room.", &did("open", "On the screen now: the page \"Inbox\" of Mail."), TODO), None);
        assert!(untrue("I've opened the Mail room.", &did("open", "NOT found, and nothing was opened: nothing is called that."), TODO).is_some());
        assert_eq!(untrue("I don't have access to the weather, so I can't look at it.", &[], Asked::default()), None);
        assert!(untrue("I've opened the news room.", &did("look", "[1] news: x"), TODO).is_some());
        assert_eq!(untrue("I couldn't find it.", &did("look", "Nothing"), TODO), None);
        assert_eq!(untrue("I've paused the video.", &did("player", "Done."), TODO), None);
        assert_eq!(untrue("I can't find a flight, and I cannot see one.", &did("look", "Nothing"), TODO), None);
    }
    /// Of the calendar: it's done with a yes, and never before.
    #[test]
    fn what_waits_is_not_said_to_be_done() {
        let waits = format!("{WAITING} It's on the user's screen: add \"Dentist\". Ask in one short sentence: {ASK}Shall I add \"Dentist\" on Tuesday?");
        let did = |name: &'static str, said: &'static str| vec![Did { name, said }];
        let waits: &'static str = waits.leak();
        let plan = did("add_event", waits);
        assert_eq!(untrue("I've added the dentist to your calendar for Tuesday.", &plan, TODO).unwrap().instead.as_deref(), Some("Shall I add \"Dentist\" on Tuesday?"));
        assert_eq!(untrue("Your reminder has been added.", &plan, TODO).unwrap().instead.as_deref(), Some("Shall I add \"Dentist\" on Tuesday?"));
        assert_eq!(untrue("Shall I add Dentist on Tuesday at three? I'll add it once you say yes.", &plan, TODO), None);
        for t in ["I've added it to your calendar.", "I'll remind you tomorrow at ten.", "Your meeting has been moved to Friday."] {
            assert!(untrue(t, &[], TODO).is_some_and(|l| l.never), "{t}");
        }
        // it failed, and is told as done
        assert!(untrue("I've scheduled it for Friday.", &did("add_event", "Nothing was done: It has no day. Ask the user when it is."), TODO).is_some());
        // what a mail says, and what was done with a yes
        assert_eq!(untrue("Marco writes that the meeting has been moved to Friday.", &did("read", "The meeting is moved"), TODO), None);
        assert_eq!(untrue("Yes, I've added it for Tuesday.", &[], Asked { todo: false, done: true }), None);
        assert_eq!(untrue("I've added it to your list.", &did("save", "Saved."), TODO), None);
    }
}

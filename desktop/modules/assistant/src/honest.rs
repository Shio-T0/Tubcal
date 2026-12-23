//! What an answer says was done, held against what was. A small model says "I've
//! opened it" without having asked for it, or that it can't do what it can; such an
//! answer isn't shown, and it's asked once more.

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

const OPENED: &[&str] = &[
    "i've opened", "i have opened", "i opened", "i just opened", "i've pulled up", "i've brought up", "i'm opening", "i am opening", "i'll open", "i will open", "opening the", "is now open", "are now open", "is open on", "is now displayed", "now displayed", "displayed on your screen", "is now on your screen", "is on your screen",
    "is on the screen", "now showing on",
];
const PLAYED: &[&str] = &["i've started", "i have started", "i started playing", "i'm playing", "i am playing", "is now playing", "now playing", "i've resumed", "i've paused", "i paused", "i've skipped", "i'll play", "i will play", "i've played", "is now paused", "i've minimized"];
const WROTE: &[&str] = &["i've drafted", "i have drafted", "i drafted", "i'll draft", "i will draft", "i've written", "i have written", "i wrote", "i've sent", "i have sent", "i sent", "i'll write", "i will write", "has been drafted", "has been sent", "draft is ready"];
const SAVED: &[&str] = &["i've saved", "i have saved", "i saved it", "i'll save", "has been saved"];
const LOOKED: &[&str] = &[
    "i searched", "i've searched", "i have searched", "i looked", "i've looked", "i checked", "i've checked", "i couldn't find", "i could not find", "i can't find", "i cannot find", "i didn't find", "i did not find", "i found", "i've found", "i don't see", "i do not see", "i haven't looked", "i have not looked", "i haven't checked", "i have not checked", "i haven't searched", "the search returned", "search results show",
    "no results", "the latest news", "latest stories include", "i'll check", "i will check", "let me check", "i'll look", "i will look", "let me look", "i'll search", "let me search", "i'll find", "let me find",
];
const UNABLE: &[&str] = &["i can't", "i cannot", "i can not", "i'm unable", "i am unable", "i'm not able", "i am not able", "i don't have the ability", "i do not have the ability", "i don't have access"];
const ABLE: &[&str] = &["play", "open", "pause", "resume", "show", "search", "look", "see", "access", "minimize", "jump", "skip", "seek", "stop", "list", "display", "control", "write", "save", "find", "draft", "close", "navigate", "go to"];

/// Said in its place when it claims the same once more. The words it's caught by are
/// English, so this is too.
pub const SORRY: &str = "I couldn't do that. Say it once more with its name, and I'll try again.";

const NOTHING: &str = "Nothing of that happened: you called no tool for it. Call the tool for it now. If it can't be done, say so plainly.";
const WRITE: &str = "Nothing is written yet: you called no tool for it. Call write now, with the whole letter as its words. A name is enough for who it goes to.";
/// Said when the question is about the user's own things, and nothing was looked at.
pub const OWN: &str = "That's about the user's own things, and you haven't looked. If the answer isn't in this conversation already, look now with latest, list or look, and say only what they bring. Never make up a title or a name.";
const LOOK: &str = "You haven't looked for this answer. Look first, with look, latest, list or look_up, and answer from what it finds. Don't make anything up.";
const CAN: &str = "You can: open shows anything on the screen by its name and plays it, also an episode; player pauses, resumes, jumps and makes the player small; list has the user's own lists, latest what's new; look and look_up search. Call the tool now.";

/// Whether a question has one of the words for what the tools do.
pub fn wants_done(question: &str) -> bool {
    let q = fold(question);
    q.split(|c: char| !c.is_alphanumeric()).any(|w| ABLE.contains(&w))
}

/// What's to be told to the model when its answer says something was done that wasn't.
/// And whether it mustn't be said even when it's said again.
/// `todo`: it was asked to do something, so "I can't" is about that.
pub fn untrue(text: &str, did: &[Did], todo: bool) -> Option<(&'static str, bool)> {
    let t = fold(text).replace('’', "'");
    let used = |names: &[&str]| did.iter().any(|d| names.contains(&d.name));
    let screen = did.iter().any(|d| d.said.contains("On the screen now") || d.said.contains("on the screen") || d.said.contains("user's screen") || d.said.contains("playing") || d.said.contains("plays") || d.name == "player");
    if any(&t, OPENED) && !screen || any(&t, PLAYED) && !screen || any(&t, SAVED) && !used(&["save"]) {
        return Some((NOTHING, true));
    }
    if any(&t, WROTE) && !used(&["write"]) {
        return Some((WRITE, true));
    }
    if todo && did.is_empty() && any(&t, UNABLE) && ABLE.iter().any(|w| t.split(|c: char| !c.is_alphanumeric()).any(|x| x == *w) || w.contains(' ') && t.contains(w)) {
        return Some((CAN, false));
    }
    if did.is_empty() && any(&t, LOOKED) {
        return Some((LOOK, false));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(untrue(t, &none, true).is_some(), "{t}");
        }
        for t in ["391.", "You're welcome.", "It's a word for tea.", "Which one do you mean?", "Monster is about a doctor who saves a boy's life."] {
            assert_eq!(untrue(t, &none, true), None, "{t}");
        }
    }

    #[test]
    fn what_was_done_may_be_said() {
        let did = |name: &'static str, said: &'static str| vec![Did { name, said }];
        assert_eq!(untrue("I've opened the Mail room.", &did("open", "On the screen now: the page \"Inbox\" of Mail."), true), None);
        assert!(untrue("I've opened the Mail room.", &did("open", "NOT found, and nothing was opened: nothing is called that."), true).is_some());
        assert_eq!(untrue("I don't have access to the weather, so I can't look at it.", &[], false), None);
        assert!(untrue("I've opened the news room.", &did("look", "[1] news: x"), true).is_some());
        assert_eq!(untrue("I couldn't find it.", &did("look", "Nothing"), true), None);
        assert_eq!(untrue("I've paused the video.", &did("player", "Done."), true), None);
        assert_eq!(untrue("I can't find a flight, and I cannot see one.", &did("look", "Nothing"), true), None);
    }
}

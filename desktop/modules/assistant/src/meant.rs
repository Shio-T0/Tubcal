//! What a sentence asks for, when that's plain: "open up One Piece", "pause it",
//! "the other story you mentioned", "yes, do that". A small model gets such short
//! ones wrong more often than long ones, and there's nothing in them to think about,
//! so they're understood here and done before it says a word.
//!
//! It knows English, as people speak it to a microphone. In another language, and
//! for all that isn't plain, the model decides.

mod dated;

pub use dated::{Dated, dated, several};

use tubcal_core::ask::sound::{number, ordinal};
use tubcal_core::shell::Control;

#[derive(Clone, Debug, PartialEq)]
pub enum Meant {
    /// Something to do to what plays.
    Player(Control),
    /// To see something, or play it, by its name.
    Open(Open),
    /// The same with something that was spoken of: "it", "that story".
    Spoken(Spoken),
    /// To look something up: the words, and the site when it's named.
    Search { words: String, on: String },
    /// Yes to what was offered.
    Yes,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Open,
    /// "Show me": it could want a list told, too.
    Show,
    Play,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub how: How,
    /// As it was said.
    pub what: String,
    /// An episode or a chapter by its number, 0 for the newest.
    pub episode: Option<i64>,
    /// "The next episode of": of a series, whatever else goes by that name.
    pub series: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub how: How,
    /// What it's called there, for its room: "story", "video". Empty for "it".
    pub kind: String,
    /// "The second one": 2; "the last one": -1.
    pub nth: i64,
    /// Not the one that was opened: "the other one".
    pub other: bool,
    /// What it's about.
    pub words: String,
}

/// Said before what's meant, and not part of it.
const BEFORE: &[&str] = &[
    "hey", "hi", "hello", "tubcal", "tube car", "tube cal", "tubkal", "tub cal", "tub call", "tuk kal", "tube call", "please", "can you", "could you", "would you", "will you", "can we", "i said", "i want you to", "i need you to", "i asked you to", "you can", "you may", "you should", "you need to", "you have to", "yes", "yeah", "yep", "yup", "sure", "no", "nope", "ok",
    "okay", "alright", "all right", "right", "well", "so", "now", "then", "and", "but", "also", "uh", "um", "uhm", "hm", "hmm", "oh", "ah", "eh", "sorry", "thanks", "thank you", "good", "great", "nice", "perfect", "just", "maybe", "actually", "instead", "let's", "lets", "go ahead and", "try to", "kindly", "at least",
    "for now",
];

/// Said after it.
const AFTER: &[&str] = &["please", "okay", "ok", "for me", "to me", "for us", "for you", "for you to watch", "for you to see", "for you to read", "so you can watch it", "so you can see it", "now", "right now", "then", "thanks", "thank you", "again", "instead", "will you", "would you", "can you", "tubcal", "to watch", "to see", "to read", "so i can watch it", "if you can", "on the screen", "on my screen"];

/// What opens something, the longest first where one begins with another.
const VERBS: &[(&str, How)] = &[
    ("let me see", How::Show),
    ("let me have a look at", How::Show),
    ("let me watch", How::Play),
    ("let me start watching", How::Play),
    ("let me listen to", How::Play),
    ("let me hear", How::Play),
    ("let me read", How::Open),
    ("let me play", How::Play),
    ("i want to see", How::Show),
    ("i want to watch", How::Play),
    ("i want to listen to", How::Play),
    ("i want to read", How::Open),
    ("i'd like to see", How::Show),
    ("i'd like to watch", How::Play),
    ("i would like to see", How::Show),
    ("i would like to watch", How::Play),
    ("i wanna see", How::Show),
    ("i wanna watch", How::Play),
    ("take me back to", How::Open),
    ("take me to", How::Open),
    ("bring me to", How::Open),
    ("go back to", How::Open),
    ("go into", How::Open),
    ("go to", How::Open),
    ("go on to", How::Open),
    ("navigate to", How::Open),
    ("switch to", How::Open),
    ("switch over to", How::Open),
    ("bring up", How::Open),
    ("pull up", How::Open),
    ("open up", How::Open),
    ("open", How::Open),
    ("launch", How::Open),
    ("show me", How::Show),
    ("show", How::Show),
    ("display", How::Show),
    ("start watching", How::Play),
    ("start playing", How::Play),
    ("start listening to", How::Play),
    ("start reading", How::Play),
    ("continue watching", How::Play),
    ("continue playing", How::Play),
    ("continue reading", How::Play),
    ("continue", How::Play),
    ("resume", How::Play),
    ("put on", How::Play),
    ("put", How::Play),
    ("play me", How::Play),
    ("play", How::Play),
    ("watch", How::Play),
    ("listen to", How::Play),
];

/// Words for a thing, whatever room it's of. "Page" is none: it's how a thing is shown.
const THINGS: &[&str] = &["news story", "news article", "story", "stories", "article", "news", "headline", "post", "video", "videos", "clip", "anime", "show", "series", "film", "movie", "episode", "podcast", "channel", "email", "mail", "message", "chat", "conversation", "game", "match", "book", "manga", "novel", "chapter", "song", "result", "link", "thing", "one", "ones", "title"];

/// What points at something said before.
const SAID: &[&str] = &[
    "that you mentioned", "you mentioned", "mentioned above", "that you said", "you said", "that you told me about", "you told me about", "that you told me", "you told me", "that you found", "you found", "that you showed me", "you showed me", "that you just", "you just mentioned", "you just", "you were talking about", "you talked about",
    "from above", "above", "from before", "from earlier", "earlier", "i just asked for", "i asked for", "you listed", "mentioned",
];

struct Said {
    /// As it was said, and folded; the same number of both.
    raw: Vec<String>,
    low: Vec<String>,
}

fn is(w: &[String], phrase: &str) -> bool {
    let p: Vec<&str> = phrase.split(' ').collect();
    w.len() >= p.len() && p.iter().zip(w).all(|(a, b)| a == b)
}

fn count(phrase: &str) -> usize {
    phrase.split(' ').count()
}

impl Said {
    fn of(text: &str) -> Said {
        // a word here is what a space parts, without the marks around it
        let mut raw: Vec<String> = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '+' | '#' | '&')).to_string()).filter(|w| !w.is_empty()).collect();
        // "the the thing": said while thinking
        raw.dedup_by(|a, b| a.eq_ignore_ascii_case(b) && matches!(a.to_lowercase().as_str(), "the" | "a" | "my" | "i" | "to" | "in" | "of" | "on" | "and" | "so" | "that"));
        let low = raw.iter().map(|w| tubcal_core::ask::fold(w).replace('’', "'")).collect();
        Said { raw, low }
    }
    fn cut(&mut self, from: usize, n: usize) {
        self.raw.drain(from..from + n);
        self.low.drain(from..from + n);
    }
    /// Takes one of these off the front, or the end.
    fn front(&mut self, all: &[&str]) -> bool {
        // not all of it: "no" is something said
        let hit = all.iter().filter(|p| is(&self.low, p) && count(p) < self.low.len()).max_by_key(|p| count(p));
        hit.map(|p| self.cut(0, count(p))).is_some()
    }
    fn back(&mut self, all: &[&str]) -> bool {
        let hit = all.iter().filter(|p| count(p) < self.low.len() && is(&self.low[self.low.len() - count(p)..], p)).max_by_key(|p| count(p));
        hit.map(|p| self.cut(self.low.len() - count(p), count(p))).is_some()
    }
    /// Takes one out wherever it is.
    fn out(&mut self, all: &[&str]) -> bool {
        let hit = all.iter().filter_map(|p| (0..self.low.len()).find(|i| is(&self.low[*i..], p)).map(|i| (count(p), i))).max();
        hit.map(|(n, i)| self.cut(i, n)).is_some()
    }
    fn has(&self, w: &str) -> bool {
        self.low.iter().any(|x| x == w)
    }
    fn text(&self) -> String {
        self.raw.join(" ")
    }
    fn only(&self, all: &[&str]) -> bool {
        self.low.iter().all(|w| all.contains(&w.as_str()))
    }
}

/// What's said without the name, the "yes" and the "please" around it. A sentence that
/// ends inside is where it stops: "No, sorry. Open the page."
fn plainly(question: &str) -> Said {
    let mut s = Said::of(question);
    while s.front(BEFORE) {}
    while s.back(AFTER) {}
    s
}

/// The sentences of what was said, the last one that asks for something first.
fn sentences(q: &str) -> Vec<&str> {
    let mut out: Vec<&str> = q.split_inclusive(['.', '!', '?']).map(str::trim).filter(|s| s.chars().any(char::is_alphanumeric)).collect();
    // "9Lana feat. X" and "Mr. Robot" aren't two
    if out.iter().any(|s| s.split_whitespace().count() < 2 && s.chars().count() < 4) {
        out = vec![q];
    }
    out
}

/// `active`: something plays, or is paused.
pub fn meant(question: &str, active: bool) -> Meant {
    let q = question.trim();
    if q.is_empty() || q.split_whitespace().count() > 28 {
        return Meant::Other;
    }
    let all = sentences(q);
    // "Alright. Pause the video, okay?": the last that's plain
    if all.len() > 1 {
        let each: Vec<Meant> = all.iter().map(|s| one(s, active)).collect();
        let told: Vec<&Meant> = each.iter().filter(|m| **m != Meant::Other && **m != Meant::Yes).collect();
        // two things at once are for the model, and so is a question beside it
        let chatter = all.iter().zip(&each).all(|(s, m)| *m != Meant::Other || plainly(s).low.len() <= 2);
        return match told.as_slice() {
            [m] if chatter => (*m).clone(),
            [] if each.iter().all(|m| *m == Meant::Yes) => Meant::Yes,
            _ => Meant::Other,
        };
    }
    one(q, active)
}

fn one(q: &str, active: bool) -> Meant {
    if let Some(m) = yes(q) {
        return m;
    }
    let s = plainly(q);
    if active && let Some(c) = control(&s) {
        return Meant::Player(c);
    }
    if let Some(m) = search(&s) {
        return m;
    }
    open(s, active)
}

/// Nothing but a yes: "Yes, do it."
fn yes(q: &str) -> Option<Meant> {
    const YES: &[&str] = &["yes", "yeah", "yep", "yup", "sure", "ok", "okay", "please", "do", "it", "that", "go", "ahead", "of", "course", "alright", "right", "sounds", "good", "great", "let's", "lets", "why", "not", "definitely", "absolutely", "tubcal", "i", "would", "want", "like", "you", "can", "should", "thanks"];
    const SURE: &[&str] = &["yes", "yeah", "yep", "yup", "sure", "ok", "okay", "ahead", "course", "alright", "definitely", "absolutely", "do"];
    let s = Said::of(q);
    (!s.low.is_empty() && s.low.len() < 7 && s.only(YES) && s.low.iter().any(|w| SURE.contains(&w.as_str()))).then_some(Meant::Yes)
}

/// The end of a conversation aloud: "Thank you, that's all." Nothing else is said in it,
/// and thanks alone aren't the end.
pub fn bye(q: &str) -> bool {
    const ALL: &str = " thank thanks you so very much a lot that's that is that'll will be all for now today it this no nope nothing else i'm i am we're we are done finished ok okay alright right great good perfect goodbye bye night stop listening end the conversation talking please then tubcal see later ";
    const END: &[&str] = &[" that's all ", " that is all ", " that'll be all ", " that will be all ", " that's it for ", " goodbye ", " bye ", " good night ", " stop listening ", " end the conversation ", " end conversation ", " nothing else ", " i'm done ", " i am done ", " we're done ", " we are done "];
    if q.contains('?') {
        return false;
    }
    let low = Said::of(q).low;
    let whole = format!(" {} ", low.join(" "));
    low.len() < 12 && low.iter().all(|w| ALL.contains(&format!(" {w} "))) && END.iter().any(|e| whole.contains(e))
}

/// Whether this only corrects a name that was said before: "One Piece", "It's 9Lana",
/// "No, Nine Lana's channel." The name, if so.
pub fn renamed(question: &str) -> Option<String> {
    const A_SENTENCE: &[&str] = &[
        "is", "isn't", "are", "aren't", "was", "wasn't", "be", "not", "don't", "do", "did", "does", "can", "can't", "could", "should", "would", "will", "what", "what's", "who", "why", "how", "when", "where", "which", "have", "haven't", "has", "had", "you", "i", "me", "tell", "list", "give", "say", "save",
        "write", "send", "draft", "stop", "never", "nothing", "something", "forget", "wait",
    ];
    if question.contains('?') {
        return None;
    }
    let mut s = plainly(question);
    while s.front(&["it's", "it is", "i mean", "i meant", "i mean the", "called", "it's called"]) {}
    (s.low.len() < 6 && !s.low.iter().any(|w| A_SENTENCE.contains(&w.as_str())) && !telling(&s.text()).is_empty()).then(|| s.text())
}

/// What an answer offered at its end: "open the Mail room" of "Would you like me to open
/// the Mail room so you can write it?"
pub fn offered(answer: &str) -> Option<&str> {
    let a = answer.trim().strip_suffix('?')?;
    let at = ["would you like me to ", "do you want me to ", "shall i ", "should i ", "want me to "].iter().filter_map(|p| a.to_ascii_lowercase().rfind(p).map(|i| i + p.len())).max()?;
    let a = a.get(at..)?;
    let end = [" so you can", " so that", " instead", " where you", ", where", ", so", " to see if", " and ", " (result"].iter().filter_map(|p| a.find(p)).min().unwrap_or(a.len());
    // one thing or the other: the user has to say which
    (!a.contains(" or ") && !a.contains(" one of ")).then(|| a[..end].trim())
}

// ── what plays ──────────────────────────────────────────────────────────────

/// "1:30", "second thirty eight", "2 minutes and 5 seconds": in seconds, and whether
/// a time was said at all.
fn time(w: &[String]) -> Option<f64> {
    if let Some(c) = w.iter().find(|x| x.contains(':')) {
        let parts: Option<Vec<f64>> = c.split(':').map(|p| p.parse().ok()).collect();
        return parts.filter(|p| (2..=3).contains(&p.len())).map(|p| p.iter().fold(0.0, |t, x| t * 60.0 + x));
    }
    let unit = |x: &str| match x.trim_end_matches('s') {
        "hour" | "h" => Some(3600.0),
        "minute" | "min" => Some(60.0),
        "second" | "sec" => Some(1.0),
        _ => None,
    };
    // `last`: the unit just said, while a number after it is of the next one down:
    // "one minute twenty", "an hour ten"
    let (mut sum, mut got, mut i, mut last) = (0.0, false, 0, 0.0);
    while i < w.len() {
        // "second 38", "minute two"
        if let Some(u) = unit(&w[i])
            && let Some((n, used)) = number(&w[i + 1..])
            && w.get(i + 1 + used).is_none_or(|x| unit(x).is_none())
        {
            sum += n as f64 * u;
            got = true;
            i += 1 + used;
            last = 0.0;
            continue;
        }
        if matches!(w[i].as_str(), "a" | "an")
            && let Some(u) = w.get(i + 1).and_then(|x| unit(x))
        {
            sum += u;
            got = true;
            i += 2;
            last = u;
            if w.get(i..i + 3).is_some_and(|x| is(x, "and a half")) {
                sum += u / 2.0;
                i += 3;
            }
            continue;
        }
        if let Some((n, used)) = number(&w[i..]) {
            if let Some(u) = w.get(i + used).and_then(|x| unit(x)) {
                sum += n as f64 * u;
                got = true;
                i += used + 1;
                last = u;
                continue;
            }
            if last >= 60.0 && (0..60).contains(&n) {
                sum += n as f64 * last / 60.0;
            }
            last = 0.0;
            i += used;
            continue;
        }
        if w[i] != "and" {
            last = 0.0;
        }
        i += 1;
    }
    got.then_some(sum)
}

fn control(s: &Said) -> Option<Control> {
    if s.low.len() > 12 {
        return None;
    }
    let has = |all: &[&str]| all.iter().any(|w| s.has(w));
    let two = |a: &str, b: &str| s.low.windows(2).any(|w| w[0] == a && w[1] == b);
    let at = time(&s.low);
    let first = s.low.first()?.as_str();
    // to a time, or by some of it
    if let Some(t) = at {
        if has(&["back", "backward", "backwards", "rewind"]) && !two("back", "to") {
            return Some(Control::By(-t));
        }
        if has(&["forward", "forwards", "ahead"]) || (first == "skip" && !s.has("to")) {
            return Some(Control::By(t));
        }
        if matches!(first, "jump" | "go" | "skip" | "seek" | "move" | "take" | "start" | "play" | "bring" | "put" | "second" | "minute" | "back" | "to" | "rewind") {
            return Some(Control::To(t));
        }
        return None;
    }
    if has(&["volume"]) {
        let n = (0..s.low.len()).find_map(|i| number(&s.low[i..])).map(|x| x.0);
        return match n {
            Some(n) if (0..=100).contains(&n) => Some(Control::Volume(n as f64 / 100.0)),
            Some(_) => None,
            None if has(&["up", "higher", "raise", "increase", "more"]) => Some(Control::Louder(0.15)),
            None if has(&["down", "lower", "decrease", "reduce", "less"]) => Some(Control::Louder(-0.15)),
            None => None,
        };
    }
    // the rest is what's left once the thing itself is out: "pause the video"
    const IT: &[&str] = &["the", "this", "that", "it", "video", "videos", "clip", "playback", "playing", "player", "episode", "podcast", "film", "movie", "anime", "song", "music", "sound", "screen", "for", "a", "bit", "little", "moment", "second", "minute", "on", "to", "my", "one", "its"];
    let left: Vec<&str> = s.low.iter().map(String::as_str).filter(|w| !IT.contains(w)).collect();
    let it = |w: &str| s.has(w);
    Some(match left.as_slice() {
        ["pause"] | ["stop"] | ["hold"] | ["paused"] | ["freeze"] | ["mute", "pause"] => Control::Pause,
        ["unpause"] | ["depause"] | ["un-pause"] | ["de-pause"] | ["un", "pause"] | ["resume"] | ["unfreeze"] | ["keep"] | ["continue"] | ["go"] if s.low.len() > 1 || first != "go" => Control::Go,
        // "play it" could be what was just spoken of
        ["play"] if !it("it") && !it("that") && !it("this") && !it("one") && !it("episode") && !it("anime") => Control::Go,
        ["play", "again"] | ["start", "again"] | ["you", "play", "again"] if !it("from") => Control::Go,
        ["restart"] | ["start", "over"] | ["play", "from", "beginning"] | ["play", "from", "start"] | ["start", "from", "beginning"] | ["go", "back", "beginning"] | ["go", "back", "start"] | ["from", "beginning"] | ["replay"] => Control::Again,
        ["next"] | ["skip"] | ["play", "next"] | ["skip", "next"] | ["go", "next"] => Control::Next,
        ["mute"] | ["silence"] => Control::Mute(true),
        ["unmute"] | ["un-mute"] => Control::Mute(false),
        ["louder"] | ["make", "louder"] | ["turn", "up"] => Control::Louder(0.15),
        ["quieter"] | ["make", "quieter"] | ["turn", "down"] | ["softer"] | ["lower"] => Control::Louder(-0.15),
        ["faster"] | ["play", "faster"] | ["make", "faster"] | ["speed", "up"] => Control::Speed(1.5),
        ["slower"] | ["play", "slower"] | ["make", "slower"] | ["slow", "down"] => Control::Speed(0.75),
        ["normal", "speed"] | ["play", "at", "normal", "speed"] | ["back", "normal", "speed"] => Control::Speed(1.0),
        ["double", "speed"] | ["play", "at", "double", "speed"] | ["twice", "speed"] => Control::Speed(2.0),
        ["minimize"] | ["minimise"] | ["shrink"] | ["make", "small"] | ["make", "smaller"] | ["minimized"] => Control::Small,
        ["maximize"] | ["maximise"] | ["expand"] | ["enlarge"] | ["make", "big"] | ["make", "bigger"] | ["make", "large"] | ["make", "larger"] => Control::Large,
        ["full"] | ["fullscreen"] | ["go", "full"] | ["go", "fullscreen"] | ["make", "full"] | ["make", "fullscreen"] => Control::Full(true),
        ["exit" | "leave" | "quit", "full" | "fullscreen"] => Control::Full(false),
        ["close"] | ["turn", "off"] | ["quit"] | ["exit"] | ["end"] => Control::Close,
        ["rewind"] | ["go", "back"] => Control::By(-10.0),
        ["fast", "forward"] | ["forward"] | ["skip", "ahead"] | ["go", "forward"] => Control::By(10.0),
        _ => return None,
    })
}

// ── searching ───────────────────────────────────────────────────────────────

fn search(s: &Said) -> Option<Meant> {
    let mut s = Said { raw: s.raw.clone(), low: s.low.clone() };
    let at = ["do a search for", "do a search on", "make a search for", "search up", "search for", "search", "look up", "look for", "google", "find me", "find"].iter().find(|p| is(&s.low, p))?;
    let plain_find = at.starts_with("find") || *at == "look for";
    s.cut(0, count(at));
    // "on YouTube for X", "YouTube for X", "for X on YouTube"
    let mut on = String::new();
    for site in ["youtube", "anilist", "wikipedia", "wikidata"] {
        for lead in [format!("in the {site} search for"), format!("on {site} for"), format!("in {site} for"), format!("{site} for"), format!("on {site}"), format!("in {site}"), format!("from {site}")] {
            if on.is_empty() && s.out(&[lead.as_str()]) {
                on = site.into();
            }
        }
        if on.is_empty() && is(&s.low, site) && s.low.len() > 1 {
            s.cut(0, 1);
            on = site.into();
        }
    }
    while s.front(&["for", "a", "an", "the", "me"]) && s.low.len() > 1 {}
    // what's one's own is looked for in the rooms, and "find" says no more than "is there"
    let own = ["my", "i", "me", "mine", "we", "our"].iter().any(|w| s.has(w));
    if s.low.is_empty() || own || (plain_find && on.is_empty()) || s.only(&["it", "that", "this", "part", "again", "something", "else"]) {
        return None;
    }
    Some(Meant::Search { words: s.text(), on })
}

// ── opening ─────────────────────────────────────────────────────────────────

/// Heard for "play" at the beginning of a sentence.
const PLAY: &[&str] = &["blay", "pley", "plae", "blaye"];
/// Words that begin with "play" and aren't it with the name's first word run on to it.
const PLAYS: &[&str] = &["player", "players", "played", "playing", "plays", "playlist", "playlists", "playback", "playful", "playground", "playgrounds", "playboy", "playhouse", "playstation", "playoff", "playoffs", "playwright", "playtime", "playbook", "playmate", "playmates", "playroom", "playa"];

fn open(mut s: Said, active: bool) -> Meant {
    if s.low.first().is_some_and(|w| PLAY.contains(&w.as_str())) {
        (s.raw[0], s.low[0]) = ("play".into(), "play".into());
    }
    // "Playgo on doll": heard as one word
    if s.low.len() > 1 && !PLAYS.contains(&s.low[0].as_str()) && let Some(rest) = s.low[0].strip_prefix("play").filter(|r| r.len() > 1 && r.chars().all(char::is_alphabetic)).map(str::to_string) {
        s.raw.splice(0..1, ["play".into(), rest.clone()]);
        s.low.splice(0..1, ["play".into(), rest]);
    }
    // "On news, open up the one about …"
    if matches!(s.low[0].as_str(), "on" | "in" | "from")
        && let Some(i) = (2..s.low.len().min(5)).find(|i| VERBS.iter().any(|(v, _)| v.starts_with("open") && is(&s.low[*i..], v)))
    {
        s.cut(0, i);
    }
    // the "open" before it wasn't heard
    if s.low[0] == "up" && s.low.get(1).is_some_and(|w| matches!(w.as_str(), "the" | "that" | "this" | "it" | "my")) {
        s.raw.insert(0, "open".into());
        s.low.insert(0, "open".into());
    }
    let Some((verb, how)) = VERBS.iter().filter(|(v, _)| is(&s.low, v)).max_by_key(|(v, _)| count(v)) else {
        // "The next episode of One Piece", and nothing else
        if s.low.len() < 10 && ["my next", "the next", "next episode", "my latest", "the latest", "the newest", "episode"].iter().any(|p| is(&s.low, p)) && !s.has("is") && !s.has("when") {
            let (episode, series) = episode(&mut s);
            if series && !s.low.is_empty() && !s.only(&["it", "this", "that", "one"]) {
                return Meant::Open(Open { how: How::Play, what: s.text(), episode, series });
            }
        }
        return Meant::Other;
    };
    let how = *how;
    // "Show" is a noun as well, "watch out" isn't about watching
    if *verb == "put" && !(s.has("on") || s.has("up")) {
        return Meant::Other;
    }
    // "Open Up", the film: written with its capital, or with nothing after it
    if *verb == "open up" && (s.low.len() == 2 || s.raw[1].starts_with('U')) {
        s.cut(0, 1);
    } else {
        s.cut(0, count(verb));
    }
    // "open it up", "put that on"
    if s.low.len() > 1 && s.low.len() < 4 && matches!(s.low.last().map(String::as_str), Some("up" | "on")) && matches!(s.low[0].as_str(), "it" | "that" | "this" | "them") {
        s.cut(s.low.len() - 1, 1);
    }
    if s.low.is_empty() {
        // "Play." with nothing playing
        return if active && how == How::Play { Meant::Player(Control::Go) } else { Meant::Other };
    }
    if s.low.len() > 16 {
        return Meant::Other;
    }
    // "open it and tell me who made it" is two things
    if s.low.windows(2).any(|w| w[0] == "and" && matches!(w[1].as_str(), "tell" | "then" | "what" | "who" | "when" | "how" | "write" | "send" | "save" | "play" | "start" | "read")) {
        return Meant::Other;
    }
    if let Some(sp) = spoken(&s, how) {
        return Meant::Spoken(sp);
    }
    // "show me how …", "show me what's new" is a question
    if matches!(s.low[0].as_str(), "how" | "why" | "what" | "what's" | "who" | "when" | "where" | "which" | "if" | "whether") {
        return Meant::Other;
    }
    if ["a", "an", "some", "something", "anything", "any"].contains(&s.low[0].as_str()) && (s.low.len() < 3 || s.has("random") || s.has("good")) {
        return Meant::Other;
    }
    let (episode, series) = episode(&mut s);
    // "the page of", "a video called"
    let lead = ["the page of", "the page for", "the page about", "the video called", "a video called", "the film called", "the movie called", "the anime called", "the channel called", "the song called"];
    s.front(&lead[3..]);
    if s.low.is_empty() {
        return Meant::Other;
    }
    if series && s.only(&["it", "this", "that", "one", "show", "anime", "series", "the"]) {
        return Meant::Spoken(Spoken { how, kind: "episode".into(), nth: 0, other: false, words: String::new() });
    }
    Meant::Open(Open { how, what: s.text(), episode, series })
}

/// "Episode 1174 of One Piece", "my next unseen episode of One Piece", "One Piece
/// episode 5": which, and that it was asked for so.
fn episode(s: &mut Said) -> (Option<i64>, bool) {
    let Some(i) = s.low.iter().position(|w| matches!(w.as_str(), "episode" | "episodes" | "chapter")) else { return (None, false) };
    // by its number, after it or before ("the third episode of")
    if let Some((n, used)) = number(&s.low[i + 1..]) {
        s.cut(i, 1 + used);
        while s.front(&["of", "from", "the", "in"]) {}
        while s.back(&["the", "of", "from", "on", "at"]) {}
        return (Some(n), true);
    }
    const LEAD: &[&str] = &["my", "the", "next", "following", "unseen", "unwatched", "unread", "new", "newest", "latest", "last", "most", "recent", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];
    if !s.low[..i].iter().all(|w| LEAD.contains(&w.as_str())) {
        return (None, false);
    }
    // what comes after: "of One Piece", "I haven't yet seen from that anime"
    let of = s.low[i..].iter().position(|w| matches!(w.as_str(), "of" | "from" | "in" | "for")).map(|j| i + j);
    let Some(of) = of.filter(|of| of + 1 < s.low.len()) else { return (None, false) };
    let lead: Vec<String> = s.low[..i].to_vec();
    s.cut(0, of + 1);
    s.back(&["i haven't seen", "i haven't watched", "i haven't seen yet", "i haven't watched yet", "that i haven't seen", "that i haven't watched", "that i haven't seen yet"]);
    let any = |all: &[&str]| lead.iter().any(|w| all.contains(&w.as_str()));
    let n = lead.iter().find_map(|w| ordinal(w)).or_else(|| (any(&["newest", "latest", "new", "recent"]) || any(&["last"]) && !any(&["next"])).then_some(0));
    (n.filter(|_| !any(&["unseen", "unwatched"])), true)
}

/// Whether what's to be opened is something that was spoken of.
fn spoken(all: &Said, how: How) -> Option<Spoken> {
    let mut s = Said { raw: all.raw.clone(), low: all.low.clone() };
    let mut out = Spoken { how, kind: String::new(), nth: 0, other: false, words: String::new() };
    let mut points = s.out(SAID);
    while s.out(SAID) {}
    // "the page for me to watch", "the page of that video"
    if s.out(&["the page of", "the page for", "page of", "page for", "the page about", "page about"]) && s.low.is_empty() {
        points = true;
    }
    let first = s.low.first().cloned().unwrap_or_default();
    match first.as_str() {
        "it" | "this" | "that" | "these" | "those" | "them" => {
            // "that anime page" points, "This Is Us" and "It Follows" are titles
            let rest = &s.low[1..];
            let kind = rest.first().is_none_or(|w| w == "page" || w == "screen" || THINGS.contains(&w.as_str()));
            if !kind && !points {
                return None;
            }
            s.cut(0, 1);
            points = true;
        }
        "the" | "your" => s.cut(0, 1),
        _ => {}
    }
    if s.front(&["other"]) || s.low.first().is_some_and(|w| w == "other") {
        if s.low.first().is_some_and(|w| w == "other") {
            s.cut(0, 1);
        }
        out.other = true;
        points = true;
    }
    // "the second one", "the last video"
    if let Some(w) = s.low.first().cloned() {
        let n = if w == "last" { Some(-1) } else { ordinal(&w) };
        if let Some(n) = n
            && s.low.get(1).is_none_or(|x| x == "one" || x == "result" || points && THINGS.contains(&x.as_str()))
        {
            out.nth = n;
            s.cut(0, 1);
            points = true;
        }
    }
    let thing = THINGS.iter().filter(|t| is(&s.low, t)).max_by_key(|t| count(t)).copied();
    if let Some(t) = thing {
        let alone = s.low.len() == count(t);
        let about = s.low.get(count(t)).is_some_and(|w| matches!(w.as_str(), "on" | "about" | "with" | "called" | "from" | "by" | "of" | "where"));
        let page = s.low.get(count(t)).is_some_and(|w| w == "page") && s.low.len() == count(t) + 1;
        // "the video", "the story about X that you mentioned"; "the news" is a page, and so is "the anime page"
        let a_page = matches!(t, "news" | "anime" | "mail" | "email" | "chat" | "podcast" | "game" | "manga" | "videos" | "stories" | "series" | "show");
        if points || t == "one" && (alone || about) || alone && first == "the" && !a_page || page && points {
            out.kind = if matches!(t, "one" | "ones" | "thing" | "result" | "link" | "title") { String::new() } else { t.rsplit(' ').next().unwrap_or(t).trim_end_matches('s').to_string() };
            if t.starts_with("news") {
                out.kind = "news".into();
            }
            s.cut(0, count(t));
            s.front(&["page"]);
            points = true;
        }
    } else if s.only(&["page", "screen"]) && !s.low.is_empty() && first == "the" {
        s.low.clear();
        s.raw.clear();
        points = true;
    }
    if !points {
        return None;
    }
    while s.low.len() > 1 && s.front(&["on", "about", "with", "called", "from", "by", "of", "where", "the", "page", "that"]) {}
    s.back(&["page", "up", "one"]);
    if s.only(&["page", "one", "it", "that", "you", "on", "about", "the", "of", "screen", "up", "video", "again"]) {
        s.low.clear();
        s.raw.clear();
    }
    out.words = s.text();
    Some(out)
}

/// The name in it without what kind of thing it is: "the channel 9Lana", "Nine Lana's
/// channel", "the video go on doll". And that kind.
pub fn bare(what: &str) -> (String, String) {
    let mut s = Said::of(what);
    let all = s.low.len();
    while s.front(&["the", "a", "my", "that", "this", "page of", "page"]) && s.low.len() > 1 {}
    let mut kind = String::new();
    // "One Piece" isn't a piece
    let named = |t: &&&str| !matches!(**t, "one" | "ones" | "thing" | "title" | "result" | "link");
    if let Some(t) = THINGS.iter().filter(named).filter(|t| is(&s.low, t) && count(t) < s.low.len()).max_by_key(|t| count(t)).copied() {
        s.cut(0, count(t));
        s.front(&["called", "named", "of", "about", "on", "from"]);
        kind = t.into();
    } else {
        s.back(&["page", "'s page"]);
        // written so it's a title: "Tokyo Story", "The Lego Movie"
        let mut last = what.split_whitespace().rev().map(|w| w.chars().next().is_some_and(char::is_uppercase));
        let titled = last.next() == Some(true) && last.next() == Some(true);
        let part = |t: &&&str| titled && matches!(**t, "story" | "stories" | "movie" | "film" | "book" | "novel" | "game" | "show");
        if let Some(t) = THINGS.iter().filter(named).filter(|t| !part(t)).filter(|t| count(t) < s.low.len() && is(&s.low[s.low.len() - count(t)..], t)).max_by_key(|t| count(t)).copied() {
            s.cut(s.low.len() - count(t), count(t));
            s.back(&["the"]);
            kind = t.into();
        }
    }
    if kind.is_empty() && s.low.len() == all {
        return (what.trim().to_string(), kind);
    }
    let name = s.text();
    let name = name.strip_suffix("'s").or_else(|| name.strip_suffix("’s")).unwrap_or(&name).to_string();
    (name, kind)
}

// ── what a question is about ────────────────────────────────────────────────

/// Words of talk: they say nothing of what to look for. "Yes" was looked for in every
/// podcast there is.
const TALK: &str = " yes yeah yep yup no nope ok okay alright right well so now then but if else not don't dont doesn't didn't isn't aren't wasn't haven't hasn't can't cannot won't wouldn't should shouldn't would could might must may shall \
 uh um uhm hm hmm oh ah eh sorry thanks thank please hello hi hey tubcal just only also too still yet already again back even maybe really very quite much many more most less few lot lots bit all some any every each both either neither none \
 something anything everything nothing somebody someone anybody anyone thing things stuff one ones other others another same such like kind sort type way \
 tell told say said saying says talk talked talking speak ask asked asking mention mentioned mentioning call called calling name named give gave given get got getting go goes going gone went come came make made making do doing done let lets let's put take took bring show showed shown showing see saw seen seeing look looked looking looks \
 open opened opening close find found search searched searching list listed lists listing play played playing start started starting stop stopped stopping finish pick choose need needs want wants wanted try know knew think thought mean means meant remember help use used using \
 i'm im i've ive i'd i'll you're you've it's its that's there's what's whats who's where's let us them those these here there up down out off over above below between under along through into onto than as am \
 been being were pause unpause depause resume rewind minimize loud louder quiet volume \
 new newest latest recent recently lately last late current currently today tonight yesterday tomorrow day days week month ago before after earlier later while since until ever never always sometimes often soon time times next first previous \
 room rooms page pages screen section view main home app thingy random interested interesting interest favourite good great nice cool best move moves big small little own really sure actually probably left count number numbers mine ours yours myself yourself ";

pub fn is_talk(w: &str) -> bool {
    TALK.contains(&format!(" {w} "))
}

/// The words that could be in what's looked for.
pub fn telling(words: &str) -> Vec<String> {
    let all: Vec<String> = tubcal_core::ask::terms(words).into_iter().filter(|w| (!is_talk(w) || w == "one") && !w.chars().all(|c| !c.is_alphanumeric())).filter(|w| w.chars().count() > 1 || !w.is_ascii()).collect();
    // "One Piece", but not "one"
    if all.iter().all(|w| w == "one") { Vec::new() } else { all }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_(q: &str) -> (How, String, Option<i64>) {
        match meant(q, false) {
            Meant::Open(o) => (o.how, o.what, o.episode),
            m => panic!("{q}: {m:?}"),
        }
    }
    fn said(q: &str) -> Spoken {
        match meant(q, false) {
            Meant::Spoken(s) => s,
            m => panic!("{q}: {m:?}"),
        }
    }

    #[test]
    fn up_is_not_a_name() {
        assert_eq!(open_("Open up news"), (How::Open, "news".into(), None));
        assert_eq!(open_("Uh, open up the chess game").1, "the chess game");
        assert_eq!(open_("Okay then, can you open up my email?").1, "my email");
        assert_eq!(open_("open up my videos page.").1, "my videos page");
        assert_eq!(open_("open up the video go on doll").1, "the video go on doll");
        assert_eq!(open_("Alright, bring up Interstellar please").1, "Interstellar");
        assert_eq!(open_("No, open the video of Minecraft part four.").1, "the video of Minecraft part four");
        assert_eq!(open_("Thank you. Now open my list page.").1, "my list page");
        // the film
        assert_eq!([open_("Open Up").1, open_("Open Up in the Air").1, open_("Open up in the air").1], ["Up", "Up in the Air", "in the air"]);
    }

    #[test]
    fn an_episode_is_the_next_or_a_number() {
        assert_eq!(open_("open up my next unseen episode of One Piece"), (How::Open, "One Piece".into(), None));
        assert_eq!(open_("Blay my next episode of the One Piece").1, "the One Piece");
        assert_eq!(open_("Open up one piece episode one thousand one hundred and seventy four."), (How::Open, "one piece".into(), Some(1174)));
        assert_eq!(open_("Please play episode 3 of Cowboy Bebop"), (How::Play, "Cowboy Bebop".into(), Some(3)));
        assert_eq!(open_("play the latest episode of One Piece").2, Some(0));
        assert_eq!(open_("Playgo on doll from nine lana."), (How::Play, "go on doll from nine lana".into(), None));
        assert_eq!(meant("Playlists are what I like", false), Meant::Other);
        assert_eq!(open_("play the third episode of Monster").2, Some(3));
        assert_eq!(said("Alright, let me start watching the next episode I haven't yet seen from that anime.").kind, "episode");
        assert!(matches!(meant("play my next episode of One Piece", false), Meant::Open(Open { series: true, .. })));
        assert_eq!(open_("The next episode of One peace"), (How::Play, "One peace".into(), None));
        assert_eq!(open_("episode of One Peace.").1, "One Peace");
        assert_eq!([meant("When is the next episode of One Piece?", false), meant("The next episode of One Piece is when?", false)], [Meant::Other, Meant::Other]);
    }

    #[test]
    fn what_was_spoken_of_is_known_again() {
        for q in ["Open it up.", "Yes, open up it.", "open it", "Open up the page for me to watch", "Yes, let me see that video", "Let me watch the video.", "Open up that video.", "show me that", "Play it?", "open the page"] {
            assert!(said(q).words.is_empty(), "{q}: {:?}", said(q));
        }
        assert_eq!(said("open up that story.").kind, "story");
        assert_eq!(said("up that story.").kind, "story");
        assert_eq!(said("No, open up the news story you mentioned above").kind, "news");
        let s = said("Open up the other one on chatbox.");
        assert!(s.other && s.words == "chatbox", "{s:?}");
        assert_eq!(said("Let me see the the thing that you said about Claude").words, "Claude");
        assert_eq!(said("open the second one").nth, 2);
        let s = said("On news, open up the news on chart boards that you mentioned.");
        assert_eq!((s.kind.as_str(), s.words.as_str()), ("news", "chart boards"));
        // names and pages aren't
        for q in ["Open It Follows", "Open This Is Us", "Open the news", "open the anime page", "Go to my list.", "play go on doll from 9lana", "Open The Last of Us", "Play Interstellar from films"] {
            assert!(matches!(meant(q, false), Meant::Open(_)), "{q}: {:?}", meant(q, false));
        }
    }

    #[test]
    fn what_plays_does_as_it_is_told() {
        let c = |q: &str| match meant(q, true) {
            Meant::Player(c) => c,
            m => panic!("{q}: {m:?}"),
        };
        assert_eq!([c("Pause the video, okay?"), c("All right, and pause."), c("Pause the video."), c("Stop it")], [Control::Pause; 4]);
        assert_eq!([c("Resume the video."), c("Depause"), c("Play the video."), c("You can play again."), c("play")], [Control::Go; 5]);
        assert_eq!([c("Jump to second thirty eight."), c("go to 1:30"), c("skip to minute two"), c("go to 2 minutes and 5 seconds")], [Control::To(38.0), Control::To(90.0), Control::To(120.0), Control::To(125.0)]);
        assert_eq!([c("jump to one minute twenty"), c("Jump to one minute and thirty eight."), c("go to an hour ten"), c("go to minute two")], [Control::To(80.0), Control::To(98.0), Control::To(4200.0), Control::To(120.0)]);
        assert_eq!([c("go back a minute"), c("skip a minute and a half")], [Control::By(-60.0), Control::By(90.0)]);
        assert_eq!([c("skip 30 seconds"), c("go back ten seconds"), c("rewind 15 seconds")], [Control::By(30.0), Control::By(-10.0), Control::By(-15.0)]);
        assert_eq!([c("Hey, Tube Car, can you minimize the video?"), c("full screen"), c("exit full screen"), c("close the video")], [Control::Small, Control::Full(true), Control::Full(false), Control::Close]);
        assert_eq!([c("volume 40"), c("turn it down"), c("turn the volume up"), c("mute it")], [Control::Volume(0.4), Control::Louder(-0.15), Control::Louder(0.15), Control::Mute(true)]);
        assert_eq!([c("next video"), c("start over"), c("play at normal speed")], [Control::Next, Control::Again, Control::Speed(1.0)]);
        // with nothing playing they're something else, and names stay names
        assert!(!matches!(meant("Pause the video", false), Meant::Player(_)));
        for q in ["play Interstellar", "play the next episode of One Piece", "Open videos.", "Play it", "What is playing?", "go to my list", "play go on doll from 9lana", "stop the world I want to get off"] {
            assert!(!matches!(meant(q, true), Meant::Player(_)), "{q}: {:?}", meant(q, true));
        }
    }

    #[test]
    fn a_yes_and_a_search() {
        assert_eq!([meant("Yes.", false), meant("Yeah, do it", false), meant("sure, go ahead", false)], [Meant::Yes, Meant::Yes, Meant::Yes]);
        assert_eq!([meant("No.", false), meant("Right", false), meant("thanks", false)], [Meant::Other, Meant::Other, Meant::Other]);
        let s = |q: &str| match meant(q, false) {
            Meant::Search { words, on } => (words, on),
            m => panic!("{q}: {m:?}"),
        };
        assert_eq!(s("Alright now so search on YouTube pew the pie"), ("pew the pie".into(), "youtube".into()));
        assert_eq!(s("Search for Minecraft PewDiePie."), ("Minecraft PewDiePie".into(), "".into()));
        assert_eq!(s("search YouTube for how to sharpen a knife").0, "how to sharpen a knife");
        assert_eq!(s("find lo-fi beats on youtube"), ("lo-fi beats".into(), "youtube".into()));
        for q in ["Find my flight", "search for it", "find the best film of 2020", "What did you find?"] {
            assert_eq!(meant(q, false), Meant::Other, "{q}");
        }
    }

    #[test]
    fn a_name_said_again_is_only_a_name() {
        let r = |q: &str| renamed(q);
        assert_eq!([r("One peace"), r("Nine lana's channel."), r("It's Minecraft pew the pie"), r("No, 9lana")], [Some("One peace".into()), Some("Nine lana's channel".into()), Some("Minecraft pew the pie".into()), Some("9lana".into())]);
        for q in ["One piece isn't an object.", "You haven't.", "But you should.", "Sorry.", "Yes.", "What is One Piece?", "Reading?", "Never mind", "Thank you"] {
            assert_eq!(r(q), None, "{q}");
        }
    }

    #[test]
    fn an_offer_is_known_when_it_is_taken() {
        assert_eq!(offered("Nothing is called that. Would you like me to open the Mail room so you can compose a new email?"), Some("open the Mail room"));
        assert_eq!(offered("I found the video. Would you like me to open it for you to watch again?"), Some("open it for you to watch again"));
        assert!(said("open it for you to watch again").words.is_empty());
        assert_eq!(offered("Would you like me to open the Mail room or the Chat?"), None);
        assert_eq!(offered("It's open."), None);
    }

    #[test]
    fn a_question_is_for_the_model() {
        for q in ["What is the anime one piece about?", "Show me how to cook rice", "Open it and tell me who made it", "Show me something good", "Who plays Tony?", "Tell me where I am in one piece.", "play a random anime", "What did I save?"] {
            assert_eq!(meant(q, false), Meant::Other, "{q}");
        }
    }

    #[test]
    fn the_kind_is_not_the_name() {
        let b = |s: &str| bare(s);
        assert_eq!(b("Tokyo Story"), ("Tokyo Story".into(), String::new()));
        assert_eq!(b("the tides story"), ("tides".into(), "story".into()));
        assert_eq!(b("Nine lana's channel"), ("Nine lana".into(), "channel".into()));
        assert_eq!(b("the video go on doll"), ("go on doll".into(), "video".into()));
        assert_eq!(b("the film Seven Samurai"), ("Seven Samurai".into(), "film".into()));
        assert_eq!(b("tokyo story"), ("tokyo".into(), "story".into()));
        assert_eq!(b("One peace"), ("One peace".into(), "".into()));
        assert_eq!(b("Interstellar"), ("Interstellar".into(), "".into()));
    }

    #[test]
    fn a_goodbye_ends_it() {
        for q in ["Thank you, that's all.", "That's all for now, thanks.", "Goodbye.", "Okay, bye bye!", "No, nothing else, thank you.", "Good night, Tubcal.", "Stop listening.", "Alright, we're done."] {
            assert!(bye(q), "{q}");
        }
        for q in ["Thank you.", "Is that all?", "That's all I know about the film.", "Play Goodbye Lenin", "Stop.", "That's it.", "Tell me all that's new.", "What's in it for me"] {
            assert!(!bye(q), "{q}");
        }
    }

    #[test]
    fn talk_is_not_looked_for() {
        for q in ["Yes.", "Yes, show me.", "But you should.", "Let me say that", "Thank you. Now open", "at what time?"] {
            assert!(telling(q).is_empty(), "{q}: {:?}", telling(q));
        }
        assert_eq!(telling("What did I talk to Stefan about"), ["stefan"]);
        assert_eq!(telling("Tell me where I am in One Piece"), ["one", "piece"]);
        assert!(telling("the other one").is_empty());
        assert_eq!(telling("When is my flight to Kyoto?"), ["flight", "kyoto"]);
    }
}

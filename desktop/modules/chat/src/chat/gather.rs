//! What Chat works out without a window: the list's order and words, how a
//! conversation is laid out in lines, and what a file, a day or a name is
//! called. The room on the phone is built from this too (android/native/chat).

use crate::matrix::engine::Notice;
use crate::matrix::find::Person;
use crate::matrix::rooms::{Card, Ring};
use crate::matrix::send;
use crate::matrix::talk::{Body, Line, Message, Sending, yours};
use emojis::Group;
use std::collections::HashSet;
use std::sync::Arc;
use tubcal_core::fmt;

// ── the list ─────────────────────────────────────────────────────────────────

pub fn key(account: &str, room: &str) -> String {
    format!("{account}|{room}")
}

pub fn split(key: &str) -> Option<(String, String)> {
    let (a, r) = key.split_once('|')?;
    Some((a.to_string(), r.to_string()))
}

/// "14:32", "Yesterday", "Tue", "3 Mar".
pub fn when(at: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    match fmt::day_label(at).as_str() {
        "Today" => fmt::clock_at(at),
        "Yesterday" => "Yesterday".into(),
        d if !d.contains(' ') => d.chars().take(3).collect(),
        _ => fmt::date(at),
    }
}

/// Pinned first, what you put aside last, and the latest before the rest.
pub fn order(a: &Card, b: &Card) -> std::cmp::Ordering {
    b.favourite.cmp(&a.favourite).then(a.low.cmp(&b.low)).then(b.at.cmp(&a.at)).then(a.name.cmp(&b.name))
}

pub fn is_new(c: &Card) -> bool {
    c.unread > 0 || c.mentions > 0 || c.marked
}

pub fn wanted(c: &Card, filter: &str, find: &str, inside: Option<&HashSet<String>>, open: Option<&str>) -> bool {
    if c.moved.is_some() {
        return false;
    }
    if !find.is_empty() {
        // what you look for is looked for everywhere
        return find.split_whitespace().all(|w| c.name.to_lowercase().contains(w) || c.alias.as_deref().unwrap_or("").to_lowercase().contains(w) || c.other.as_deref().unwrap_or("").to_lowercase().contains(w));
    }
    if inside.is_some_and(|i| !i.contains(&c.id)) {
        return false;
    }
    match filter {
        "people" => c.direct,
        "groups" => !c.direct,
        "unread" => is_new(c) || open.is_some_and(|k| k == key(&c.account, &c.id)),
        _ => true,
    }
}

pub fn asker(c: &Card, name: &str, id: &str) -> String {
    let who = if name.is_empty() || name == id { id.to_string() } else { format!("{name} ({id})") };
    if c.direct {
        format!("{who} wants to write to you")
    } else if c.space {
        format!("{who} invites you to a space, a group of rooms")
    } else {
        format!("{who} invites you")
    }
}

/// "Anna" of "Anna Bell": the list is narrow.
pub fn first_name(n: &str) -> &str {
    n.split_whitespace().next().unwrap_or(n)
}

/// What a room adds to the number beside "Chat".
pub fn loud(c: &Card) -> u64 {
    if c.invite.is_some() || c.moved.is_some() {
        return 0;
    }
    match c.ring {
        Ring::All => c.unread.max(u64::from(c.marked)),
        Ring::Mentions => c.mentions,
        Ring::Never => 0,
    }
}

// ── lines ────────────────────────────────────────────────────────────────────

/// Messages closer together than this, by one person, are one stretch.
pub const STRETCH: i64 = 5 * 60;

/// What a line on the page is made from. The same plan isn't made twice.
#[derive(Clone)]
pub struct Plan {
    pub key: String,
    pub line: Arc<Line>,
    pub first: bool,
    pub last: bool,
    pub lit: bool,
    pub open: bool,
    pub busy: bool,
    pub column: bool,
    /// It can't go out before one above it does.
    pub waits: bool,
    /// The lines folded into this one, for joins and the like.
    pub folded: Vec<Arc<Line>>,
    pub today: i64,
}

impl Plan {
    pub fn same(&self, o: &Plan) -> bool {
        self.key == o.key
            && Arc::ptr_eq(&self.line, &o.line)
            && (self.first, self.last, self.lit, self.open, self.busy, self.column, self.waits, self.today)
                == (o.first, o.last, o.lit, o.open, o.busy, o.column, o.waits, o.today)
            && self.folded.len() == o.folded.len()
            && self.folded.iter().zip(&o.folded).all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

/// A conversation's lines, and how much of it is on the page.
pub struct Page<'a> {
    pub lines: &'a [(String, Arc<Line>)],
    pub shown: usize,
    /// One column, not slips on two sides.
    pub column: bool,
    pub lit: Option<&'a str>,
    /// Lines whose hidden words you opened, and lines whose file is on its way.
    pub open: &'a HashSet<String>,
    pub busy: &'a HashSet<String>,
}

/// Which lines are on the page, and how each is drawn.
pub fn plan(o: &Page) -> Vec<Plan> {
    let from = o.lines.len().saturating_sub(o.shown);
    let today = fmt::day_start(0);
    let mut out: Vec<Plan> = Vec::new();
    let mut stuck = o.lines[..from].iter().any(|(_, l)| matches!(&**l, Line::Message(m) if matches!(m.state, Sending::Failed(_))));
    for (key, line) in &o.lines[from..] {
        let mut waits = false;
        if let Line::Message(m) = &**line {
            waits = stuck && matches!(m.state, Sending::Going(_));
            stuck |= matches!(m.state, Sending::Failed(_));
        }
        if let (Line::Note { .. }, Some(last)) = (&**line, out.last_mut())
            && matches!(&*last.line, Line::Note { .. })
        {
            last.folded.push(line.clone());
            continue;
        }
        let first = match (&**line, out.last().map(|p| &*p.line)) {
            (Line::Message(m), Some(Line::Message(b))) => b.sender != m.sender || m.at - b.at > STRETCH || matches!(m.body, Body::Text { emote: true, .. }),
            _ => true,
        };
        if !first && let Some(p) = out.last_mut() {
            p.last = false;
        }
        out.push(Plan {
            key: key.clone(),
            line: line.clone(),
            first,
            last: true,
            lit: o.lit == Some(key.as_str()),
            open: o.open.contains(key),
            busy: o.busy.contains(key),
            column: o.column,
            waits,
            folded: vec![],
            today: if matches!(&**line, Line::Day(_)) { today } else { 0 },
        });
    }
    // a day with nothing under it yet, or two in a row
    let mut i = 0;
    while i < out.len() {
        let day = matches!(&*out[i].line, Line::Day(_));
        let next = out.get(i + 1).map(|p| &*p.line);
        if day && (next.is_none() || matches!(next, Some(Line::Day(_)))) {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

const DAYS: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

pub fn day(at: i64) -> (String, String) {
    use chrono::{Datelike, Local, TimeZone};
    let Some(d) = Local.timestamp_opt(at, 0).single() else { return Default::default() };
    let l = fmt::day_label(at);
    let words = match l.as_str() {
        "Today" | "Yesterday" => l,
        _ if d.year() == Local::now().year() => d.format("%A %-d %B").to_string(),
        _ => d.format("%A %-d %B %Y").to_string(),
    };
    (words, DAYS[d.weekday().num_days_from_sunday() as usize].to_string())
}

pub fn kind_words(name: &str, mime: &str, size: u64) -> String {
    let ext = name.rsplit_once('.').map(|(_, e)| e).filter(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric())).map(str::to_uppercase);
    let kind = ext.unwrap_or_else(|| mime.split('/').next_back().unwrap_or("File").to_uppercase());
    if size > 0 { format!("{kind} · {}", send::size_words(size)) } else { kind }
}

/// What happened between two messages, in one line: "Anna started this
/// conversation and invited you · You joined".
pub fn note(p: &Plan) -> String {
    const START: &str = "started this conversation";
    // how a new conversation is set up says nothing to anyone
    let setup = |w: &str| matches!(w, "joined" | "turned on encryption" | "changed who can join" | "changed who can read earlier messages" | "changed what it’s about" | "changed its picture") || w.starts_with("named it ");
    let mut by: Vec<(String, Vec<String>)> = vec![];
    let mut starter = None;
    for l in std::iter::once(&p.line).chain(&p.folded) {
        let Line::Note { who, mine, words } = &**l else { continue };
        if words == START {
            starter = Some(who.clone());
        } else if starter.as_ref() == Some(who) && setup(words) {
            continue;
        }
        let (who, words) = if *mine { ("You".to_string(), yours(words)) } else { (who.clone(), words.clone()) };
        match by.last_mut() {
            Some((w, l)) if *w == who => {
                if !l.contains(&words) {
                    l.push(words);
                }
            }
            _ => by.push((who, vec![words])),
        }
    }
    // "invited Ann, invited Ben" is one thing
    for (_, l) in &mut by {
        let guests: Vec<String> = l.iter().filter_map(|w| w.strip_prefix("invited ").map(str::to_string)).collect();
        if guests.len() > 1 {
            let at = l.iter().position(|w| w.starts_with("invited ")).unwrap_or(0);
            l.retain(|w| !w.starts_with("invited "));
            l.insert(at.min(l.len()), format!("invited {}", names(&guests)));
        }
    }
    let one = |(who, l): &(String, Vec<String>)| match l.as_slice() {
        [a] => format!("{who} {a}"),
        [a @ .., z] => format!("{who} {} and {z}", a.join(", ")),
        [] => String::new(),
    };
    // several people who did the same thing
    if by.len() > 1 && by.iter().all(|b| b.1 == by[0].1) {
        let who: Vec<String> = by.iter().map(|b| b.0.clone()).collect();
        return format!("{} {}", names(&who), by[0].1.join(", "));
    }
    let n = by.len();
    let said: Vec<String> = by.iter().take(if n > 3 { 2 } else { 3 }).map(one).collect();
    if n > 3 { format!("{} · and {} more", said.join(" · "), n - 2) } else { said.join(" · ") }
}

pub fn names(n: &[String]) -> String {
    match n {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

pub fn words_of(m: &Message) -> Option<String> {
    match &m.body {
        Body::Text { words, .. } => Some(words.text.clone()),
        Body::Picture { caption, .. } | Body::Video { caption, .. } | Body::Sound { caption, .. } | Body::File { caption, .. } => caption.as_ref().map(|c| c.text.clone()),
        _ => None,
    }
}

/// The file in a message: where it is, and what it's called.
pub fn file_of(m: &Message) -> Option<(String, String)> {
    let named = |full: &str, name: &str, or: &str| Some((full.to_string(), if name.trim().is_empty() { or.to_string() } else { safe_name(name) }));
    match &m.body {
        Body::Picture { full, name, .. } => named(full, name, "picture"),
        Body::Video { full, name, .. } => named(full, name, "video.mp4"),
        Body::Voice { full, .. } => named(full, "", &format!("voice {}.ogg", fmt::long_date(m.at))),
        Body::Sound { full, name, .. } => named(full, name, "sound"),
        Body::File { full, name, .. } => named(full, name, "file"),
        _ => None,
    }
}

pub fn same_address(a: &str, b: &str) -> bool {
    let u = |s: &str| url::Url::parse(s).map(|u| u.to_string()).unwrap_or_else(|_| s.to_string());
    let plain = |s: String| s.replace("%28", "(").replace("%29", ")");
    plain(u(a)) == plain(u(b))
}

/// A message in one line, for the field's reply and edit bars.
pub fn said_short(m: &Message) -> String {
    match words_of(m) {
        Some(w) if !w.trim().is_empty() => crate::blocks::cut(&w.split_whitespace().collect::<Vec<_>>().join(" "), 140),
        _ => match &m.body {
            Body::Picture { .. } => "A picture".into(),
            Body::Video { .. } => "A video".into(),
            Body::Voice { .. } => "A voice message".into(),
            Body::Sound { name, .. } | Body::File { name, .. } => name.clone(),
            Body::Poll { question, .. } => question.clone(),
            Body::Place { .. } => "A place".into(),
            _ => String::new(),
        },
    }
}

/// A name that is only a name: no folders, nothing unseen, not too long, and
/// its ending is what it looks like.
pub fn safe_name(name: &str) -> String {
    let n: String = name
        .chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{ad}'))
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let n = n.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    let n = if n.chars().count() > 120 {
        let (stem, ext) = n.rsplit_once('.').filter(|(_, e)| e.len() <= 8).unwrap_or((n.as_str(), ""));
        let stem: String = stem.chars().take(100).collect();
        if ext.is_empty() { stem } else { format!("{stem}.{ext}") }
    } else {
        n
    };
    let stem = n.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if n.is_empty() {
        "file".into()
    } else if reserved {
        format!("_{n}")
    } else {
        n
    }
}

// ── writing ──────────────────────────────────────────────────────────────────

/// A wave in at most `n` steps, each as loud as its loudest moment. Someone who
/// speaks softly still gets a wave to look at; silence stays flat.
pub fn shape(w: &[f32], n: usize) -> Vec<f32> {
    let top = w.iter().copied().fold(0.0, f32::max);
    let up = if top > 0.04 { (0.95 / top).clamp(1.0, 4.0) } else { 1.0 };
    if w.len() <= n {
        return w.iter().map(|v| v * up).collect();
    }
    (0..n).map(|i| w[i * w.len() / n..((i + 1) * w.len() / n).max(i * w.len() / n + 1)].iter().copied().fold(0.0, f32::max) * up).collect()
}

/// The name that's being written at the cursor: where its "@" is, and what
/// comes after it.
pub fn naming(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before = text.get(..cursor)?;
    let at = before.rfind('@')?;
    let name = &before[at + 1..];
    let fresh = before[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '“' | '「'));
    let may = name.chars().count() <= 30 && !name.contains('\n') && name.matches(' ').count() <= 1 && !name.starts_with(' ');
    (fresh && may).then(|| (at, name.to_lowercase()))
}

pub fn fits(p: &Person, want: &str) -> Option<u8> {
    let n = p.name.to_lowercase();
    let id = p.id.trim_start_matches('@').to_lowercase();
    if n.starts_with(want) {
        Some(0)
    } else if n.split_whitespace().any(|w| w.starts_with(want)) {
        Some(1)
    } else if id.starts_with(want) {
        Some(2)
    } else {
        None
    }
}

// ── a list's line, a person, a notice ───────────────────────────────────────

/// Whose the newest words of a conversation are, and the words.
pub fn newest(c: &Card) -> (String, String) {
    let who = if c.noted { "" } else if c.mine { "You" } else if c.direct { "" } else { first_name(&c.who) };
    let words = match (c.noted && !c.words.is_empty(), c.mine) {
        (true, true) => format!("You {}", yours(&c.words)),
        (true, false) if !c.who.is_empty() => format!("{} {}", first_name(&c.who), c.words),
        _ => c.words.clone(),
    };
    (who.to_string(), words)
}

/// Whether what's said there can be read by others: a title, and what it means.
pub fn lock_words(encrypted: bool, public: bool) -> (&'static str, &'static str) {
    match (encrypted, public) {
        (true, _) => ("Encrypted", "Only the people in it can read the messages. The servers can see who is in it and when they write."),
        (false, true) => ("Public, not encrypted", "Anyone can join and read this room, and so can the servers."),
        (false, false) => ("Not encrypted", "The servers can read the messages. Once you turn encryption on, it can't be turned off."),
    }
}

/// Whether somebody is who they say they are, as far as you've made sure.
pub fn sure_words(me: bool, sure: &str) -> &'static str {
    match sure {
        _ if me => "This is you.",
        "yes" => "You've checked that it's really them.",
        "changed" => "You had checked them, and since then their identity or yours is new. If it isn't yours, ask them why, another way than here.",
        _ => "Not verified yet. Messages are encrypted either way. Verifying makes sure nobody is posing as them.",
    }
}

/// What a notice says: nothing of the message unless you asked for it.
pub fn notice(n: &Notice, show: bool) -> (String, String) {
    if n.invite {
        let title = if n.direct { format!("{} wants to write to you", n.who) } else { format!("{} invites you", n.who) };
        return (title, if n.direct { String::new() } else { n.room_name.clone() });
    }
    let title = if n.direct { n.who.clone() } else { format!("{} · {}", n.who, n.room_name) };
    (title, if show { n.words.clone() } else { "A new message".into() })
}

// ── emoji ────────────────────────────────────────────────────────────────────

/// The emoji you can pick, by group: what it goes by, its name, one of them.
pub const GROUPS: [(&str, &str, &str, &[Group]); 8] = [
    ("faces", "Faces", "🙂", &[Group::SmileysAndEmotion]),
    ("people", "People", "👋", &[Group::PeopleAndBody]),
    ("nature", "Nature", "🌿", &[Group::AnimalsAndNature]),
    ("food", "Food", "🍵", &[Group::FoodAndDrink]),
    ("places", "Places", "🚲", &[Group::TravelAndPlaces]),
    ("play", "Activities", "🎏", &[Group::Activities]),
    ("things", "Things", "💡", &[Group::Objects]),
    ("signs", "Signs and flags", "💮", &[Group::Symbols, Group::Flags]),
];
/// What you see before you've used any.
pub const USUAL: [&str; 24] =
    ["👍", "❤️", "😂", "😊", "🙏", "👏", "🎉", "😮", "😢", "🤔", "👀", "🔥", "✨", "😅", "🥲", "😌", "🌸", "🍵", "🌙", "☀️", "✅", "👋", "💮", "🍀"];

/// Who's in the call that goes on, besides you.
pub fn in_call(names: &[String], elsewhere: bool) -> String {
    match (names, elsewhere) {
        ([], _) => "You’re in a call here, on another device".into(),
        ([a], false) => format!("{a} is in a call here"),
        ([a, b], false) => format!("{a} and {b} are in a call here"),
        ([a, b, rest @ ..], false) => format!("{a}, {b} and {} are in a call here", if rest.len() == 1 { "one other".into() } else { format!("{} others", rest.len()) }),
        ([a], true) => format!("In a call with {a}, on another device"),
        (l, true) => format!("In a call with {} others, on another device", l.len()),
    }
}

/// How well an emoji answers to a word: its short name first.
pub fn emoji_fits(e: &emojis::Emoji, want: &str) -> Option<u8> {
    let codes = || e.shortcodes();
    if codes().any(|c| c == want) {
        Some(0)
    } else if codes().any(|c| c.starts_with(want)) || e.name().starts_with(want) {
        Some(1)
    } else if e.name().split([' ', '-']).any(|w| w.starts_with(want)) {
        Some(2)
    } else if e.name().contains(want) || codes().any(|c| c.contains(want)) {
        Some(3)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::talk::Words;
    use matrix_sdk_ui::timeline::TimelineEventItemId;

    fn c(id: &str, at: i64) -> Card {
        Card { account: "a".into(), id: id.into(), name: id.into(), at, ..Default::default() }
    }

    fn msg(who: &str, at: i64) -> Arc<Line> {
        Arc::new(Line::Message(Box::new(Message {
            item: TimelineEventItemId::TransactionId("t".into()),
            event: Some(format!("${who}{at}")),
            sender: who.into(),
            name: who.into(),
            avatar: None,
            mine: false,
            at,
            body: Body::Text { words: Words { text: "a".into(), html: None }, emote: false, notice: false, emoji: false },
            reply: None,
            reactions: vec![],
            edited: false,
            state: Sending::Sent,
            shield: None,
            readers: vec![],
            can_edit: false,
            can_reply: true,
            loud: false,
            letter: None,
        })))
    }
    fn event(who: &str, words: &str) -> Arc<Line> {
        Arc::new(Line::Note { who: who.into(), mine: who == "me", words: words.into() })
    }
    fn laid(l: Vec<Arc<Line>>, column: bool) -> Vec<Plan> {
        let lines: Vec<_> = l.into_iter().enumerate().map(|(i, l)| (format!("k{i}"), l)).collect();
        let none = HashSet::new();
        plan(&Page { lines: &lines, shown: 110, column, lit: None, open: &none, busy: &none })
    }

    #[test]
    fn pinned_first_put_aside_last_and_the_latest_before_the_rest() {
        let mut l = [c("old", 1), c("new", 9), Card { favourite: true, ..c("pin", 2) }, Card { low: true, ..c("low", 99) }];
        l.sort_by(order);
        assert_eq!(l.map(|c| c.id), ["pin", "new", "old", "low"]);
    }

    #[test]
    fn only_what_should_ring_counts() {
        assert_eq!(loud(&Card { unread: 3, ..c("a", 1) }), 3);
        assert_eq!(loud(&Card { unread: 3, ring: Ring::Never, ..c("a", 1) }), 0);
        assert_eq!(loud(&Card { unread: 3, mentions: 1, ring: Ring::Mentions, ..c("a", 1) }), 1);
        assert_eq!(loud(&Card { marked: true, ..c("a", 1) }), 1);
    }

    #[test]
    fn finding_looks_at_names_and_addresses() {
        let t = Card { name: "Tea House".into(), alias: Some("#tea:example.org".into()), ..c("!r", 1) };
        assert!(wanted(&t, "people", "house te", None, None));
        assert!(wanted(&t, "all", "#tea", None, None));
        assert!(!wanted(&t, "all", "coffee", None, None));
        assert!(!wanted(&t, "people", "", None, None) && wanted(&t, "groups", "", None, None));
        assert!(!wanted(&t, "all", "", Some(&HashSet::new()), None));
        assert_eq!(split("acc|!room:x.org"), Some(("acc".into(), "!room:x.org".into())));
    }

    #[test]
    fn a_stretch_by_one_person_is_one_stretch() {
        let p = laid(vec![Arc::new(Line::Day(0)), msg("a", 0), msg("a", 60), msg("b", 70), msg("a", 80), msg("a", 80 + STRETCH + 1)], true);
        let f: Vec<(bool, bool)> = p[1..].iter().map(|p| (p.first, p.last)).collect();
        assert_eq!(f, [(true, false), (false, true), (true, true), (true, true), (true, true)]);
    }

    #[test]
    fn joins_fold_into_one_line_and_empty_days_go() {
        let day = |n| Arc::new(Line::Day(n));
        let said = |l: Vec<Arc<Line>>| note(&laid(l, true)[0]);
        let p = laid(vec![day(0), day(9), event("Ann", "joined"), event("Ben", "joined"), msg("a", 0), day(99)], true);
        assert_eq!(p.len(), 3);
        assert_eq!(note(&p[1]), "Ann and Ben joined");
        assert_eq!(said(["Ann", "Ben", "Cy", "Di"].map(|n| event(n, "joined")).to_vec()), "Ann, Ben and 2 more joined");
        let start = ["started this conversation", "joined", "changed who can join", "turned on encryption", "invited Ann"].map(|w| event("me", w));
        assert_eq!(said(start.into_iter().chain([event("Ann", "joined")]).collect()), "You started this conversation and invited Ann · Ann joined");
        let guests = ["started this conversation", "joined", "invited Ann", "invited Ben", "invited Cy"].map(|w| event("me", w));
        assert_eq!(said(guests.to_vec()), "You started this conversation and invited Ann, Ben and Cy");
        assert_eq!(said(vec![event("me", "is now called M"), event("me", "changed their picture")]), "You are now called M and changed your picture");
        assert_eq!(said(vec![event("A", "joined"), event("B", "left"), event("C", "left"), event("D", "joined")]), "A joined · B left · and 2 more");
    }

    #[test]
    fn only_a_page_of_a_long_conversation_is_drawn() {
        let p = laid((0..500).map(|i| msg("a", i)).collect(), false);
        assert_eq!(p.len(), 110);
        assert_eq!(p.last().unwrap().key, "k499");
    }

    #[test]
    fn who_reacted_and_what_a_file_is() {
        let l: Vec<String> = ["A", "B", "C", "D"].map(String::from).to_vec();
        assert_eq!(names(&l[..2]), "A and B");
        assert_eq!(names(&l[..3]), "A, B and C");
        assert_eq!(names(&l), "A, B and 2 more");
        assert_eq!(kind_words("a b.pdf", "application/pdf", 2048), "PDF · 2 KB");
        assert_eq!(kind_words("noext", "image/png", 0), "PNG");
        assert!(same_address("https://a.org/x_(b)", "https://a.org/x_%28b%29"));
    }

    #[test]
    fn the_weekday_is_the_right_kanji() {
        // Tuesday 22 December 2026, noon
        assert_eq!(day(1797940800).1, "火");
    }

    #[test]
    fn a_file_name_is_only_a_name() {
        for (a, b) in [
            ("../../.bashrc", "_.._.bashrc"),
            ("notes.pdf", "notes.pdf"),
            ("a/b\\c:d.txt", "a_b_c_d.txt"),
            // this one shows as "annexe.pdf" and is a program
            ("ann\u{202e}fdp.exe", "annfdp.exe"),
            ("  ", "file"),
            (".hidden", "hidden"),
            ("con.txt", "_con.txt"),
            ("trailing. . ", "trailing"),
        ] {
            assert_eq!(safe_name(a), b, "{a:?}");
        }
        let long = safe_name(&format!("{}.pdf", "あ".repeat(400)));
        assert!(long.ends_with(".pdf") && long.chars().count() <= 104);
    }

    #[test]
    fn a_name_is_being_written() {
        assert_eq!(naming("hi @an", 6), Some((3, "an".into())));
        assert_eq!(naming("@", 1), Some((0, "".into())));
        assert_eq!(naming("@Anna B", 7), Some((0, "anna b".into())));
        assert_eq!(naming("a@b.org", 7), None);
        assert_eq!(naming("@anna is here now", 17), None);
        assert_eq!(naming("@an\nna", 6), None);
        // the cursor, not the end
        assert_eq!(naming("hi @an and more", 5), Some((3, "a".into())));
    }

    #[test]
    fn who_a_name_could_be() {
        let p = Person { id: "@ab12:x.org".into(), name: "Anna Bell".into(), ..Default::default() };
        assert_eq!([fits(&p, "ann"), fits(&p, "bell"), fits(&p, "ab1"), fits(&p, "zoe")], [Some(0), Some(1), Some(2), None]);
    }

    #[test]
    fn a_notice_keeps_the_message_to_itself() {
        let n = Notice { account: "a".into(), room: "!r".into(), room_name: "Tea".into(), who: "Anna".into(), direct: false, words: "the secret".into(), invite: false };
        assert_eq!(notice(&n, false), ("Anna · Tea".into(), "A new message".into()));
        assert_eq!(notice(&n, true).1, "the secret");
        assert_eq!(notice(&Notice { direct: true, ..n.clone() }, false).0, "Anna");
        assert_eq!(notice(&Notice { invite: true, ..n }, false), ("Anna invites you".into(), "Tea".into()));
    }

    #[test]
    fn a_shape_keeps_its_loudest() {
        let mut w = vec![0.1; 1000];
        w[437] = 0.95;
        let s = shape(&w, 100);
        assert_eq!((s.len(), s[43], s[44]), (100, 0.95, 0.1));
        // a soft voice is raised, up to four times; next to nothing isn't
        assert_eq!(shape(&[0.1, 0.2], 100), [0.4, 0.8]);
        assert_eq!(shape(&[0.0, 0.03], 100), [0.0, 0.03]);
    }

    #[test]
    fn the_usual_ones_exist_and_words_find_them() {
        for u in USUAL.iter().chain(GROUPS.iter().map(|g| &g.2)) {
            assert!(emojis::get(u).is_some(), "{u}");
        }
        let best = |w: &str| emojis::iter().filter_map(|e| emoji_fits(e, w).map(|f| (f, e.as_str()))).min_by_key(|x| x.0).map(|x| x.1);
        assert_eq!(best("tea"), Some("🍵"));
        assert_eq!(best("heart"), Some("❤️"));
        assert_eq!(best("zzzz"), None);
    }
}

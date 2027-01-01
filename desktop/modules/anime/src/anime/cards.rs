//! What the Anime says in a conversation (`tubcal_core::post`): a title, a character,
//! somebody who made it, an AniList profile, or an invitation to watch together. Each
//! is a message anybody can read, with its AniList address in it, and a card for who
//! has Tubcal.
//!
//! Everything in a card that came was written by somebody else: it says which AniList
//! page it's about, and nothing in it is opened or fetched but from AniList.

use super::{party, shape};
use crate::api::{Get, api, query};
use crate::{fmt, nav, pool, toast};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use tubcal_core::post::{self, Card, Letter, Parcel, Press, Talk};

/// In a letter's body, with the version of how it's written.
pub const MARK: &str = "anime";

/// Something on AniList.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thing {
    /// title | character | staff | studio | user
    pub kind: String,
    pub id: i64,
    pub name: String,
    pub image: String,
    /// "TV · 2023 · 28 episodes", "Voice Actor", …
    pub line: String,
}

pub struct Us;

pub fn init() {
    post::read(&Us);
}

/// There's a Chat to say it in.
pub fn can() -> bool {
    post::carrier().is_some()
}

/// Chat, if it can carry something now; else it's said why not.
pub fn chat() -> Option<&'static dyn post::Carrier> {
    let c = post::carrier()?;
    match c.trouble() {
        Some(why) => {
            toast::bad(&why);
            None
        }
        None => Some(c),
    }
}

// ── what there is to send ────────────────────────────────────────────────────

/// What somebody does, as the other words on a card are written: "Voice actor".
fn job(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|first| first.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect()).unwrap_or_default()
}

impl Thing {
    pub fn title(m: &Value) -> Option<Self> {
        let year = m.i("year").or_else(|| m.i("start_year")).map(|y| y.to_string()).unwrap_or_default();
        let eps = m.i("episodes").filter(|n| *n > 1).map(|n| format!("{n} episodes")).unwrap_or_default();
        let line = [shape::format_word(m.s("format")), year, eps].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" · ");
        Some(Thing { kind: "title".into(), id: m.i("id")?, name: m.s("title").into(), image: m.s("cover").into(), line })
    }

    /// A character, somebody on a staff, or a studio.
    pub fn of(kind: &str, v: &Value) -> Option<Self> {
        let line = match kind {
            "character" => [v.list("appearances").first().map(|a| a.at("media")), Some(v.at("from"))].into_iter().flatten().map(|m| m.s("title")).find(|t| !t.is_empty()).unwrap_or_default().into(),
            "staff" => job(v.list("occupations").first().and_then(Value::as_str).unwrap_or_default()),
            _ => String::new(),
        };
        Some(Thing { kind: kind.into(), id: v.i("id")?, name: v.s("name").into(), image: v.s("image").into(), line })
    }

    pub fn user(v: &Value) -> Option<Self> {
        let image = [v.s("avatar_url"), v.s("avatar")].into_iter().find(|a| !a.is_empty()).unwrap_or_default().into();
        Some(Thing { kind: "user".into(), id: v.i("id")?, name: v.s("name").into(), image, line: String::new() })
    }

    /// You, as AniList knows you.
    pub fn me() -> Option<Self> {
        Self::user(&super::viewer()).filter(|t| super::connected() && !t.name.is_empty())
    }

    fn web(&self) -> String {
        match self.kind.as_str() {
            "title" => format!("https://anilist.co/anime/{}", self.id),
            "user" => format!("https://anilist.co/user/{}", self.name),
            k => format!("https://anilist.co/{k}/{}", self.id),
        }
    }

    fn route(&self) -> String {
        match self.kind.as_str() {
            "staff" => format!("person:{}", self.id),
            "user" => format!("user:{}", self.name),
            k => format!("{k}:{}", self.id),
        }
    }

    fn body(&self, note: &str) -> Value {
        json!({ MARK: 1, "kind": self.kind, "told": true, "id": self.id, "title": self.name, "image": self.image, "line": self.line, "note": note })
    }

    /// As it reads anywhere else.
    fn words(&self, note: &str) -> String {
        let name = match self.kind.as_str() {
            "user" => format!("{} on AniList", self.name),
            _ => self.name.clone(),
        };
        let said = format!("{name}\n{}", self.web());
        if note.is_empty() { said } else { format!("{note}\n\n{said}") }
    }

    pub fn card(&self) -> Card {
        let kind = match self.kind.as_str() {
            "title" => "Anime",
            "character" => "Character",
            "studio" => "Studio",
            "user" => "AniList profile",
            // what they do says it better
            _ if !self.line.is_empty() => &self.line,
            _ => "Staff",
        };
        Card {
            kind: kind.into(),
            picture: self.image.clone(),
            round: self.kind == "user",
            title: self.name.clone(),
            line: if self.kind == "staff" { String::new() } else { self.line.clone() },
            ..Default::default()
        }
    }

    /// Out of a letter that came. None: it isn't one, or something in it can't be.
    fn read(b: &Value) -> Option<Self> {
        let kind = b.s("kind");
        let t = Thing { kind: kind.into(), id: id(b.i("id"))?, name: words(b.s("title"), 200)?, image: picture(b.s("image")), line: words(b.s("line"), 120).unwrap_or_default() };
        match kind {
            "title" | "character" | "staff" | "studio" => Some(t),
            // it goes into an address
            "user" if t.name.len() <= 40 && t.name.chars().all(|c| c.is_ascii_alphanumeric()) => Some(t),
            _ => None,
        }
    }
}

pub fn id(n: Option<i64>) -> Option<i64> {
    n.filter(|n| (1..1 << 31).contains(n))
}

/// Words of somebody's, on one line.
pub fn words(s: &str, most: usize) -> Option<String> {
    let s: String = s.chars().filter(|c| !c.is_control()).take(most).collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// A picture is only fetched from AniList: any other address would tell whoever wrote
/// it that it was seen, and from where.
pub fn picture(url: &str) -> String {
    let fit = url.starts_with("https://s4.anilist.co/") && url.len() < 300 && url.chars().all(|c| c.is_ascii_graphic());
    if fit { url.into() } else { String::new() }
}

// ── sending ──────────────────────────────────────────────────────────────────

/// Share something, and ask where.
pub fn share(t: Option<Thing>) {
    let (Some(t), Some(c)) = (t, chat()) else { return };
    c.pick(Parcel { heading: "Share in Chat".into(), button: "Send".into(), card: t.card(), sealed: false, dial: None, send: Box::new(move |to, note, _| send(to, &t, note, true)) });
}

/// `away`: it's sent from somewhere else, so you're told that it went.
pub fn send(to: &Talk, t: &Thing, note: &str, away: bool) {
    let Some(c) = chat() else { return };
    let (place, talk) = (to.name.clone(), to.talk.clone());
    c.share(
        &to.talk,
        t.body(note),
        Some(t.words(note)),
        false,
        Box::new(move |r| match r {
            Ok(()) if !away => {}
            Ok(()) => toast::offer(&format!("Sent to {place}"), "Open", move || {
                if let Some(c) = post::carrier() {
                    c.open(&talk);
                }
            }),
            Err(e) => toast::bad(&e),
        }),
    );
}

// ── what came ────────────────────────────────────────────────────────────────

/// Whether you follow somebody on AniList, and they you, as it was when it was asked.
#[derive(Clone, Copy, Default)]
struct Follow {
    known: bool,
    on: bool,
    back: bool,
    busy: bool,
}

thread_local! {
    static FOLLOWS: RefCell<HashMap<i64, Follow>> = RefCell::default();
}

fn follow_of(t: &Thing) -> Follow {
    if let Some(f) = FOLLOWS.with(|f| f.borrow().get(&t.id).copied()) {
        return f;
    }
    FOLLOWS.with(|f| f.borrow_mut().insert(t.id, Follow::default()));
    let (id, name) = (t.id, t.name.clone());
    pool::bg(
        move || api().get(&format!("/anime/people{}", query(&[("kind", "users"), ("q", &name)]))),
        move |r| {
            let Ok(v) = r else { return };
            if let Some(u) = v.list("items").iter().find(|u| u.i("id") == Some(id)) {
                set_follow(id, Follow { known: true, on: u.b("is_following"), back: u.b("is_follower"), busy: false });
            }
        },
    );
    Follow::default()
}

fn set_follow(id: i64, f: Follow) {
    FOLLOWS.with(|all| all.borrow_mut().insert(id, f));
    post::changed();
}

/// AniList only knows "the other way round", so it's asked only when it's known that
/// you don't follow them.
fn follow(t: &Thing) {
    let f = follow_of(t);
    if !f.known || f.on || f.busy {
        return;
    }
    set_follow(t.id, Follow { busy: true, ..f });
    let (id, name) = (t.id, t.name.clone());
    pool::bg(
        move || api().post("/anime/follow", &json!({ "user_id": id })),
        move |r| match r {
            Ok(v) => {
                set_follow(id, Follow { on: v.b("is_following"), busy: false, ..f });
                toast::say(&format!("You follow {name} on AniList now"));
            }
            Err(e) => {
                set_follow(id, f);
                toast::bad(&e);
            }
        },
    );
}

fn press(key: &str, label: &str, main: bool) -> Press {
    Press { key: key.into(), label: label.into(), main }
}

fn came(l: &Letter, t: &Thing) -> Card {
    let mut c = t.card();
    c.note = l.body.s("note").trim().chars().take(4000).collect();
    c.buttons.push(press("open", "Open", false));
    match t.kind.as_str() {
        "title" if super::connected() => match super::entry(t.id) {
            Some(e) => c.state = format!("On your list: {}", super::profile::status_word(e.s("status"))),
            None if !l.mine => c.buttons.push(press("plan", "Plan to watch", false)),
            None => {}
        },
        "user" if super::connected() && !l.mine => {
            let me = Thing::me();
            if me.as_ref().is_some_and(|m| m.id == t.id) {
                return c;
            }
            let f = follow_of(t);
            c.state = match (f.known, f.on, f.back) {
                (true, true, true) => "You follow each other",
                (true, true, false) => "You follow them",
                (true, false, true) => "Follows you",
                _ => "",
            }
            .into();
            if f.known && !f.on {
                c.buttons.insert(0, press("follow", if f.busy { "…" } else { "Follow" }, true));
            }
            if me.is_some() {
                c.buttons.push(press("mine", "Send yours", false));
            }
        }
        _ => {}
    }
    c
}

impl post::Reader for Us {
    fn mine(&self, body: &Value) -> bool {
        body[MARK].is_i64()
    }
    fn letter(&self, letter: Letter) {
        party::letter(&letter);
    }
    fn unsent(&self, _talk: &str, _why: &str) {}
    fn label(&self) -> &'static str {
        "Open"
    }
    fn open(&self, letter: Letter) {
        self.press(letter, "");
    }
    fn anywhere(&self) -> bool {
        true
    }
    fn card(&self, letter: &Letter) -> Option<Card> {
        match Thing::read(&letter.body) {
            Some(t) => Some(came(letter, &t)),
            None => party::card(letter),
        }
    }
    fn press(&self, letter: Letter, key: &str) {
        let Some(t) = Thing::read(&letter.body) else { return party::press(&letter, key) };
        match key {
            "" | "open" => nav::go(&t.route()),
            "plan" => {
                super::remember_known(&json!({ "id": t.id, "title": t.name, "cover": t.image }));
                super::set_status(t.id, "PLANNING");
                post::changed();
            }
            "follow" => follow(&t),
            "mine" => {
                if let (Some(me), Some(to)) = (Thing::me(), to(&letter.talk)) {
                    send(&to, &me, "", false);
                }
            }
            _ => {}
        }
    }
    fn whisper(&self, whisper: post::Whisper) {
        party::whispered(whisper);
    }
}

pub fn to(talk: &str) -> Option<Talk> {
    post::carrier()?.talks().into_iter().find(|t| t.talk == talk)
}

/// "Anna", "Anna and Ben", "Anna, Ben and 2 others".
pub fn names(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {}", fmt::plural_of(rest.len(), "other", "others")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_out_comes_in_the_same() {
        let t = Thing { kind: "title".into(), id: 154587, name: "Frieren: Beyond Journey’s End".into(), image: "https://s4.anilist.co/file/a.jpg".into(), line: "TV · 2023 · 28 episodes".into() };
        assert_eq!(Thing::read(&t.body("Look!")), Some(t.clone()));
        assert_eq!(t.words("Look!"), "Look!\n\nFrieren: Beyond Journey’s End\nhttps://anilist.co/anime/154587");
        assert_eq!(t.route(), "title:154587");
        let who = Thing { kind: "staff".into(), id: 95, name: "Atsumi Tanezaki".into(), line: "Voice Actor".into(), ..Default::default() };
        assert_eq!((who.card().kind.as_str(), who.card().line.as_str()), ("Voice Actor", ""));
        assert_eq!(who.web(), "https://anilist.co/staff/95");
        assert_eq!(Thing::of("staff", &json!({ "id": 95, "name": "Atsumi Tanezaki", "occupations": ["Voice Actor"] })).unwrap().line, "Voice actor");
    }

    #[test]
    fn a_strangers_card_cant_ask_for_anything_but_anilist() {
        for bad in ["http://s4.anilist.co/a.jpg", "https://s4.anilist.co.evil.example/a.jpg", "https://evil.example/s4.anilist.co/", "file:///etc/passwd", "https://s4.anilist.co@evil.example/a"] {
            assert_eq!(picture(bad), "", "{bad}");
        }
        let user = |name: &str| Thing::read(&json!({ "kind": "user", "id": 5, "title": name }));
        assert!(user("Anna5").is_some());
        assert!(user("../settings").is_none());
        assert!(user("anna:5").is_none());
        assert!(Thing::read(&json!({ "kind": "title", "id": -5, "title": "x" })).is_none());
        assert!(Thing::read(&json!({ "kind": "title", "id": 5, "title": " \u{7} " })).is_none());
        assert!(Thing::read(&json!({ "kind": "shell", "id": 5, "title": "x" })).is_none());
    }

    #[test]
    fn a_title_says_what_it_is() {
        let m = json!({ "id": 1, "title": "Cowboy Bebop", "format": "TV", "year": 1998, "episodes": 26, "cover": "c" });
        assert_eq!(Thing::title(&m).unwrap().line, "TV · 1998 · 26 episodes");
        let film = json!({ "id": 2, "title": "Akira", "format": "MOVIE", "start_year": 1988, "episodes": 1 });
        assert!(!Thing::title(&film).unwrap().line.contains("episode"));
    }

    #[test]
    fn names_in_a_line() {
        let n = |k: usize| names(&["Anna", "Ben", "Cleo", "Dai", "Eri"][..k].iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!((n(1), n(2), n(3)), ("Anna".into(), "Anna and Ben".into(), "Anna, Ben and Cleo".into()));
        assert_eq!((n(4), n(5)), ("Anna, Ben and 2 others".into(), "Anna, Ben and 3 others".into()));
    }
}

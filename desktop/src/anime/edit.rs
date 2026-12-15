//! Changing your own AniList profile from its page. The bio is written at a
//! desk: the markup on the left, beside it a preview drawn the way anilist.co
//! draws it (in AniList's colours, light or dark), buttons that write the
//! markup for you, and checks for what won't show as meant. It waits for Save,
//! and the draft is kept on this computer until then, with the versions you
//! replaced. Everything else AniList lets an app change is sent the moment it
//! changes: your colour and badge, how titles and names are written, adult
//! content, your timezone, the list's score format, order, parts, custom lists
//! and score categories, which notices you get, what your list posts to your
//! feed, who can message you, and the order of your favourites. Your picture,
//! banner and name can only be changed on anilist.co.

use super::bio;
use super::html;
use super::profile::{self, CardIs};
use super::{Ctx, show_of};
use crate::api::{Get, api, seg};
use crate::{BioCheck, Choice, Fav, ProfileEdit, ProfileView, Show, Toggle, fmt, local, nav, pool, toast, ui};
use crate::images::{self, Size};
use serde_json::{Value, json};
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

// ── the bio's text, as the buttons change it ────────────────────────────────

/// A text and its selection: `anchor` where it began, `cursor` where it ends
/// (bytes, as the editor counts them).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sel {
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
}

fn sel(text: String, anchor: usize, cursor: usize) -> Sel {
    Sel { text, anchor, cursor }
}

/// An offset made safe: inside the text, on a character's edge.
fn edge(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn span(text: &str, anchor: usize, cursor: usize) -> (usize, usize) {
    let (a, c) = (edge(text, anchor), edge(text, cursor));
    (a.min(c), a.max(c))
}

/// `body` in place of `s..e`, with `pick` (inside body) selected.
fn replace(text: &str, s: usize, e: usize, body: &str, pick: (usize, usize)) -> Sel {
    sel(format!("{}{body}{}", &text[..s], &text[e..]), s + pick.0, s + pick.1)
}

/// Marks around the selection, or taken off when it already wears them. With
/// nothing selected, `hint` goes between them, selected, to be typed over.
fn wrap(text: &str, anchor: usize, cursor: usize, open: &str, close: &str, hint: &str) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let inner = &text[s..e];
    // marks just outside it, and only those (`_` isn't half of a `__`)
    let first = open.chars().next().unwrap_or(' ');
    let last = close.chars().next_back().unwrap_or(' ');
    let before = text[..s].strip_suffix(open).filter(|r| !r.ends_with(first));
    let after = text[e..].strip_prefix(close).filter(|r| !r.starts_with(last));
    if before.is_some() && after.is_some() {
        let out = format!("{}{inner}{}", &text[..s - open.len()], &text[e + close.len()..]);
        return sel(out, s - open.len(), e - open.len());
    }
    if inner.len() >= open.len() + close.len() && inner.starts_with(open) && inner.ends_with(close) {
        let body = &inner[open.len()..inner.len() - close.len()];
        return replace(text, s, e, body, (0, body.len()));
    }
    let body = if inner.trim().is_empty() { hint } else { inner };
    // spaces selected at either end stay outside the marks
    let lead = if inner.trim().is_empty() { 0 } else { body.len() - body.trim_start().len() };
    let trail = if inner.trim().is_empty() { 0 } else { body.len() - body.trim_end().len() };
    let core = &body[lead..body.len() - trail];
    let out = format!("{}{open}{core}{close}{}", &body[..lead], &body[body.len() - trail..]);
    let at = lead + open.len();
    replace(text, s, e, &out, (at, at + core.len()))
}

/// The whole lines the selection touches.
fn lines(text: &str, s: usize, e: usize) -> (usize, usize) {
    let ls = text[..s].rfind('\n').map_or(0, |i| i + 1);
    // a selection that ends where a line starts doesn't take that line
    let e = if e > s && text[..e].ends_with('\n') { e - 1 } else { e };
    let le = text[e..].find('\n').map_or(text.len(), |i| e + i);
    (ls, le.max(ls))
}

/// Each line of the selection changed by `f`; the cursor stays on its words
/// when nothing was selected, else the lines are selected.
fn each_line(text: &str, anchor: usize, cursor: usize, f: impl Fn(&str) -> String) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let (ls, le) = lines(text, s, e);
    let block = &text[ls..le];
    let body = block.split('\n').map(&f).collect::<Vec<_>>().join("\n");
    if s == e && !block.contains('\n') {
        let at = (s as isize + body.len() as isize - block.len() as isize).max(ls as isize) as usize;
        let out = format!("{}{body}{}", &text[..ls], &text[le..]);
        let at = edge(&out, at.min(ls + body.len()));
        return sel(out, at, at);
    }
    replace(text, ls, le, &body, (0, body.len()))
}

/// A mark at the start of each line (`> `, `- `), or taken off when every line
/// with words on it has it.
fn prefix(text: &str, anchor: usize, cursor: usize, mark: &str) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let (ls, le) = lines(text, s, e);
    let block = &text[ls..le];
    let many = block.contains('\n');
    let filled: Vec<&str> = block.split('\n').filter(|l| !l.trim().is_empty()).collect();
    let all = !filled.is_empty() && filled.iter().all(|l| l.starts_with(mark));
    each_line(text, anchor, cursor, |l| {
        if all {
            l.strip_prefix(mark).unwrap_or(l).to_string()
        } else if l.starts_with(mark) || (many && l.trim().is_empty()) {
            l.to_string()
        } else {
            format!("{mark}{l}")
        }
    })
}

/// How deep a line's `#` heading is (0: not one).
fn head_level(line: &str) -> usize {
    let n = line.chars().take_while(|c| *c == '#').count();
    if n > 0 && n <= 5 && line[n..].starts_with(' ') { n } else { 0 }
}

/// Headings: none, then #, ##, ###, then none again.
fn heading(text: &str, anchor: usize, cursor: usize) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let (ls, _) = lines(text, s, e);
    let first = text[ls..].split('\n').next().unwrap_or("");
    let next = match head_level(first) {
        0 => 1,
        1 => 2,
        2 => 3,
        _ => 0,
    };
    each_line(text, anchor, cursor, |l| {
        let n = head_level(l);
        let words = if n > 0 { &l[n + 1..] } else { l };
        if next == 0 || words.trim().is_empty() && l.trim().is_empty() {
            words.to_string()
        } else {
            format!("{} {words}", "#".repeat(next))
        }
    })
}

/// `body` on lines of its own at `at`; `apart` keeps a blank line either side
/// (a rule right under words would make them a heading). The cursor goes on
/// past it.
fn own_lines(text: &str, at: usize, body: &str, apart: bool) -> Sel {
    let at = edge(text, at);
    // from the end of the line the cursor is on
    let at = if text[at..].starts_with('\n') || at == text.len() { at } else { text[at..].find('\n').map_or(text.len(), |i| at + i) };
    let (before, after) = (&text[..at], &text[at..]);
    let need = |have: usize, want: usize| "\n".repeat(want.saturating_sub(have));
    let lead = if before.is_empty() { String::new() } else { need(before.len() - before.trim_end_matches('\n').len(), if apart { 2 } else { 1 }) };
    let trail = need(after.len() - after.trim_start_matches('\n').len(), if apart && !after.trim().is_empty() { 2 } else { 1 });
    let out = format!("{before}{lead}{body}{trail}{after}");
    let to = before.len() + lead.len() + body.len() + 1;
    sel(out, to, to)
}

/// What a button does to the text.
pub fn act(what: &str, text: &str, anchor: usize, cursor: usize) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let many = text[s..e].contains('\n');
    match what {
        "bold" => wrap(text, anchor, cursor, "**", "**", "bold words"),
        "italic" => wrap(text, anchor, cursor, "_", "_", "slanted words"),
        "strike" => wrap(text, anchor, cursor, "~~", "~~", "struck words"),
        "spoiler" => wrap(text, anchor, cursor, "~!", "!~", "what gives it away"),
        "centre" if many => {
            let (ls, le) = lines(text, s, e);
            let body = format!("~~~\n{}\n~~~", &text[ls..le]);
            replace(text, ls, le, &body, (0, body.len()))
        }
        "centre" => wrap(text, anchor, cursor, "~~~", "~~~", "centred words"),
        "tint" => wrap(text, anchor, cursor, "<a>", "</a>", "words in your colour"),
        "code" if many => {
            let (ls, le) = lines(text, s, e);
            let body = format!("```\n{}\n```", &text[ls..le]);
            replace(text, ls, le, &body, (0, body.len()))
        }
        "code" => wrap(text, anchor, cursor, "`", "`", "code"),
        "heading" => heading(text, anchor, cursor),
        "quote" => prefix(text, anchor, cursor, "> "),
        "list" => prefix(text, anchor, cursor, "- "),
        "rule" => own_lines(text, e, "---", true),
        _ => sel(text.to_string(), anchor, cursor),
    }
}

/// `[words](address)` in place of the selection.
pub fn link(text: &str, anchor: usize, cursor: usize, url: &str, words: &str) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let url = url.trim();
    let words = if words.trim().is_empty() { url } else { words.trim() };
    let body = format!("[{words}]({url})");
    replace(text, s, e, &body, (body.len(), body.len()))
}

/// A picture: `width` "" (its own), "100%", "50%", or pixels; `place`
/// inline (in place of the selection), centre, left or right (floated, its
/// words standing beside it).
pub fn picture(text: &str, anchor: usize, cursor: usize, url: &str, width: &str, place: &str) -> Sel {
    let (s, e) = span(text, anchor, cursor);
    let url = url.trim();
    match place {
        "left" | "right" => {
            let w = if width.is_empty() { String::new() } else { format!(" width=\"{width}\"") };
            own_lines(text, e, &format!("<img align=\"{place}\"{w} src=\"{url}\">"), false)
        }
        "centre" => own_lines(text, e, &format!("~~~img{width}({url})~~~"), false),
        _ => {
            let body = format!("img{width}({url})");
            replace(text, s, e, &body, (body.len(), body.len()))
        }
    }
}

/// A YouTube video, on its own line.
pub fn video(text: &str, anchor: usize, cursor: usize, url: &str, centre: bool) -> Sel {
    let (_, e) = span(text, anchor, cursor);
    let url = match html::youtube_id(url) {
        Some(id) => format!("https://www.youtube.com/watch?v={id}"),
        None => url.trim().to_string(),
    };
    let body = if centre { format!("~~~youtube({url})~~~") } else { format!("youtube({url})") };
    own_lines(text, e, &body, false)
}

/// A title's card: its address on a line of its own.
pub fn card(text: &str, anchor: usize, cursor: usize, id: i64) -> Sel {
    let (_, e) = span(text, anchor, cursor);
    own_lines(text, e, &format!("https://anilist.co/anime/{id}/"), false)
}

/// What came back from typing and the buttons, to step back through.
#[derive(Default)]
struct History {
    snaps: Vec<Sel>,
    at: usize,
    typed: Option<Instant>,
}

impl History {
    fn reset(&mut self, s: Sel) {
        self.snaps = vec![s];
        self.at = 0;
        self.typed = None;
    }
    fn push(&mut self, s: Sel) {
        self.snaps.truncate(self.at + 1);
        self.snaps.push(s);
        self.at = self.snaps.len() - 1;
        if self.snaps.len() > 300 {
            self.snaps.remove(0);
            self.at -= 1;
        }
    }
    /// Typing: a run of it with no pause of a second and a half is one step.
    fn typed(&mut self, s: Sel) {
        let run = self.typed.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        if run && self.at > 0 && self.at + 1 == self.snaps.len() {
            self.snaps[self.at] = s;
        } else {
            self.push(s);
        }
        self.typed = Some(Instant::now());
    }
    /// A button, or a version put back: a step of its own.
    fn step(&mut self, s: Sel) {
        self.push(s);
        self.typed = None;
    }
    fn undo(&mut self) -> Option<Sel> {
        self.typed = None;
        (self.at > 0).then(|| {
            self.at -= 1;
            self.snaps[self.at].clone()
        })
    }
    fn redo(&mut self) -> Option<Sel> {
        self.typed = None;
        (self.at + 1 < self.snaps.len()).then(|| {
            self.at += 1;
            self.snaps[self.at].clone()
        })
    }
}

// ── what AniList lets you choose, in words ──────────────────────────────────

/// AniList's own profile colours, as anilist.co shows them.
fn anilist_colour(name: &str) -> Color {
    let n = match name {
        "blue" => 0x3db4f2,
        "purple" => 0xc063ff,
        "pink" => 0xfc9dd6,
        "orange" => 0xef881a,
        "red" => 0xe13333,
        "green" => 0x4cca51,
        "gray" => 0x677b94,
        h if h.starts_with('#') && h.len() == 7 => u32::from_str_radix(&h[1..], 16).unwrap_or(0x3db4f2),
        _ => 0x3db4f2,
    };
    Color::from_rgb_u8((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}

fn choice(key: &str, label: &str, note: &str) -> Choice {
    Choice { key: key.into(), label: label.into(), note: note.into(), icon: Image::default() }
}

fn choices(list: &[(&str, &str, &str)]) -> ModelRc<Choice> {
    ModelRc::new(VecModel::from(list.iter().map(|(k, l, n)| choice(k, l, n)).collect::<Vec<_>>()))
}

fn words_of(list: &[(&str, &str, &str)], key: &str) -> String {
    list.iter().find(|(k, _, _)| *k == key).map(|(_, l, _)| l.to_string()).unwrap_or_else(|| key.to_string())
}

const TITLE_LANGUAGES: [(&str, &str, &str); 6] = [
    ("ROMAJI", "Romaji", "Shingeki no Kyojin"),
    ("ENGLISH", "English", "Attack on Titan"),
    ("NATIVE", "Native", "進撃の巨人"),
    ("ROMAJI_STYLISED", "Romaji, as styled", ""),
    ("ENGLISH_STYLISED", "English, as styled", ""),
    ("NATIVE_STYLISED", "Native, as styled", ""),
];

const NAME_LANGUAGES: [(&str, &str, &str); 3] = [
    ("ROMAJI_WESTERN", "Romaji, given name first", "Yui Hirasawa"),
    ("ROMAJI", "Romaji, family name first", "Hirasawa Yui"),
    ("NATIVE", "Native", "平沢唯"),
];

const SCORE_FORMATS: [(&str, &str, &str); 5] = [
    ("POINT_100", "100 points", "86"),
    ("POINT_10_DECIMAL", "10 points, with tenths", "8.6"),
    ("POINT_10", "10 points", "8"),
    ("POINT_5", "5 stars", "★★★★"),
    ("POINT_3", "3 faces", "Liked it, so-so, didn't"),
];

const ROW_ORDERS: [(&str, &str, &str); 4] = [
    ("score", "Score", "Highest first"),
    ("title", "Title", "A to Z"),
    ("updatedAt", "Last changed", "Newest change first"),
    ("id", "Last added", "Newest first"),
];

const MERGE_TIMES: [(&str, &str, &str); 13] = [
    ("0", "Never", ""),
    ("30", "30 minutes", ""),
    ("60", "1 hour", ""),
    ("120", "2 hours", ""),
    ("180", "3 hours", ""),
    ("360", "6 hours", ""),
    ("720", "12 hours", ""),
    ("1440", "1 day", ""),
    ("2880", "2 days", ""),
    ("4320", "3 days", ""),
    ("10080", "1 week", ""),
    ("20160", "2 weeks", ""),
    ("29160", "Always", ""),
];

const TIMEZONES: [(&str, &str); 38] = [
    ("-12:00", "Baker Island"),
    ("-11:00", "American Samoa"),
    ("-10:00", "Hawaii"),
    ("-09:30", "Marquesas"),
    ("-09:00", "Alaska"),
    ("-08:00", "Los Angeles, Vancouver"),
    ("-07:00", "Denver, Phoenix"),
    ("-06:00", "Chicago, Mexico City"),
    ("-05:00", "New York, Toronto, Bogotá"),
    ("-04:00", "Halifax, Santiago, Caracas"),
    ("-03:30", "Newfoundland"),
    ("-03:00", "São Paulo, Buenos Aires"),
    ("-02:00", "South Georgia"),
    ("-01:00", "Azores, Cape Verde"),
    ("+00:00", "London, Lisbon, Accra"),
    ("+01:00", "Paris, Berlin, Lagos"),
    ("+02:00", "Athens, Cairo, Johannesburg"),
    ("+03:00", "Moscow, Istanbul, Nairobi"),
    ("+03:30", "Tehran"),
    ("+04:00", "Dubai, Baku"),
    ("+04:30", "Kabul"),
    ("+05:00", "Karachi, Tashkent"),
    ("+05:30", "India, Sri Lanka"),
    ("+05:45", "Nepal"),
    ("+06:00", "Dhaka, Almaty"),
    ("+06:30", "Yangon"),
    ("+07:00", "Bangkok, Jakarta, Hanoi"),
    ("+08:00", "Beijing, Singapore, Perth"),
    ("+08:45", "Eucla"),
    ("+09:00", "Tokyo, Seoul"),
    ("+09:30", "Adelaide, Darwin"),
    ("+10:00", "Sydney, Brisbane, Guam"),
    ("+10:30", "Lord Howe Island"),
    ("+11:00", "Solomon Islands, Nouméa"),
    ("+12:00", "Auckland, Fiji"),
    ("+12:45", "Chatham Islands"),
    ("+13:00", "Samoa, Tonga"),
    ("+14:00", "Kiribati"),
];

/// Your notices, by what they're about: AniList's name for each, in words.
const NOTICES: [(&str, &str, &str); 16] = [
    ("ACTIVITY_MESSAGE", "Someone sends you a message", "Your posts"),
    ("ACTIVITY_REPLY", "A reply to one of your posts", "Your posts"),
    ("ACTIVITY_MENTION", "You're mentioned in a post", "Your posts"),
    ("ACTIVITY_LIKE", "A like on one of your posts", "Your posts"),
    ("ACTIVITY_REPLY_LIKE", "A like on one of your replies", "Your posts"),
    ("ACTIVITY_REPLY_SUBSCRIBED", "A reply under a post you're following", "Your posts"),
    ("THREAD_COMMENT_REPLY", "A reply to your comment", "The forum"),
    ("THREAD_COMMENT_MENTION", "You're mentioned in a comment", "The forum"),
    ("THREAD_SUBSCRIBED", "A comment in a thread you're following", "The forum"),
    ("THREAD_LIKE", "A like on your thread", "The forum"),
    ("THREAD_COMMENT_LIKE", "A like on your comment", "The forum"),
    ("FOLLOWING", "Someone follows you", "People"),
    ("RELATED_MEDIA_ADDITION", "A title related to one on your list is added", "Titles"),
    ("MEDIA_DATA_CHANGE", "A title on your list changes", "Titles"),
    ("MEDIA_MERGE", "Titles on your list are merged into one", "Titles"),
    ("MEDIA_DELETION", "A title on your list is removed from AniList", "Titles"),
];

/// What your list posts to your feed, by shelf.
const LIST_ACTIVITY: [(&str, &str); 6] = [
    ("CURRENT", "You start watching something"),
    ("REPEATING", "You watch something again"),
    ("COMPLETED", "You finish something"),
    ("PAUSED", "You pause something"),
    ("DROPPED", "You drop something"),
    ("PLANNING", "You plan to watch something"),
];

const FAV_KINDS: [(&str, &str, &str); 4] = [
    ("anime", "Anime", "favourites"),
    ("character", "Characters", "favourite_characters"),
    ("staff", "People", "favourite_staff"),
    ("studio", "Studios", "favourite_studios"),
];

/// This computer's offset from UTC, as AniList writes it: "+09:00".
fn here() -> String {
    let secs = chrono::Local::now().offset().local_minus_utc();
    let sign = if secs < 0 { '-' } else { '+' };
    let m = secs.abs() / 60;
    format!("{sign}{:02}:{:02}", m / 60, m % 60)
}

// ── the state ───────────────────────────────────────────────────────────────

#[derive(Default)]
struct Ed {
    /// whose profile this is for (a new account starts over)
    user: i64,
    settings: Value,
    loaded: bool,
    loading: bool,
    // the bio
    on_anilist: String,
    now: Sel,
    history: History,
    tray: (usize, usize),
    secrets: bio::Shown,
    cards: HashMap<i64, Value>,
    cards_gone: HashSet<i64>,
    cards_asked: HashSet<i64>,
    saving: bool,
    saved_note: bool,
    // favourites
    favs: Vec<Value>,
    fav_sure: Option<i64>,
    sure_list: String,
    sure_category: String,
    sections_were: Option<Value>,
}

thread_local! {
    static S: RefCell<Ed> = RefCell::new(Ed::default());
    static PREVIEW: Timer = Timer::default();
    static DRAFT: Timer = Timer::default();
    static ORDER: Timer = Timer::default();
    static SECTIONS: Timer = Timer::default();
    static FIND: Timer = Timer::default();
}

fn with<R>(f: impl FnOnce(&mut Ed) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn pe() -> ProfileEdit<'static> {
    ui().global::<ProfileEdit>()
}

fn later(t: &'static std::thread::LocalKey<Timer>, ms: u64, f: impl FnMut() + 'static) {
    t.with(|t| t.start(TimerMode::SingleShot, Duration::from_millis(ms), f));
}

pub fn init() {
    let p = pe();
    p.on_set(|k, v| set(&k, &v));
    p.on_reload(|| load(true));
    p.on_move_section(|i, by| move_section(i as usize, by));
    p.on_add_custom_list(|name| add_custom_list(name.trim()));
    p.on_remove_custom_list(|name| remove_custom_list(&name));
    p.on_add_category(|name| add_category(name.trim()));
    p.on_remove_category(|name| remove_category(&name));
    p.on_toggle_notice(|k, on| toggle_notice(&k, on));
    p.on_toggle_list_activity(|k, on| toggle_list_activity(&k, on));
    p.on_set_fav_kind(|k| {
        pe().set_fav_kind(k);
        with(|s| s.fav_sure = None);
        fill_favs();
    });
    p.on_move_fav(|i, by| move_fav(i as usize, by));
    p.on_remove_fav(|i| remove_fav(i as usize));
    p.on_open_fav(|id| {
        let route = match pe().get_fav_kind().as_str() {
            "anime" => format!("title:{id}"),
            "character" => format!("character:{id}"),
            "staff" => format!("person:{id}"),
            _ => format!("studio:{id}"),
        };
        nav::go(&route);
    });
    // the bio
    p.on_bio_edited(|text, a, c| {
        let now = sel(text.to_string(), a.max(0) as usize, c.max(0) as usize);
        with(|s| {
            s.history.typed(now.clone());
            s.now = now;
            s.saved_note = false;
        });
        changed(false);
    });
    p.on_bio_act(|what, a, c| {
        let text = pe().get_bio_text().to_string();
        put(act(&what, &text, a.max(0) as usize, c.max(0) as usize));
    });
    p.on_bio_open_tray(|what, a, c| {
        let text = pe().get_bio_text().to_string();
        let (s, e) = span(&text, a.max(0) as usize, c.max(0) as usize);
        with(|st| st.tray = (s, e));
        pe().set_bio_picked(text[s..e].into());
        pe().set_bio_tray(what);
    });
    p.on_bio_insert(|what, x, y, z| {
        let text = pe().get_bio_text().to_string();
        let (s, e) = with(|st| st.tray);
        let out = match what.as_str() {
            "link" => link(&text, s, e, &x, &y),
            "picture" => picture(&text, s, e, &x, &y, &z),
            "video" => video(&text, s, e, &x, y == "centre"),
            "card" => card(&text, s, e, x.parse().unwrap_or(0)),
            _ => return,
        };
        pe().set_bio_tray("".into());
        put(out);
    });
    p.on_bio_find(|q| {
        let q = q.trim().to_string();
        later(&FIND, 450, move || find(&q));
    });
    p.on_bio_undo(|| {
        if let Some(s) = with(|st| st.history.undo()) {
            show_sel(s);
        }
    });
    p.on_bio_redo(|| {
        if let Some(s) = with(|st| st.history.redo()) {
            show_sel(s);
        }
    });
    p.on_bio_save(save_bio);
    p.on_bio_revert(|| {
        let text = with(|s| s.on_anilist.clone());
        let at = text.len();
        put(sel(text, at, at));
    });
    p.on_bio_restore(|i| {
        let text = versions().get(i as usize).map(|v| v.s("text").to_string());
        if let Some(text) = text {
            let at = text.len();
            pe().set_bio_tray("".into());
            put(sel(text, at, at));
            toast::say("That version is in the editor. Save to put it on AniList.");
        }
    });
    p.on_bio_check(|i| {
        let checks = pe().get_bio_checks();
        if let Some(c) = slint::Model::row_data(&checks, i as usize) {
            select(c.start as usize, c.end as usize);
        }
    });
    p.on_bio_link(|l| {
        if let Some(n) = l.strip_prefix("spoilers:") {
            with(|s| match n.parse::<usize>() {
                Ok(n) => {
                    s.secrets.some.insert(n);
                }
                Err(_) => s.secrets.all = true,
            });
            preview();
        } else {
            super::social::link(&l);
        }
    });
    let p = pe();
    p.set_title_languages(choices(&TITLE_LANGUAGES));
    p.set_name_languages(choices(&NAME_LANGUAGES));
    p.set_score_formats(choices(&SCORE_FORMATS));
    p.set_row_orders(choices(&ROW_ORDERS));
    p.set_merge_times(choices(&MERGE_TIMES));
    let zones: Vec<Choice> = TIMEZONES.iter().map(|(k, n)| choice(k, &format!("UTC{k}"), n)).collect();
    p.set_timezones(ModelRc::new(VecModel::from(zones)));
}

/// A part of the edit opened on your profile page.
pub fn open(part: &str) {
    let me = ui().global::<ProfileView>().get_user_id() as i64;
    if with(|s| s.user != me) {
        with(|s| {
            *s = Ed { user: me, ..Default::default() };
        });
    }
    if !with(|s| s.loaded || s.loading) {
        load(false);
    }
    if part == "edit-favourites" {
        favs_from_profile();
    }
}

fn load(again: bool) {
    with(|s| s.loading = true);
    let p = pe();
    p.set_loading(true);
    p.set_error("".into());
    let _ = again;
    pool::bg(
        || api().get_slow("/anime/settings", 30),
        |res| {
            with(|s| s.loading = false);
            pe().set_loading(false);
            match res {
                Ok(v) => {
                    let first = !with(|s| s.loaded);
                    with(|s| {
                        s.settings = v;
                        s.loaded = true;
                    });
                    fill();
                    if first {
                        start_bio();
                    }
                }
                Err(e) => pe().set_error(super::social::error_words(&e).into()),
            }
        },
    );
}

// ── the settings ────────────────────────────────────────────────────────────

fn fill() {
    let v = with(|s| s.settings.clone());
    let p = pe();
    let color = v.s("profile_color").to_string();
    p.set_color(if color.is_empty() { "blue".into() } else { color.as_str().into() });
    p.set_bio_tint(anilist_colour(&color));
    p.set_supporter(v.i("donator_tier").unwrap_or(0) > 0);
    p.set_badge(v.s("donator_badge").into());
    p.set_title_language(v.s("title_language").into());
    p.set_title_language_words(words_of(&TITLE_LANGUAGES, v.s("title_language")).into());
    p.set_name_language(v.s("staff_name_language").into());
    p.set_name_language_words(words_of(&NAME_LANGUAGES, v.s("staff_name_language")).into());
    let zone = v.s("timezone").to_string();
    p.set_timezone(zone.as_str().into());
    p.set_timezone_words(match TIMEZONES.iter().find(|(k, _)| *k == zone) {
        Some((k, n)) => format!("UTC{k} · {n}"),
        None if zone.is_empty() => "Not set".into(),
        None => zone.clone(),
    }.into());
    p.set_adult(v.b("adult_content"));
    p.set_adult_search(v.b("adult_search"));
    p.set_adult_quick(v.b("adult_quick_search"));
    p.set_adult_activity(v.b("adult_activities"));
    let fmt_ = v.s("score_format").to_string();
    p.set_score_format(fmt_.as_str().into());
    p.set_score_format_words(words_of(&SCORE_FORMATS, &fmt_).into());
    let order = v.s("row_order").to_string();
    p.set_row_order(order.as_str().into());
    p.set_row_order_words(words_of(&ROW_ORDERS, &order).into());
    p.set_split_completed(v.b("split_completed"));
    let sections: Vec<Choice> = v.list("section_order").iter().filter_map(|x| x.as_str()).map(|n| choice(n, n, "")).collect();
    p.set_sections(ModelRc::new(VecModel::from(sections)));
    let sure = with(|s| (s.sure_list.clone(), s.sure_category.clone()));
    let lists: Vec<Choice> = v.list("custom_lists").iter().filter_map(|x| x.as_str()).map(|n| choice(n, n, if n == sure.0 { "sure" } else { "" })).collect();
    p.set_custom_lists(ModelRc::new(VecModel::from(lists)));
    p.set_advanced(v.b("advanced_scoring_enabled"));
    let cats: Vec<Choice> = v.list("advanced_scoring").iter().filter_map(|x| x.as_str()).map(|n| choice(n, n, if n == sure.1 { "sure" } else { "" })).collect();
    p.set_categories(ModelRc::new(VecModel::from(cats)));
    p.set_airing(v.b("airing_notifications"));
    let on: HashMap<String, bool> = v.list("notification_options").iter().map(|n| (n.s("type").to_string(), n.b("enabled"))).collect();
    let notices: Vec<Toggle> = NOTICES
        .iter()
        .map(|(k, l, g)| Toggle { key: (*k).into(), label: (*l).into(), group: (*g).into(), on: on.get(*k).copied().unwrap_or(true) })
        .collect();
    p.set_notices(ModelRc::new(VecModel::from(notices)));
    let merge = v.i("activity_merge_time").unwrap_or(0);
    // AniList keeps any number of minutes: the nearest choice stands for it
    let near = MERGE_TIMES.iter().min_by_key(|(k, _, _)| (k.parse::<i64>().unwrap_or(0) - merge.min(29160)).abs()).map(|m| m.0).unwrap_or("0");
    p.set_merge_time(near.into());
    p.set_merge_time_words(words_of(&MERGE_TIMES, near).into());
    let off: HashMap<String, bool> = v.list("disabled_list_activity").iter().map(|n| (n.s("type").to_string(), n.b("disabled"))).collect();
    let acts: Vec<Toggle> = LIST_ACTIVITY
        .iter()
        .map(|(k, l)| Toggle { key: (*k).into(), label: (*l).into(), group: SharedString::new(), on: !off.get(*k).copied().unwrap_or(false) })
        .collect();
    p.set_list_activity(ModelRc::new(VecModel::from(acts)));
    p.set_restrict_messages(v.b("restrict_messages"));
}

/// One setting changed on the page: shown at once, sent, and put back if
/// AniList says no.
fn set(key: &str, value: &str) {
    let flag = value == "true";
    if key == "timezone-step" || key == "timezone-here" {
        let zone = match key {
            "timezone-here" => here(),
            _ => {
                let now = with(|s| s.settings.s("timezone").to_string());
                let at = TIMEZONES.iter().position(|z| z.0 == now);
                let by = value.parse::<i32>().unwrap_or(0);
                let i = match at {
                    Some(i) => (i as i32 + by).clamp(0, TIMEZONES.len() as i32 - 1) as usize,
                    None => TIMEZONES.iter().position(|z| z.0 == here()).unwrap_or(14),
                };
                TIMEZONES[i].0.to_string()
            }
        };
        send("timezone", json!(zone));
        return;
    }
    let (field, val) = match key {
        "color" => ("profile_color", json!(value)),
        "badge" => ("donator_badge", json!(value.trim())),
        "title-language" => ("title_language", json!(value)),
        "name-language" => ("staff_name_language", json!(value)),
        "timezone" => ("timezone", json!(value)),
        "adult" => ("adult_content", json!(flag)),
        "adult-search" => ("adult_search", json!(flag)),
        "adult-quick" => ("adult_quick_search", json!(flag)),
        "adult-activity" => ("adult_activities", json!(flag)),
        "score-format" => ("score_format", json!(value)),
        "row-order" => ("row_order", json!(value)),
        "split-completed" => ("split_completed", json!(flag)),
        "advanced" => ("advanced_scoring_enabled", json!(flag)),
        "airing" => ("airing_notifications", json!(flag)),
        "merge-time" => ("activity_merge_time", json!(value.parse::<i64>().unwrap_or(0))),
        "restrict-messages" => ("restrict_messages", json!(flag)),
        _ => return,
    };
    send(field, val);
}

fn send(field: &'static str, val: Value) {
    let before = with(|s| s.settings.clone());
    if before.at(field) == &val {
        return;
    }
    send_from(field, val, before);
}

/// Send a change already shown; `before` is put back if AniList says no.
fn send_from(field: &'static str, val: Value, before: Value) {
    with(|s| s.settings[field] = val.clone());
    fill();
    pe().set_busy(field.into());
    let body = json!({ field: val });
    pool::bg(
        move || api().post("/anime/settings", &body),
        move |res| {
            if pe().get_busy() == field {
                pe().set_busy("".into());
            }
            match res {
                Ok(v) if v.is_object() => {
                    with(|s| {
                        // the bio's own field stays as the desk has it
                        s.settings = v;
                    });
                    fill();
                    after_change(field);
                }
                Ok(_) => {}
                Err(e) => {
                    with(|s| s.settings = before);
                    fill();
                    toast::bad(&format!("AniList kept it as it was: {}", super::social::error_words(&e)));
                }
            }
        },
    );
}

/// What else on screen follows a change.
fn after_change(field: &str) {
    let v = with(|s| s.settings.clone());
    match field {
        "profile_color" => {
            let c = v.s("profile_color").to_string();
            pe().set_bio_tint(anilist_colour(&c));
            profile::colour_saved(&c);
            preview();
        }
        "score_format" | "title_language" | "staff_name_language" => super::settings_changed(field, v.at(field).clone()),
        _ => {}
    }
}

fn move_section(i: usize, by: i32) {
    let mut order: Vec<Value> = with(|s| s.settings.list("section_order").to_vec());
    let j = i as i32 + by;
    if i >= order.len() || j < 0 || j as usize >= order.len() {
        return;
    }
    order.swap(i, j as usize);
    with(|s| {
        if s.sections_were.is_none() {
            s.sections_were = Some(s.settings.clone());
        }
        s.settings["section_order"] = json!(order);
    });
    fill();
    // several moves in a row go as one
    later(&SECTIONS, 1200, move || {
        let (order, before) = with(|s| (s.settings.at("section_order").clone(), s.sections_were.take()));
        if let Some(before) = before {
            send_from("section_order", order, before);
        }
    });
}

fn add_custom_list(name: &str) {
    if name.is_empty() {
        return;
    }
    if with(|s| s.settings.list("custom_lists").iter().any(|n| n.as_str() == Some(name))) {
        toast::say(&format!("You have a list called “{name}” already."));
        return;
    }
    let body = json!({ "name": name });
    pe().set_busy("custom_lists".into());
    pool::bg(move || api().post("/anime/customlists", &body), settings_back);
}

fn remove_custom_list(name: &str) {
    if with(|s| s.sure_list != name) {
        with(|s| s.sure_list = name.to_string());
        fill();
        return;
    }
    with(|s| s.sure_list.clear());
    pe().set_busy("custom_lists".into());
    let path = format!("/anime/customlists/{}", seg(name));
    pool::bg(move || api().delete(&path), settings_back);
}

fn settings_back(res: Result<Value, String>) {
    pe().set_busy("".into());
    match res {
        Ok(v) if v.is_object() => {
            with(|s| s.settings = v);
            fill();
        }
        Ok(_) => {}
        Err(e) => toast::bad(&super::social::error_words(&e)),
    }
}

fn add_category(name: &str) {
    if name.is_empty() {
        return;
    }
    let mut cats: Vec<Value> = with(|s| s.settings.list("advanced_scoring").to_vec());
    if cats.iter().any(|c| c.as_str().is_some_and(|c| c.eq_ignore_ascii_case(name))) {
        return;
    }
    cats.push(json!(name));
    send("advanced_scoring", json!(cats));
}

fn remove_category(name: &str) {
    if with(|s| s.sure_category != name) {
        with(|s| s.sure_category = name.to_string());
        fill();
        return;
    }
    with(|s| s.sure_category.clear());
    let cats: Vec<Value> = with(|s| s.settings.list("advanced_scoring").iter().filter(|c| c.as_str() != Some(name)).cloned().collect());
    send("advanced_scoring", json!(cats));
}

fn toggle_notice(key: &str, on: bool) {
    let mut all: Vec<Value> = with(|s| s.settings.list("notification_options").to_vec());
    match all.iter_mut().find(|n| n.s("type") == key) {
        Some(n) => n["enabled"] = json!(on),
        None => all.push(json!({ "type": key, "enabled": on })),
    }
    let all: Vec<Value> = all.into_iter().map(|n| json!({ "type": n.s("type"), "enabled": n.b("enabled") })).collect();
    send("notification_options", json!(all));
}

fn toggle_list_activity(key: &str, on: bool) {
    let off: HashMap<String, bool> = with(|s| s.settings.list("disabled_list_activity").iter().map(|n| (n.s("type").to_string(), n.b("disabled"))).collect());
    let all: Vec<Value> = LIST_ACTIVITY
        .iter()
        .map(|(k, _)| json!({ "type": k, "disabled": if *k == key { !on } else { off.get(*k).copied().unwrap_or(false) } }))
        .collect();
    send("disabled_list_activity", json!(all));
}

// ── favourites ──────────────────────────────────────────────────────────────

fn fav_key(kind: &str) -> &'static str {
    FAV_KINDS.iter().find(|k| k.0 == kind).map(|k| k.2).unwrap_or("favourites")
}

fn favs_from_profile() {
    let kind = pe().get_fav_kind().to_string();
    let data = profile::data();
    with(|s| {
        s.favs = data.list(fav_key(&kind)).to_vec();
        s.fav_sure = None;
    });
    let kinds: Vec<Choice> = FAV_KINDS
        .iter()
        .map(|(k, l, key)| {
            let n = data.list(key).len();
            choice(k, l, &if n > 0 { n.to_string() } else { String::new() })
        })
        .collect();
    pe().set_fav_kinds(ModelRc::new(VecModel::from(kinds)));
    fill_favs_only();
}

fn fill_favs() {
    favs_from_profile();
}

fn fill_favs_only() {
    let (favs, sure) = with(|s| (s.favs.clone(), s.fav_sure));
    let kind = pe().get_fav_kind().to_string();
    let rows: Vec<Fav> = favs
        .iter()
        .map(|f| {
            let id = f.i("id").unwrap_or(0);
            let name = if kind == "anime" { f.s("title") } else { f.s("name") };
            let url = if kind == "anime" { f.s("cover") } else { f.s("image") }.to_string();
            Fav {
                id: id as i32,
                name: name.into(),
                line: SharedString::new(),
                picture: if url.is_empty() { Image::default() } else { images::get(&url, Size::Thumb) },
                picture_url: url.into(),
                sure: sure == Some(id),
            }
        })
        .collect();
    let n = rows.len();
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |f: &mut Fav, url, img| {
        if f.picture_url == url {
            f.picture = img.clone();
            true
        } else {
            false
        }
    });
    pe().set_favs(ModelRc::from(m));
    pe().set_favs_note(match n {
        0 => String::new(),
        25 => "The first 25. Those after them keep their places.".into(),
        _ => String::new(),
    }.into());
}

fn move_fav(i: usize, by: i32) {
    let j = i as i32 + by;
    let ok = with(|s| {
        if i >= s.favs.len() || j < 0 || j as usize >= s.favs.len() {
            return false;
        }
        s.favs.swap(i, j as usize);
        s.fav_sure = None;
        true
    });
    if !ok {
        return;
    }
    fill_favs_only();
    let kind = pe().get_fav_kind().to_string();
    later(&ORDER, 1200, move || save_order(&kind));
}

fn save_order(kind: &str) {
    let favs = with(|s| s.favs.clone());
    let ids: Vec<i64> = favs.iter().filter_map(|f| f.i("id")).collect();
    if ids.is_empty() {
        return;
    }
    pe().set_favs_saving(true);
    let body = json!({ "kind": kind, "ids": ids });
    let kind = kind.to_string();
    pool::bg(
        move || api().post("/anime/favourites/order", &body),
        move |res| {
            pe().set_favs_saving(false);
            match res {
                Ok(_) => profile::favourites_saved(fav_key(&kind), favs),
                Err(e) => {
                    toast::bad(&format!("AniList kept the old order: {}", super::social::error_words(&e)));
                    fill_favs();
                }
            }
        },
    );
}

fn remove_fav(i: usize) {
    let Some(f) = with(|s| s.favs.get(i).cloned()) else { return };
    let id = f.i("id").unwrap_or(0);
    if with(|s| s.fav_sure != Some(id)) {
        with(|s| s.fav_sure = Some(id));
        fill_favs_only();
        return;
    }
    let kind = pe().get_fav_kind().to_string();
    let before = with(|s| s.favs.clone());
    with(|s| {
        s.favs.remove(i);
        s.fav_sure = None;
    });
    fill_favs_only();
    let body = json!({ "kind": kind, "id": id });
    pool::bg(
        move || api().post("/anime/favourite", &body),
        move |res| match res {
            Ok(_) => {
                let now = with(|s| s.favs.clone());
                profile::favourites_saved(fav_key(&kind), now);
                let name = if kind == "anime" { f.s("title") } else { f.s("name") }.to_string();
                let (kind2, before2) = (kind.clone(), before.clone());
                toast::offer(&format!("{name} is off your favourites."), "Put it back", move || put_back_fav(&kind2, id, before2));
            }
            Err(e) => {
                with(|s| s.favs = before);
                fill_favs_only();
                toast::bad(&super::social::error_words(&e));
            }
        },
    );
}

/// Undo a removal: a favourite again, then back in its place.
fn put_back_fav(kind: &str, id: i64, order: Vec<Value>) {
    let body = json!({ "kind": kind, "id": id });
    let ids: Vec<i64> = order.iter().filter_map(|f| f.i("id")).collect();
    let order_body = json!({ "kind": kind, "ids": ids });
    let kind = kind.to_string();
    pool::bg(
        move || api().post("/anime/favourite", &body).and_then(|_| api().post("/anime/favourites/order", &order_body)),
        move |res| match res {
            Ok(_) => {
                profile::favourites_saved(fav_key(&kind), order.clone());
                if pe().get_fav_kind() == kind {
                    with(|s| s.favs = order);
                    fill_favs_only();
                }
            }
            Err(e) => toast::bad(&super::social::error_words(&e)),
        },
    );
}

// ── the bio ─────────────────────────────────────────────────────────────────

/// What this computer keeps for your bio: the draft not yet saved, and the
/// versions saving replaced.
fn kept() -> Value {
    let me = with(|s| s.user).to_string();
    local::get("bio-desk").at(&me).clone()
}

fn keep(f: impl FnOnce(&mut Value)) {
    let me = with(|s| s.user).to_string();
    let mut all = local::get("bio-desk");
    if !all.is_object() {
        all = json!({});
    }
    let mut mine = all.at(&me).clone();
    if !mine.is_object() {
        mine = json!({});
    }
    f(&mut mine);
    all[&me] = mine;
    local::set("bio-desk", all);
}

fn versions() -> Vec<Value> {
    kept().list("versions").to_vec()
}

fn start_bio() {
    let about = with(|s| s.settings.s("about").to_string());
    let draft = kept().s("draft").to_string();
    let text = if !draft.is_empty() && draft != about { draft } else { about.clone() };
    let at = text.len();
    let now = sel(text, at, at);
    with(|s| {
        s.on_anilist = about;
        s.history.reset(now.clone());
        s.now = now.clone();
    });
    pe().set_bio_text(now.text.as_str().into());
    fill_versions();
    changed(true);
}

/// The draft moved: count it, check it, draw it again shortly, keep it.
fn changed(at_once: bool) {
    let (text, on, saving, saved, undo, redo) = with(|s| (s.now.text.clone(), s.on_anilist.clone(), s.saving, s.saved_note, s.history.at > 0, s.history.at + 1 < s.history.snaps.len()));
    let p = pe();
    let differs = text != on;
    p.set_bio_changed(differs);
    p.set_bio_can_undo(undo);
    p.set_bio_can_redo(redo);
    p.set_bio_state(
        if saving {
            "Saving to AniList…"
        } else if saved && !differs {
            "Saved to AniList"
        } else if differs {
            "Changed here, not on AniList yet"
        } else {
            "The same as on AniList"
        }
        .into(),
    );
    let chars = text.chars().count();
    let lines = if text.is_empty() { 0 } else { text.lines().count() };
    p.set_bio_count(format!("{} characters · {} {}", fmt::grouped(chars as i64), lines, if lines == 1 { "line" } else { "lines" }).into());
    if at_once {
        preview();
    } else {
        later(&PREVIEW, 140, preview);
    }
    later(&DRAFT, 800, move || {
        let (text, on) = with(|s| (s.now.text.clone(), s.on_anilist.clone()));
        keep(|m| {
            if text == on {
                m.as_object_mut().map(|o| o.remove("draft"));
            } else {
                m["draft"] = json!(text);
                m["draft_at"] = json!(fmt::now());
            }
        });
    });
}

/// The text and its selection put in the editor: a step back can undo it.
fn put(s: Sel) {
    with(|st| {
        st.history.step(s.clone());
        st.saved_note = false;
    });
    show_sel(s);
}

fn show_sel(s: Sel) {
    with(|st| st.now = s.clone());
    let p = pe();
    p.set_bio_text(s.text.as_str().into());
    p.set_bio_anchor(s.anchor as i32);
    p.set_bio_cursor(s.cursor as i32);
    p.set_bio_tick(p.get_bio_tick() + 1);
    changed(false);
}

fn select(start: usize, end: usize) {
    let p = pe();
    p.set_bio_anchor(start as i32);
    p.set_bio_cursor(end as i32);
    p.set_bio_tick(p.get_bio_tick() + 1);
}

/// The preview, drawn as AniList would, in your colour; the checks with it.
fn preview() {
    let (text, shown) = with(|s| (s.now.text.clone(), s.secrets.clone()));
    let tint = hex(pe().get_bio_tint());
    let parts = bio::parts(&text, &shown, &tint);
    let ids = bio::card_ids(&parts);
    let mut missing = Vec::new();
    for id in &ids {
        if with(|s| s.cards.contains_key(id) || s.cards_gone.contains(id) || s.cards_asked.contains(id)) {
            continue;
        }
        match super::media(*id) {
            Some(m) => with(|s| {
                s.cards.insert(*id, m);
            }),
            None => missing.push(*id),
        }
    }
    let model = with(|s| {
        let look = |id: i64| match s.cards.get(&id) {
            Some(m) => CardIs::Here(m.clone()),
            None if s.cards_gone.contains(&id) => CardIs::Gone,
            None => CardIs::Coming,
        };
        profile::bio_model(&parts, &look)
    });
    pe().set_bio_preview(model);
    // the checks, and the titles AniList has no page for
    let mut found: Vec<BioCheck> = bio::checks(&text)
        .into_iter()
        .map(|c| BioCheck { words: c.words.into(), start: c.start as i32, end: c.end as i32 })
        .collect();
    let gone = with(|s| s.cards_gone.clone());
    for id in ids.iter().filter(|id| gone.contains(id)) {
        let needle = format!("anilist.co/anime/{id}");
        let mut at = 0;
        while let Some(i) = text[at..].find(&needle) {
            let a = at + i;
            let line_end = text[a..].find(['\n', ')', ' ']).map_or(text.len(), |e| a + e);
            found.push(BioCheck { words: "AniList has no title at this address.".into(), start: a as i32, end: line_end as i32 });
            at = a + needle.len();
        }
    }
    found.sort_by_key(|c| c.start);
    pe().set_bio_checks(ModelRc::new(VecModel::from(found)));
    if missing.is_empty() {
        return;
    }
    with(|s| s.cards_asked.extend(missing.iter().copied()));
    let ids = missing.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    pool::bg(
        move || api().get_slow(&format!("/anime/media_cards?ids={ids}"), 30),
        move |res| {
            let rows = match res {
                Ok(v) => v.as_array().cloned().unwrap_or_default(),
                // asked again with the next change
                Err(_) => {
                    with(|s| missing.iter().for_each(|id| {
                        s.cards_asked.remove(id);
                    }));
                    return;
                }
            };
            with(|s| {
                for m in &rows {
                    if let Some(id) = m.i("id") {
                        s.cards.insert(id, m.clone());
                    }
                }
                for id in &missing {
                    if !s.cards.contains_key(id) {
                        s.cards_gone.insert(*id);
                    }
                }
            });
            for m in &rows {
                super::remember_known(m);
            }
            preview();
        },
    );
}

fn fill_versions() {
    let rows: Vec<Choice> = versions()
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let when = chrono::DateTime::from_timestamp(v.i("at").unwrap_or(0), 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%-d %B %Y, %H:%M").to_string())
                .unwrap_or_default();
            let text = v.s("text");
            let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Empty");
            let first: String = first.chars().take(70).collect();
            choice(&i.to_string(), &format!("Replaced on {when}"), &format!("{} characters · {first}", fmt::grouped(text.chars().count() as i64)))
        })
        .collect();
    pe().set_bio_versions(ModelRc::new(VecModel::from(rows)));
}

fn save_bio() {
    let (text, before, saving) = with(|s| (s.now.text.clone(), s.on_anilist.clone(), s.saving));
    if saving || text == before {
        return;
    }
    with(|s| s.saving = true);
    pe().set_bio_saving(true);
    changed(true);
    let body = json!({ "about": text });
    pool::bg(
        move || api().post("/anime/settings", &body),
        move |res| {
            with(|s| s.saving = false);
            pe().set_bio_saving(false);
            match res {
                Ok(v) => {
                    // what it replaced, kept here: the last eight
                    if !before.trim().is_empty() {
                        keep(|m| {
                            let mut list = m.list("versions").to_vec();
                            if list.first().is_none_or(|f| f.s("text") != before) {
                                list.insert(0, json!({ "at": fmt::now(), "text": before }));
                            }
                            list.truncate(8);
                            m["versions"] = json!(list);
                            m.as_object_mut().map(|o| o.remove("draft"));
                        });
                    }
                    let about = if v.is_object() { v.s("about").to_string() } else { text.clone() };
                    with(|s| {
                        if v.is_object() {
                            s.settings = v;
                        }
                        s.on_anilist = about.clone();
                        s.saved_note = true;
                    });
                    fill_versions();
                    changed(true);
                    profile::about_saved(&about);
                }
                Err(e) => {
                    changed(true);
                    toast::bad(&format!("Your bio wasn't saved: {}", super::social::error_words(&e)));
                }
            }
        },
    );
}

/// The title search under the card button.
fn find(q: &str) {
    if q.chars().count() < 2 {
        pe().set_bio_found(ModelRc::default());
        return;
    }
    pe().set_bio_finding(true);
    let path = format!("/anime/search{}", crate::api::query(&[("q", q)]));
    let asked = q.to_string();
    pool::bg(
        move || api().get_slow(&path, 20),
        move |res| {
            pe().set_bio_finding(false);
            let items = res.map(|v| v.list("items").to_vec()).unwrap_or_default();
            let shows: Vec<Show> = items.iter().take(8).map(|m| show_of(m, Ctx::Card)).collect();
            let m = Rc::new(VecModel::from(shows));
            images::watch_model(&m, |s: &mut Show, url, img| {
                if s.cover_url == url {
                    s.cover = img.clone();
                    true
                } else {
                    false
                }
            });
            let _ = asked;
            pe().set_bio_found(ModelRc::from(m));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, marked: &str) -> (usize, usize) {
        let a = text.find(marked).unwrap();
        (a, a + marked.len())
    }

    #[test]
    fn marks_go_on_and_come_off() {
        let t = "say hello there";
        let (a, c) = at(t, "hello");
        let on = act("bold", t, a, c);
        assert_eq!(on.text, "say **hello** there");
        assert_eq!(&on.text[on.anchor..on.cursor], "hello");
        let off = act("bold", &on.text, on.anchor, on.cursor);
        assert_eq!(off.text, t);
        assert_eq!(&off.text[off.anchor..off.cursor], "hello");
        // a slant inside bold leaves the bold alone
        let s = act("italic", &on.text, on.anchor, on.cursor);
        assert_eq!(s.text, "say **_hello_** there");
        // spaces picked up with the words stay outside the marks
        let (a, c) = at(t, "hello ");
        assert_eq!(act("strike", t, a, c).text, "say ~~hello~~ there");
        // nothing selected: words to type over
        let e = act("spoiler", "x ", 2, 2);
        assert_eq!(e.text, "x ~!what gives it away!~");
        assert_eq!(&e.text[e.anchor..e.cursor], "what gives it away");
    }

    #[test]
    fn lines_get_their_marks() {
        let t = "one\ntwo\n\nthree";
        let q = act("quote", t, 0, t.len());
        assert_eq!(q.text, "> one\n> two\n\n> three");
        assert_eq!(act("quote", &q.text, 0, q.text.len()).text, t);
        // the cursor's line only, and the cursor stays on its words
        let l = act("list", t, 5, 5);
        assert_eq!(l.text, "one\n- two\n\nthree");
        assert_eq!(l.cursor, 7);
        // headings step up, then back to words
        let mut h = sel("Title".into(), 2, 2);
        for want in ["# Title", "## Title", "### Title", "Title"] {
            h = act("heading", &h.text, h.anchor, h.cursor);
            assert_eq!(h.text, want);
        }
        // several lines centred together, on lines of their own
        assert_eq!(act("centre", t, 0, 7).text, "~~~\none\ntwo\n~~~\n\nthree");
        assert_eq!(act("code", t, 0, 7).text, "```\none\ntwo\n```\n\nthree");
    }

    #[test]
    fn blocks_stand_on_lines_of_their_own() {
        let r = act("rule", "words here", 3, 3);
        assert_eq!(r.text, "words here\n\n---\n");
        assert_eq!(r.cursor, r.text.len());
        let r = act("rule", "a\n\nb", 0, 0);
        assert_eq!(r.text, "a\n\n---\n\nb");
        let c = card("see\nmore", 1, 1, 20912);
        assert_eq!(c.text, "see\nhttps://anilist.co/anime/20912/\nmore");
        let v = video("", 0, 0, "https://youtu.be/dQw4w9WgXcQ?t=3", true);
        assert_eq!(v.text, "~~~youtube(https://www.youtube.com/watch?v=dQw4w9WgXcQ)~~~\n");
        let p = picture("hi", 2, 2, "https://a.b/c.png", "50%", "inline");
        assert_eq!(p.text, "hiimg50%(https://a.b/c.png)");
        let p = picture("hi", 2, 2, "https://a.b/c.png", "200", "left");
        assert_eq!(p.text, "hi\n<img align=\"left\" width=\"200\" src=\"https://a.b/c.png\">\n");
        let l = link("go here", 3, 7, "https://x.y", "here");
        assert_eq!(l.text, "go [here](https://x.y)");
    }

    #[test]
    fn offsets_from_the_editor_are_made_safe() {
        // past the end, and inside a character
        let t = "語り";
        let s = act("bold", t, 1, 99);
        assert_eq!(s.text, "**語り**");
    }

    #[test]
    fn history_steps_back_through_runs_of_typing() {
        let mut h = History::default();
        h.reset(sel("".into(), 0, 0));
        h.typed(sel("a".into(), 1, 1));
        h.typed(sel("ab".into(), 2, 2));
        h.step(sel("**ab**".into(), 2, 4));
        assert_eq!(h.undo().unwrap().text, "ab");
        assert_eq!(h.undo().unwrap().text, "");
        assert!(h.undo().is_none());
        assert_eq!(h.redo().unwrap().text, "ab");
        // typing after a step back drops what came after
        h.typed(sel("abc".into(), 3, 3));
        assert!(h.redo().is_none());
        assert_eq!(h.undo().unwrap().text, "ab");
    }
}

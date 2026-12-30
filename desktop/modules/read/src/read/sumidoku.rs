//! Sumidoku: the manga server inside this room (`built_in`), asked through its REST API
//! (`/api/v1`). It has the sources, their books, what's downloaded and your own files.
//! `shops` is where the sources are looked after. Tubcal comes with none and suggests none.
//!
//! - A book in it is `sumi:<tag>-<its id>`; the tag is this device's server, so that a key
//!   never means another one's book. A list has books it hasn't met yet: they're
//!   `sumi:<tag>-new~<source>~<its key there>` until they're opened (`settle`).
//! - Pictures come through it too (`sumi:cover:`, `sumi:img:`, `sumi:page:`).
//! - What you've read, it isn't told: Tubcal keeps that itself (`store`), by a title and a
//!   chapter's number, so it's the same whichever source a title is read from.

use super::model::{Block, Book, Card, Chapter, Content, Kind, Page};
use super::{built_in, cache, gather, text};
use crate::blocks;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

const ANSWER_MAX: u64 = 32 * 1024 * 1024;
const PICTURE_MAX: u64 = 40 * 1024 * 1024;

// ── asking it ───────────────────────────────────────────────────────────────

pub const GONE: &str = "It's no longer there.";

/// What it says went wrong, in words to show.
fn trouble(status: u16, body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let said = clean(v["error"]["message"].as_str().unwrap_or(""), 200);
    match (status, v["error"]["code"].as_str().unwrap_or("")) {
        (_, "source_disabled") => "This source is switched off.".into(),
        (_, "other_list") => said,
        (504, _) | (_, "timeout") => "The source took too long to answer.".into(),
        (502, _) | (_, "source_error") => if said.is_empty() { "The source couldn't be read.".into() } else { format!("The source couldn't be read: {said}") },
        (501, _) | (_, "unsupported") => "This source doesn't offer that.".into(),
        (404, _) => GONE.into(),
        _ if said.is_empty() => format!("Sumidoku answered {status}."),
        _ => format!("Sumidoku says: {said}"),
    }
}

fn send(method: &str, path: &str, body: Option<&Value>, accept: &str, max: u64) -> Result<Vec<u8>, String> {
    let (status, b) = built_in::ask(method, &format!("/api/v1{path}"), body, accept, max)?;
    if (200..300).contains(&status) { Ok(b) } else { Err(trouble(status, &b)) }
}

pub(super) fn tell_it(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let b = send(method, path, body, "application/json", ANSWER_MAX)?;
    if b.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&b).map_err(|_| "Sumidoku's answer couldn't be read.".to_string())
}

pub(super) fn get(path: &str) -> Result<Value, String> {
    tell_it("GET", path, None)
}

/// Words for an address: everything but letters and digits written as `%XX`.
pub(super) fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let two = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match two {
            Some(x) => {
                out.push(x);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ── keys ────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
enum Which {
    Book(i64),
    /// Not met yet: a source, and its own key there.
    New(i64, String),
}

/// What's after `sumi:`, taken apart.
fn which(id: &str) -> Option<(&str, Which)> {
    let (tag, rest) = id.split_once('-')?;
    if tag.is_empty() || !tag.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if let Some(new) = rest.strip_prefix("new~") {
        let (source, key) = new.split_once('~')?;
        return Some((tag, Which::New(source.parse().ok()?, dec(key))));
    }
    rest.parse().ok().filter(|n| *n > 0).map(|n| (tag, Which::Book(n)))
}

/// What the lists said of the books in them. A source is asked for a book with it: some leave
/// out of a book's own page what the list had already, such as its name.
static SAID: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Default::default);

fn key_of(id: i64) -> String {
    format!("sumi:{}-{id}", built_in::tag())
}

/// Whether it's a book here that Sumidoku hasn't met.
pub fn is_loose(key: &str) -> bool {
    key.starts_with("sumi:") && key.contains("-new~")
}

/// Whether it's a book of the server in this room: another device's is of no use here.
pub fn is_here(key: &str) -> bool {
    key.strip_prefix("sumi:").and_then(which).is_some_and(|(tag, _)| tag == built_in::tag())
}

/// Its id for a book, which has to be one of this device's.
fn id_of(key: &str) -> Result<i64, String> {
    match key.strip_prefix("sumi:").and_then(which) {
        Some((tag, _)) if tag != built_in::tag() => Err("This book is on another device.".into()),
        Some((_, Which::Book(id))) => Ok(id),
        Some((_, Which::New(source, theirs))) => {
            let said = SAID.lock().unwrap().get(key).cloned();
            let v = tell_it("POST", "/manga", Some(&json!({ "sourceId": source, "mangaKey": theirs, "manga": said })))?;
            let id = v["id"].as_i64().ok_or("This book couldn't be opened.")?;
            // it was read from its source just now
            if cache::kept(&looked(id)).is_none() {
                cache::put(&looked(id), &json!(true));
            }
            Ok(id)
        }
        None => Err("Tubcal can't tell which book this is.".into()),
    }
}

/// A lasting key for a book from a list.
pub fn settle(key: &str) -> Result<String, String> {
    if is_loose(key) { id_of(key).map(key_of) } else { Ok(key.to_string()) }
}

fn looked(id: i64) -> String {
    format!("looked {}", key_of(id))
}

// ── words from the sources ──────────────────────────────────────────────────

/// A line of somebody else's words: nothing in it that moves the ones around it.
pub(super) fn clean(s: &str, max: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !odd(*c)).collect();
    gather::clip_words(s.split_whitespace().collect::<Vec<_>>().join(" ").as_str(), max)
}

fn odd(c: char) -> bool {
    c.is_control() || matches!(c as u32, 0x200e | 0x200f | 0x202a..=0x202e | 0x2066..=0x2069 | 0xfeff | 0xe000..=0xe001)
}

pub(super) fn word(v: &Value, k: &str, max: usize) -> String {
    clean(v[k].as_str().unwrap_or(""), max)
}

pub(super) fn names(v: &Value, k: &str) -> Vec<String> {
    v[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(|s| clean(s, 60)).filter(|s| !s.is_empty()).collect()
}

pub(super) fn is_web(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.username().is_empty() && u.password().is_none())
}

/// Seconds, whether a source counts in them or in thousandths.
fn time(v: &Value) -> i64 {
    let n = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0);
    if n >= 1_000_000_000_000 { n / 1000 } else { n.max(0) }
}

fn description(s: &str) -> String {
    // a source can send as much as it likes, and 6000 are shown
    let s: String = s.chars().filter(|c| *c == '\n' || !odd(*c)).take(60_000).collect();
    let s = gather::clean_description(&s);
    s.lines().map(|l| inline(l).1).collect::<Vec<_>>().join("\n").trim().chars().take(6000).collect()
}

/// One line of Markdown, as Markdown with nothing in it but bold and italics, and plain.
/// A link is its words and a picture its name.
fn inline(s: &str) -> (String, String) {
    fn close(rest: &str, mark: &str) -> Option<usize> {
        // `mark` with words before it, not a longer row of the same sign
        let one = mark.chars().next()?;
        rest.match_indices(mark).map(|(i, _)| i).find(|i| {
            *i > 0
                && !rest[..*i].ends_with(char::is_whitespace)
                && !rest[..*i].ends_with('\\')
                && !rest[i + mark.len()..].starts_with(one)
                && (one != '_' || !rest[i + mark.len()..].starts_with(char::is_alphanumeric))
        })
    }
    let (mut md, mut plain) = (String::new(), String::new());
    let mut rest = s;
    let mut last = ' ';
    // Every sign without a partner is looked for to the end of the line. A line made of nothing else would take
    // hours, so there's an end to it that no text comes near
    let mut looks = 16 * s.len() + (1 << 16);
    let mut ends = true;
    while let Some(c) = rest.chars().next() {
        if c == '\\' {
            if let Some(n) = rest[1..].chars().next().filter(char::is_ascii_punctuation) {
                md.push_str(&blocks::esc(&n.to_string()));
                plain.push(n);
                last = n;
                rest = &rest[1 + n.len_utf8()..];
                continue;
            }
        }
        if (c == '*' || c == '_') && (c == '*' || !last.is_alphanumeric()) {
            let long: String = [c, c].iter().collect();
            let mark = if rest.starts_with(&long) { long } else { c.to_string() };
            let after = &rest[mark.len()..];
            let end = if looks == 0 || after.starts_with(char::is_whitespace) { None } else { close(after, &mark) };
            looks = looks.saturating_sub(end.unwrap_or(after.len()));
            if let Some(i) = end {
                let (m, p) = inline(&after[..i]);
                let with = if mark.len() == 2 { "**" } else { "*" };
                md.push_str(&format!("{with}{m}{with}"));
                plain.push_str(&p);
                last = c;
                rest = &after[i + mark.len()..];
                continue;
            }
        }
        if c == '[' || rest.starts_with("![") {
            let open = if c == '[' { 1 } else { 2 };
            // up to the first bracket: there are none in a link's words
            let link = rest[open..].find(['[', ']']).map(|n| (&rest[open..open + n], &rest[open + n..])).and_then(|(w, r)| Some((w, r.strip_prefix("](")?)));
            let link = link.filter(|_| ends).and_then(|(w, r)| {
                let e = r.find(')');
                ends = e.is_some();
                Some((w, open + w.len() + 2 + e? + 1))
            });
            if let Some((words, to)) = link {
                let (m, p) = inline(words);
                md.push_str(&m);
                plain.push_str(&p);
                last = ')';
                rest = &rest[to..];
                continue;
            }
        }
        md.push_str(&blocks::esc(&c.to_string()));
        plain.push(c);
        last = c;
        rest = &rest[c.len_utf8()..];
    }
    (md, plain)
}

/// A page of a chapter that's words: Markdown as sources write it, or HTML.
fn prose(s: &str, picture: &dyn Fn(&str) -> Option<String>) -> Vec<Block> {
    let low = s.to_ascii_lowercase();
    if ["<p>", "<p ", "<br", "<div", "</p>"].iter().any(|t| low.contains(t)) {
        return text::blocks_of(s)
            .into_iter()
            .filter_map(|b| match b {
                Block::Picture { url } => picture(&url).map(|url| Block::Picture { url }),
                b => Some(b),
            })
            .collect();
    }
    let mut out: Vec<Block> = Vec::new();
    for line in s.lines() {
        let line: String = line.chars().filter(|c| *c == '\t' || !odd(*c)).collect();
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let bare: String = t.chars().filter(|c| !c.is_whitespace()).collect();
        if bare.len() >= 3 && ["*", "-", "_"].iter().any(|m| bare.trim_matches(|c| m.starts_with(c)).is_empty()) {
            out.push(Block::Rule);
        } else if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            out.push(Block::Head { text: inline(t.trim_start_matches('#').trim()).1 });
        } else if let Some(url) = t.strip_prefix("![").and_then(|r| r.split_once("](")).and_then(|(_, r)| r.strip_suffix(')')) {
            out.extend(picture(url.split_whitespace().next().unwrap_or("")).map(|url| Block::Picture { url }));
        } else {
            let (md, plain) = inline(t.trim_start_matches("> "));
            if !plain.trim().is_empty() {
                out.push(Block::P { md, plain });
            }
        }
    }
    out
}

// ── books ───────────────────────────────────────────────────────────────────

fn kind_of(m: &Value) -> Kind {
    match m["viewer"].as_str() {
        Some("Webtoon" | "Vertical") => Kind::Webtoon,
        _ => Kind::Manga,
    }
}

/// Its cover, by way of the server.
fn cover_of(source: i64, m: &Value) -> String {
    let theirs = m["cover"].as_str().unwrap_or("");
    let tag = built_in::tag();
    match m["id"].as_i64() {
        // a cover that changes has another address
        Some(id) => format!("sumi:cover:{tag}-{id}:{}", mark(theirs)),
        None if is_web(theirs) => format!("sumi:img:{tag}-{source}:{theirs}"),
        None => String::new(),
    }
}

/// Eight signs that change when `s` does.
fn mark(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

fn makers(m: &Value) -> Vec<String> {
    let mut all = names(m, "authors");
    for a in names(m, "artists") {
        if !all.contains(&a) {
            all.push(a);
        }
    }
    all.truncate(4);
    all
}

/// A book its source gives no name.
pub const UNTITLED: &str = "Untitled";

fn title_of(m: &Value) -> String {
    let t = word(m, "title", 300);
    if t.is_empty() { UNTITLED.into() } else { t }
}

fn is_adult(m: &Value) -> bool {
    m["content_rating"].as_str() == Some("NSFW")
}

fn status_of(m: &Value) -> &'static str {
    match m["status"].as_str() {
        Some("Ongoing") => "Ongoing",
        Some("Completed") => "Complete",
        Some("Hiatus") => "On hiatus",
        Some("Cancelled") => "Cancelled",
        _ => "",
    }
}

/// A book in a list. `source` is where the list is from, when an entry doesn't say.
fn card_of(m: &Value, source: i64) -> Option<Card> {
    let source = m["sourceId"].as_i64().unwrap_or(source);
    let key = match m["id"].as_i64() {
        Some(id) => key_of(id),
        None => {
            let key = format!("sumi:{}-new~{source}~{}", built_in::tag(), enc(m["key"].as_str().filter(|k| !k.is_empty() && k.len() < 2000)?));
            let mut said = SAID.lock().unwrap();
            if said.len() >= 400 {
                said.clear();
            }
            said.insert(key.clone(), m.clone());
            key
        }
    };
    Some(Card { key, title: title_of(m), native: String::new(), author: makers(m).join(", "), cover: cover_of(source, m), kind: kind_of(m), line: String::new(), adult: is_adult(m) })
}

// ── chapters, one to a number ───────────────────────────────────────────────

/// What a chapter with this number is called in every source.
pub fn by_number(n: f64) -> String {
    format!("c{}", if n == 0.0 { "0".to_string() } else { gather::number_text(n) })
}

/// A chapter as a source lists it: the same one may be there in several languages, and from
/// several groups.
struct Listed<'a> {
    v: &'a Value,
    sid: i64,
    number: Option<f64>,
    volume: Option<f64>,
    title: String,
    lang: String,
    by: String,
    locked: bool,
    here: bool,
}

fn listed(c: &Value) -> Listed<'_> {
    let number = |k: &str| c[k].as_f64().filter(|n| *n >= 0.0);
    let here = c["isDownloaded"].as_bool() == Some(true);
    Listed {
        v: c,
        sid: c["id"].as_i64().unwrap_or(0),
        number: number("chapter_number"),
        volume: number("volume_number"),
        title: word(c, "title", 300),
        lang: tongue(c["language"].as_str().unwrap_or("")),
        by: names(c, "scanlators").join(", "),
        locked: c["locked"].as_bool() == Some(true) && !here,
        here,
    }
}

fn tongue(code: &str) -> String {
    code.split(['-', '_']).next().unwrap_or("").to_lowercase()
}

/// The language of the words around you, for a source that has several.
static MINE: Mutex<String> = Mutex::new(String::new());

/// `lang` as a code ("pt-BR"). The phone says it; elsewhere it's in the environment.
#[cfg(phone)]
pub fn speak(lang: &str) {
    *MINE.lock().unwrap() = tongue(lang);
}

pub fn my_language() -> String {
    let mine = MINE.lock().unwrap().clone();
    if !mine.is_empty() {
        return mine;
    }
    let env = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).unwrap_or_default();
    Some(tongue(env.split('.').next().unwrap_or(""))).filter(|l| l.len() == 2).unwrap_or_else(|| "en".into())
}

/// The language a book is read in: yours, else English, else what most of it is in.
fn language_of(all: &[Listed], mine: &str) -> String {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for c in all.iter().filter(|c| !c.lang.is_empty()) {
        *count.entry(&c.lang).or_default() += 1;
    }
    let most = count.values().copied().max().unwrap_or(0);
    // a handful in your language isn't the book in your language
    let enough = |l: &str| count.get(l).is_some_and(|n| *n * 4 >= most);
    [mine, "en"].iter().find(|l| enough(l)).map(|l| l.to_string()).unwrap_or_else(|| {
        let mut by: Vec<(&str, usize)> = count.into_iter().collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        by.first().map(|x| x.0.to_string()).unwrap_or_default()
    })
}

/// Whether the numbers begin again in each volume, as some books of one's own do: then the
/// volume is part of a chapter's name.
fn begins_again(all: &[Listed]) -> bool {
    let mut at: HashMap<(&str, &str, i64), HashSet<i64>> = HashMap::new();
    let cent = |n: f64| (n * 100.0).round() as i64;
    for c in all {
        if let (Some(n), Some(v)) = (c.number, c.volume) {
            at.entry((&c.lang, &c.by, cent(n))).or_default().insert(cent(v));
        }
    }
    let twice = at.values().filter(|v| v.len() > 1).count();
    twice > 0 && twice * 3 >= at.len()
}

/// A source's chapters as the contents: oldest first, one to a number, in one language, by
/// the group that did most of them. Which language that was, and which are downloaded.
fn arrange(chapters: &Value, title: &str, mine: &str) -> (Vec<Chapter>, String, HashSet<String>) {
    let all: Vec<Listed> = chapters.as_array().into_iter().flatten().filter(|c| c["trashed"].as_bool() != Some(true) && c["id"].is_i64()).map(listed).collect();
    let lang = language_of(&all, mine);
    let again = begins_again(&all);
    let mut groups: HashMap<&str, usize> = HashMap::new();
    for c in all.iter().filter(|c| c.lang == lang) {
        *groups.entry(&c.by).or_default() += 1;
    }
    let numbered = all.iter().any(|c| c.number.is_some());
    let named = |c: &Listed, i: usize| -> String {
        let v = c.volume.map(|v| format!("v{}", gather::number_text(v)));
        match (c.number, v) {
            (Some(n), Some(v)) if again => format!("{v}{}", by_number(n)),
            (Some(n), _) => by_number(n),
            (None, v) => {
                let name: String = super::anilist::squash(&c.title).chars().take(60).collect();
                match v {
                    Some(v) if name.is_empty() || !numbered => v,
                    _ if name.is_empty() => format!("~{}", i + 1),
                    _ => format!("~{name}"),
                }
            }
        }
    };
    // the best of each
    let rank = |c: &Listed| (c.lang == lang, !c.locked, c.here, groups.get(c.by.as_str()).copied().unwrap_or(0), c.sid);
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut best: Vec<(String, usize, Option<f64>)> = Vec::new();
    for (i, c) in all.iter().enumerate() {
        let id = named(c, i);
        match at.get(&id) {
            Some(j) => {
                let b = &mut best[*j];
                b.2 = b.2.or(c.volume);
                if rank(c) > rank(&all[b.1]) {
                    b.1 = i;
                }
            }
            None => {
                at.insert(id.clone(), best.len());
                best.push((id, i, c.volume));
            }
        }
    }
    // in the order of their numbers; one without stays behind the one it came after
    let mut last = (-1.0, -1.0);
    let mut order: Vec<((f64, f64), usize)> = Vec::with_capacity(best.len());
    for (j, (_, i, volume)) in best.iter().enumerate() {
        let c = &all[*i];
        match c.number {
            Some(n) => last = (if again { volume.unwrap_or(last.0) } else { 0.0 }, n),
            None if !numbered && c.volume.is_some() => last = (c.volume.unwrap_or(0.0), 0.0),
            None => {}
        }
        order.push((last, j));
    }
    order.sort_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)).then(a.1.cmp(&b.1)));
    let mut downloaded = HashSet::new();
    let alone = best.len() == 1;
    let mut out: Vec<Chapter> = Vec::with_capacity(best.len());
    for (_, j) in order {
        let (id, i, volume) = &best[j];
        let c = &all[*i];
        let mut name = gather::bare_title(c.number.unwrap_or(0.0), &c.title).to_string();
        if name.is_empty() && c.number.is_none() {
            name = match c.volume {
                Some(v) => format!("Volume {}", gather::number_text(v)),
                None if alone => title.to_string(),
                None => format!("#{}", j + 1),
            };
        }
        // number 0 is a prologue, and has to say so itself
        if name.is_empty() && c.number == Some(0.0) {
            name = "Chapter 0".into();
        }
        if c.here {
            downloaded.insert(id.clone());
        }
        out.push(Chapter {
            id: id.clone(),
            sid: c.sid,
            title: name,
            number: c.number.unwrap_or(0.0),
            at: time(&c.v["date_uploaded"]),
            part: volume.filter(|v| *v > 0.0 && c.number.is_some()).map(|v| format!("Volume {}", gather::number_text(v))).unwrap_or_default(),
            locked: c.locked,
            url: c.v["url"].as_str().filter(|u| is_web(u)).unwrap_or("").to_string(),
        });
    }
    headings(&mut out);
    (out, lang, downloaded)
}

/// Volumes are headings only where they make sense: one that a few chapters don't mention
/// goes on over them, and in a book where most don't there are none.
fn headings(all: &mut [Chapter]) {
    if all.iter().filter(|c| !c.part.is_empty()).count() * 2 < all.len() {
        all.iter_mut().for_each(|c| c.part.clear());
        return;
    }
    let mut last = String::new();
    for i in 0..all.len() {
        if !all[i].part.is_empty() {
            last = all[i].part.clone();
        } else if !last.is_empty() && all[i..].iter().find(|c| !c.part.is_empty()).is_some_and(|c| c.part == last) {
            all[i].part = last.clone();
        }
    }
}

fn book_of(m: &Value, chapters: &Value) -> Book {
    let id = m["id"].as_i64().unwrap_or(0);
    let title = title_of(m);
    let (chapters, lang, downloaded) = arrange(chapters, &title, &my_language());
    let from = m["sourceId"].as_i64().unwrap_or(0);
    let known = source_named(from);
    Book {
        key: key_of(id),
        from: key_of(id),
        source: known.as_ref().map(|s| s.name.clone()).unwrap_or_default(),
        source_id: from,
        title,
        native: String::new(),
        author: makers(m).join(", "),
        cover: cover_of(from, m),
        kind: kind_of(m),
        summary: description(m["description"].as_str().unwrap_or("")),
        status: status_of(m).into(),
        tags: names(m, "tags"),
        url: m["url"].as_str().filter(|u| is_web(u)).unwrap_or("").to_string(),
        lang: if lang.is_empty() { "en".into() } else { lang },
        adult: is_adult(m),
        chapters,
        downloaded,
        ltr: m["viewer"].as_str() == Some("LeftToRight"),
        paged: matches!(m["viewer"].as_str(), Some("LeftToRight" | "RightToLeft")),
        local: known.is_some_and(|s| s.local),
    }
}

/// A book with its chapters. `ttl` is how old what's known from the source may be; a source
/// that can't be reached leaves what there was.
pub fn book(key: &str, ttl: i64) -> Result<Book, String> {
    let id = id_of(key)?;
    learn_names();
    let ask = |again: bool| -> Result<Book, String> {
        let m = get(&format!("/manga/{id}{}", if again { "?refresh=true" } else { "" }))?;
        let c = get(&format!("/manga/{id}/chapters?sort=source&order=desc{}", if again { "&refresh=true" } else { "" }))?;
        Ok(book_of(&m, &c))
    };
    let age = cache::kept(&looked(id)).map(|(at, _)| crate::fmt::now() - at).unwrap_or(i64::MAX);
    if age > ttl {
        match ask(true) {
            Ok(b) => {
                cache::put(&looked(id), &json!(true));
                return Ok(b);
            }
            Err(e) => return ask(false).ok().filter(|b| !b.chapters.is_empty()).ok_or(e),
        }
    }
    ask(false)
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    let (_, c) = book.chapter(id).ok_or("This chapter is no longer listed.")?;
    if c.locked {
        return Err(format!("This chapter is locked on {}.", if book.source.is_empty() { "its site" } else { &book.source }));
    }
    content_of(c.sid, &get(&format!("/chapter/{}/pages", c.sid))?)
}

fn content_of(chapter: i64, v: &Value) -> Result<Content, String> {
    let pages: Vec<&Value> = v.as_array().into_iter().flatten().collect();
    if pages.is_empty() {
        return Err("This chapter has no pages.".into());
    }
    let tag = built_in::tag();
    let picture = |p: &Value, i: usize| {
        let size = |k: &str| p[k].as_u64().filter(|n| *n < 100_000).unwrap_or(0) as u32;
        Page { url: format!("sumi:page:{tag}-{chapter}:{}:{}", p["index"].as_i64().unwrap_or(i as i64), p["cacheRevision"].as_i64().unwrap_or(0)), w: size("width"), h: size("height") }
    };
    if !pages.iter().any(|p| p["content"]["Text"].is_string()) {
        return Ok(Content::Pages { pages: pages.iter().enumerate().map(|(i, p)| picture(p, i)).collect() });
    }
    // a novel, with pictures between
    let mut blocks = Vec::new();
    for (i, p) in pages.iter().enumerate() {
        match p["content"]["Text"].as_str() {
            Some(t) => blocks.extend(prose(t, &|url| is_web(url).then(|| url.to_string()))),
            None => blocks.push(Block::Picture { url: picture(p, i).url }),
        }
    }
    if blocks.is_empty() {
        return Err("This chapter has no words in it.".into());
    }
    Ok(Content::Text { blocks })
}

/// A cover or a page, by what's after `sumi:`.
fn picture_of(rest: &str) -> Result<Vec<u8>, String> {
    let bad = "That isn't one of the room's pictures.";
    let (what, rest) = rest.split_once(':').ok_or(bad)?;
    let (place, more) = rest.split_once(':').unwrap_or((rest, ""));
    let id = place.split_once('-').filter(|(t, _)| *t == built_in::tag()).and_then(|(_, i)| i.parse::<i64>().ok()).ok_or(bad)?;
    let path = match what {
        "cover" => format!("/manga/{id}/cover?v={}", enc(more)),
        "img" if is_web(more) => format!("/sources/{id}/image?url={}", enc(more)),
        "page" => format!("/chapter/{id}/page/{}", more.split(':').next().and_then(|i| i.parse::<u32>().ok()).ok_or(bad)?),
        _ => return Err(bad.into()),
    };
    send("GET", &path, None, "image/avif,image/webp,image/png,image/jpeg,image/*;q=0.8", PICTURE_MAX)
}

pub fn is_picture(url: &str) -> bool {
    url.starts_with("sumi:")
}

pub fn picture(url: &str) -> Result<Vec<u8>, String> {
    picture_of(url.strip_prefix("sumi:").unwrap_or(""))
}

// ── the sources ─────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Serialize)]
pub struct Shop {
    pub id: i64,
    pub name: String,
    /// "English", "" for many.
    pub lang: String,
    /// The same as codes.
    pub langs: Vec<String>,
    /// A folder of your own files.
    pub local: bool,
}

static NAMES: Mutex<Option<HashMap<i64, Shop>>> = Mutex::new(None);

fn source_named(id: i64) -> Option<Shop> {
    NAMES.lock().unwrap().as_ref().and_then(|m| m.get(&id).cloned())
}

fn learn_names() {
    if NAMES.lock().unwrap().is_none() {
        let _ = sources();
    }
}

pub(super) fn forget_names() {
    *NAMES.lock().unwrap() = None;
}

/// The sources that are switched on, by name. None at all until one was ever added: asking
/// doesn't start the server for that.
pub fn sources() -> Result<Vec<Shop>, String> {
    if !built_in::used() {
        return Ok(Vec::new());
    }
    Ok(shops(&get("/sources")?))
}

fn shops(v: &Value) -> Vec<Shop> {
    let mut all: Vec<(bool, Shop)> = Vec::new();
    for s in v.as_array().into_iter().flatten() {
        let Some(id) = s["id"].as_i64() else { continue };
        let langs = names(s, "languages");
        let name = word(s, "name", 60);
        let shop = Shop {
            id,
            name: if name.is_empty() { format!("Source {id}") } else { name },
            lang: if langs.len() > 3 || langs.iter().any(|l| l == "multi") { String::new() } else { langs.iter().map(|l| super::shops::language(l)).collect::<Vec<_>>().join(", ") },
            langs: langs.iter().map(|l| tongue(l)).collect(),
            local: s["kind"].as_str() == Some("local"),
        };
        all.push((s["enabled"].as_bool() != Some(false), shop));
    }
    *NAMES.lock().unwrap() = Some(all.iter().map(|(_, s)| (s.id, s.clone())).collect());
    all.sort_by_key(|x| x.1.name.to_lowercase());
    all.into_iter().filter(|x| x.0).map(|x| x.1).collect()
}

/// A page of a source's books that go by `q` (all of them when it's empty), and whether
/// there's another.
pub fn look_in(source: i64, q: &str, page: i64) -> Result<(Vec<Card>, bool), String> {
    let q = q.trim();
    let v = tell_it("POST", &format!("/sources/{source}/search"), Some(&json!({ "query": if q.is_empty() { Value::Null } else { json!(q) }, "page": page.max(1) })))?;
    Ok(in_source(source, &v))
}

/// The books in your own folders, by title.
pub fn own_files() -> Result<Vec<Card>, String> {
    let mut out: Vec<Card> = Vec::new();
    for shop in sources()?.into_iter().filter(|s| s.local) {
        for page in 1..=40 {
            let (cards, more) = look_in(shop.id, "", page)?;
            out.extend(cards);
            if !more {
                break;
            }
        }
    }
    out.sort_by_key(|c| c.title.to_lowercase());
    Ok(out)
}

fn in_source(id: i64, v: &Value) -> (Vec<Card>, bool) {
    let mut seen = HashSet::new();
    (v["entries"].as_array().into_iter().flatten().filter_map(|m| card_of(m, id)).filter(|c| seen.insert(c.key.clone())).collect(), v["hasNextPage"].as_bool() == Some(true))
}

// ── downloads ───────────────────────────────────────────────────────────────

/// A book with chapters on this device, or on their way.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Loaded {
    /// The source's book: `sumi:<tag>-<id>`.
    pub from: String,
    pub title: String,
    pub cover: String,
    pub done: usize,
    pub waiting: usize,
    pub failed: usize,
}

pub fn downloads() -> Result<Vec<Loaded>, String> {
    if !built_in::used() {
        return Ok(Vec::new());
    }
    Ok(loaded(&get("/downloads")?))
}

fn loaded(v: &Value) -> Vec<Loaded> {
    let mut out: Vec<Loaded> = Vec::new();
    for d in v.as_array().into_iter().flatten() {
        let Some(id) = d["mangaId"].as_i64() else { continue };
        let from = key_of(id);
        let i = out.iter().position(|x| x.from == from).unwrap_or_else(|| {
            out.push(Loaded { from, title: clean(d["mangaTitle"].as_str().unwrap_or(""), 300), cover: format!("sumi:cover:{}-{id}", built_in::tag()), ..Default::default() });
            out.len() - 1
        });
        match d["status"].as_str() {
            Some("finished") => out[i].done += 1,
            Some("error") => out[i].failed += 1,
            _ => out[i].waiting += 1,
        }
    }
    // what's still coming first
    out.sort_by(|a, b| (b.waiting > 0).cmp(&(a.waiting > 0)).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    out
}

fn sids(b: &Book, chapters: &[String]) -> Vec<i64> {
    let want: HashSet<&String> = chapters.iter().collect();
    b.chapters.iter().filter(|c| want.contains(&c.id)).map(|c| c.sid).collect()
}

/// Chapters to download; how many will be.
pub fn download(b: &Book, chapters: &[String]) -> Result<i64, String> {
    let v = tell_it("POST", "/downloads", Some(&json!({ "chapterIds": sids(b, chapters) })))?;
    Ok(v["queued"].as_array().map_or(0, |q| q.len() as i64))
}

/// Takes chapters off this device's disk (or out of what's still coming).
pub fn undownload(b: &Book, chapters: &[String]) -> Result<(), String> {
    tell_it("POST", "/downloads/delete", Some(&json!({ "chapterIds": sids(b, chapters) }))).map(|_| ())
}

/// The same for all of a book's.
pub fn undownload_all(from: &str) -> Result<(), String> {
    tell_it("POST", "/downloads/delete", Some(&json!({ "mangaIds": [id_of(from)?] }))).map(|_| ())
}

/// The ones that failed, once more.
pub fn download_again(from: &str) -> Result<(), String> {
    let id = id_of(from)?;
    let v = get(&format!("/downloads?mangaId={id}"))?;
    let failed: Vec<i64> = v.as_array().into_iter().flatten().filter(|d| d["status"] == "error").filter_map(|d| d["chapterId"].as_i64()).collect();
    tell_it("POST", "/downloads", Some(&json!({ "chapterIds": failed }))).map(|_| ())
}

#[cfg(test)]
#[path = "sumidoku_tests.rs"]
mod tests;

//! The room's books. A title goes by its AniList id: its facts are AniList's, its chapters
//! are from the source you read it from (`store`'s `linked`, or the best `seek` found). A
//! book of your own files goes by its own key and is asked for as it is.

use super::model::{Book, Card, Content, Kind};
use super::seek::{self, Wanted};
use super::store::{self, media_of};
use super::{anilist, cache, sumidoku};
use serde::{Deserialize, Serialize};

/// What's known of a title without asking AniList again.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Facts {
    pub card: Card,
    pub wanted: Wanted,
    #[serde(default)]
    pub finished: bool,
    #[serde(default)]
    pub chapters: i64,
    /// Whether AniList was asked for this title by itself: a list says less.
    #[serde(default)]
    pub whole: bool,
}

fn key(id: i64) -> String {
    format!("title {id}")
}

fn facts_of(m: &anilist::Media, whole: bool) -> Facts {
    Facts { card: m.card(), wanted: Wanted::of(m), finished: m.finished(), chapters: m.chapters.unwrap_or(0), whole }
}

fn put(f: &Facts) {
    if let Ok(v) = serde_json::to_value(f) {
        cache::put(&key(f.wanted.id), &v);
    }
}

/// A title as AniList has it now, remembered; what's on the desk takes its name and cover.
pub fn meet(m: &anilist::Media) -> Facts {
    let f = facts_of(m, true);
    put(&f);
    let dull = store::read(|s| s.get(&f.card.key).is_some_and(|k| k.title != f.card.title || k.cover != f.card.cover || k.author.is_empty() && !f.card.author.is_empty()));
    if dull {
        store::change(|s| {
            if let Some(k) = s.get_mut(&f.card.key) {
                let kind = k.kind;
                k.dress(&f.card);
                k.kind = kind;
            }
        });
    }
    f
}

/// The same from a list (yours, or a search), unless it's known already.
pub fn glimpse(all: &[anilist::Media]) {
    for m in all {
        if known(m.id).is_none() {
            put(&facts_of(m, false));
        }
    }
}

pub fn known(id: i64) -> Option<Facts> {
    cache::kept(&key(id)).and_then(|(_, v)| serde_json::from_value(v).ok())
}

/// What's known of a title: from AniList, else as it's on the desk.
pub fn facts(id: i64) -> Result<Facts, String> {
    let had = known(id);
    if let Some(f) = had.clone().filter(|f| f.whole) {
        return Ok(f);
    }
    match anilist::media(id) {
        Ok(m) => Ok(meet(&m)),
        Err(e) => had
            .or_else(|| {
                store::read(|s| s.get(&format!("anilist:{id}")).cloned()).map(|k| Facts {
                    wanted: Wanted { id, names: [&k.title, &k.native].into_iter().filter(|n| !n.is_empty()).cloned().collect(), authors: vec![k.author.clone()].into_iter().filter(|a| !a.is_empty()).collect(), others: Vec::new() },
                    card: Card { key: k.key, title: k.title, native: k.native, author: k.author, cover: k.cover, kind: k.kind, line: String::new(), adult: k.adult },
                    ..Default::default()
                })
            })
            .ok_or(e),
    }
}

/// A source's book as the title it is.
fn dressed(mut b: Book, f: &Facts) -> Book {
    let last = b.open_chapters().map(|c| c.number).fold(0.0, f64::max);
    let over = f.finished || b.status == "Complete";
    // the end of a story isn't here before its last chapter is
    let whole = over && (f.chapters <= 0 || last >= f.chapters as f64);
    b.status = if whole { "Complete".into() } else if over { "Ongoing".into() } else { b.status };
    if b.kind != Kind::Webtoon && !b.paged {
        b.kind = f.card.kind;
    }
    b.key = f.card.key.clone();
    b.title = f.card.title.clone();
    b.native = f.card.native.clone();
    if !f.card.author.is_empty() {
        b.author = f.card.author.clone();
    }
    if !f.card.cover.is_empty() {
        b.cover = f.card.cover.clone();
    }
    b.adult |= f.card.adult;
    b
}

pub const NOVEL: &str = "This is a novel. Your sources are only searched for manga.";
pub const BARE: &str = "Chapters come from sources. Add one, or a folder of your own files.";

/// Why there's nothing to read, when the sources that answered don't have it.
fn nowhere(asked: usize, silent: usize) -> String {
    match (asked.saturating_sub(silent), silent) {
        (0, _) => "None of your sources answered.".into(),
        (1, 0) => "Your source doesn't have it.".into(),
        (1, _) => "The one source that answered doesn't have it.".into(),
        (n, 0) => format!("None of your {n} sources has it."),
        (n, _) => format!("None of the {n} sources that answered has it."),
    }
}

/// A title's page, as far as the sources go.
#[derive(Clone, Debug, Default)]
pub struct Opened {
    /// ready | none (no source has it) | bare (there are no sources) | novel | trouble
    pub state: &'static str,
    pub book: Option<Book>,
    /// Every source that has it, the best first.
    pub offers: Vec<seek::Offer>,
    /// How many were asked, and which of them didn't answer.
    pub asked: usize,
    pub silent: Vec<String>,
    /// Why there's nothing to read, in a sentence.
    pub said: String,
    /// The sources should be asked again, once this is shown.
    pub old: bool,
}

/// A title with the chapters of the source you chose, else of the best there is. The
/// sources are only searched when that isn't known, or `again`.
pub fn open(key: &str, ttl: i64, again: bool) -> Result<Opened, String> {
    let id = media_of(key);
    if id == 0 {
        return Ok(Opened { state: "ready", book: Some(sumidoku::book(key, ttl)?), ..Default::default() });
    }
    let f = facts(id)?;
    let shops = sumidoku::sources()?;
    let mut linked = store::read(|s| s.from_for(id)).filter(|k| sumidoku::is_here(k));
    // by its name the sources would have the manga that was made of it
    if linked.is_none() && f.card.kind == Kind::Novel {
        return Ok(Opened { state: "novel", said: NOVEL.into(), ..Default::default() });
    }
    if linked.is_none() && shops.is_empty() {
        return Ok(Opened { state: "bare", said: BARE.into(), ..Default::default() });
    }
    let had = seek::known(id);
    let old = had.as_ref().is_none_or(|s| seek::is_old(s, &shops));
    let ready = linked.is_some() || had.as_ref().is_some_and(|s| s.offers.iter().any(|o| o.chapters > 0));
    let sought = if again || !ready && old { seek::look(&f.wanted, &shops) } else { had.unwrap_or_default() };
    let mut out = Opened { state: "none", asked: sought.asked.len(), silent: sought.silent, old: old && !again && ready, ..Default::default() };
    out.offers = sought.offers;
    let picks: Vec<String> = linked.iter().cloned().chain(out.offers.iter().filter(|o| o.chapters > 0).map(|o| o.from.clone())).collect();
    for from in &picks {
        match sumidoku::book(from, ttl) {
            Ok(b) => {
                (out.state, out.book) = ("ready", Some(dressed(b, &f)));
                return Ok(out);
            }
            Err(e) => {
                // its source was taken out, so it isn't the one you chose any more
                if e == sumidoku::GONE && linked.as_ref() == Some(from) {
                    store::change(|s| s.unlink(id));
                    linked = None;
                    out.old = true;
                } else if out.said.is_empty() {
                    (out.state, out.said) = ("trouble", e);
                }
                // the one you chose is what you want to read, also when it can't be reached now
                if linked.as_ref() == Some(from) {
                    break;
                }
            }
        }
    }
    if out.said.is_empty() {
        out.said = nowhere(out.asked, out.silent.len());
    }
    Ok(out)
}

/// A book with its chapters. `ttl`: how old what its source said may be.
pub fn book(key: &str, ttl: i64) -> Result<Book, String> {
    let o = open(key, ttl, false)?;
    o.book.ok_or(o.said)
}

/// The books on your desk to look at for new chapters: the ones whose turn it is, and a few
/// that no source was found for yet.
pub fn due(every: i64, force: bool) -> Vec<String> {
    let now = crate::fmt::now();
    if sumidoku::sources().map_or(true, |s| s.is_empty()) {
        return Vec::new();
    }
    let (mut on, mut off): (Vec<store::Kept>, Vec<store::Kept>) = store::read(|s| {
        let turn = |k: &&store::Kept| !k.done && (force || every > 0 && now - k.looked >= every);
        s.books.iter().filter(turn).cloned().partition(|k| media_of(&k.key) == 0 || s.from_for(media_of(&k.key)).is_some())
    });
    on.retain(|k| media_of(&k.key) > 0 || sumidoku::is_here(&k.key));
    off.retain(|k| k.kind != Kind::Novel && seek::known(media_of(&k.key)).is_none_or(|s| now - s.at > cache::DAY));
    off.sort_by_key(|k| std::cmp::Reverse(k.opened));
    on.into_iter().chain(off.into_iter().take(5)).map(|k| k.key).collect()
}

/// Books from their sources again, a few at a time. How many chapters are new.
pub fn look(keys: Vec<String>, ttl: i64) -> usize {
    let todo = std::sync::Mutex::new(keys);
    let got = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|t| {
        for _ in 0..4 {
            t.spawn(|| {
                loop {
                    let Some(k) = todo.lock().unwrap().pop() else { return };
                    let b = book(&k, ttl);
                    got.lock().unwrap().push((k, b));
                }
            });
        }
    });
    super::gather::take(got.into_inner().unwrap())
}

/// The AniList title a book of your own files is: 0 not looked for, -1 none.
pub fn media_for(key: &str) -> i64 {
    match store::read(|s| s.media_for(key)) {
        0 => cache::kept(&format!("match {key}")).and_then(|(_, v)| v.as_i64()).unwrap_or(0),
        id => id,
    }
}

pub fn matched(key: &str, id: i64) {
    cache::put(&format!("match {key}"), &serde_json::json!(id));
    store::change(|s| {
        if let Some(k) = s.get_mut(key) {
            k.anilist = id;
        }
    });
}

/// Where a download is shown: the title it was loaded for, else the source's own book.
pub fn title_for(from: &str) -> String {
    store::read(|s| s.title_of(from)).map_or_else(|| from.to_string(), |id| format!("anilist:{id}"))
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    sumidoku::chapter(book, id)
}

// ── books from the Read before this one ─────────────────────────────────────

/// The next book whose title AniList has to be asked for.
pub fn moving() -> Option<store::Kept> {
    store::read(|s| s.moving.first().cloned())
}

/// What AniList said of it: a title takes its place on the desk, nothing takes it off.
pub fn moved(key: &str, found: Option<&anilist::Media>) {
    if let Some(m) = found {
        meet(m);
    }
    store::change(|s| {
        let Some(i) = s.moving.iter().position(|k| k.key == key) else { return };
        let k = s.moving.remove(i);
        if let Some(m) = found {
            let mut k = store::renewed(k, m.id);
            k.dress(&m.card());
            s.welcome(k);
        }
    });
}

/// The titles that came without a cover: a site's own pictures don't move with them.
pub fn undressed() -> Vec<i64> {
    store::read(|s| s.books.iter().filter(|k| k.cover.is_empty()).map(|k| store::media_of(&k.key)).filter(|id| *id > 0).take(20).collect())
}

/// Ask for all of them, one after the other. How many found their place.
pub fn finish_moving() -> usize {
    let mut n = 0;
    for id in undressed() {
        let Ok(m) = anilist::media(id) else { break };
        meet(&m);
        n += 1;
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    while let Some(k) = moving() {
        match anilist::find(&k.title, &k.native, k.kind) {
            Ok(m) => {
                n += m.is_some() as usize;
                moved(&k.key, m.as_ref());
            }
            // another time
            Err(_) => break,
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::model::Chapter;

    #[test]
    fn why_there_is_nothing_to_read() {
        for (asked, silent, said) in [(1, 0, "Your source doesn't have it."), (4, 0, "None of your 4 sources has it."), (4, 2, "None of the 2 sources that answered has it."), (3, 3, "None of your sources answered.")] {
            assert_eq!(nowhere(asked, silent), said);
        }
    }

    #[test]
    fn a_sources_book_goes_by_its_title() {
        let f = Facts { card: Card { key: "anilist:7".into(), title: "Tower".into(), author: "SIU".into(), cover: "https://s4.anilist.co/x.jpg".into(), kind: Kind::Webtoon, ..Default::default() }, finished: true, chapters: 3, ..Default::default() };
        let from = |n: usize, paged| Book { key: "sumi:aa-1".into(), from: "sumi:aa-1".into(), title: "TOWER (en)".into(), author: "somebody".into(), paged, chapters: (1..=n).map(|i| Chapter { id: format!("c{i}"), number: i as f64, ..Default::default() }).collect(), ..Default::default() };
        let b = dressed(from(2, false), &f);
        assert_eq!((b.key.as_str(), b.from.as_str(), b.title.as_str(), b.author.as_str(), b.kind), ("anilist:7", "sumi:aa-1", "Tower", "SIU", Kind::Webtoon));
        assert_eq!(b.status, "Ongoing", "a source that hasn't the end yet");
        assert_eq!(dressed(from(3, true), &f).status, "Complete");
        assert_eq!(dressed(from(3, true), &f).kind, Kind::Manga, "a source that says it has pages knows best");
    }
}

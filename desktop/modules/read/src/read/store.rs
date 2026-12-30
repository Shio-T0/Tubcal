//! What the room keeps on this device: the titles on your desk (the ones you're reading or
//! chose to keep), where you stopped in each, the chapters you've read, and which source
//! you read each from. `state/read.json`, written on every change; a private session keeps
//! nothing.

use super::model::{Book, Card, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub chapter: String,
    pub title: String,
    pub number: f64,
    /// A page (pages), or how far down (a strip, text: 0..1).
    pub page: i32,
    pub pages: i32,
    pub fraction: f32,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Kept {
    /// `anilist:30013`, or `sumi:<tag>-<id>` for a book of your own files.
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub native: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub cover: String,
    pub kind: Kind,
    #[serde(default)]
    pub adult: bool,
    pub added: i64,
    /// The last time you read it or opened its page.
    #[serde(default)]
    pub opened: i64,
    #[serde(default)]
    pub place: Option<Place>,
    #[serde(default)]
    pub read: HashSet<String>,
    /// For a book of your own files, the AniList title it is (0: not looked for; -1: none).
    #[serde(default)]
    pub anilist: i64,
    /// Chapters out at the last look, how many there were when you last opened it, and how
    /// many came out since then that you haven't read.
    #[serde(default)]
    pub chapters: usize,
    #[serde(default)]
    pub had: usize,
    #[serde(default)]
    pub fresh: usize,
    #[serde(default)]
    pub latest: i64,
    #[serde(default)]
    pub looked: i64,
    /// Finished: every open chapter read, and the book complete.
    #[serde(default)]
    pub done: bool,
}

impl Kept {
    pub fn of(b: &Book) -> Kept {
        Kept { added: crate::fmt::now(), ..Kept::from(&Card { key: b.key.clone(), title: b.title.clone(), native: b.native.clone(), author: b.author.clone(), cover: b.cover.clone(), kind: b.kind, adult: b.adult, ..Default::default() }) }
    }

    /// The title's facts again (a cover found, a name changed).
    pub fn dress(&mut self, c: &Card) {
        self.title = c.title.clone();
        for (mine, new) in [(&mut self.native, &c.native), (&mut self.author, &c.author), (&mut self.cover, &c.cover)] {
            if !new.is_empty() {
                *mine = new.clone();
            }
        }
        self.kind = c.kind;
        self.adult = c.adult;
    }

    /// Its chapters as its source has them now, and what's new in them.
    pub fn refresh(&mut self, b: &Book) {
        self.rename(b);
        self.dress(&Card { title: b.title.clone(), native: b.native.clone(), author: b.author.clone(), cover: b.cover.clone(), kind: b.kind, adult: b.adult, ..Default::default() });
        let open: Vec<_> = b.open_chapters().collect();
        self.chapters = open.len();
        self.latest = open.iter().map(|c| c.at).max().unwrap_or(0);
        self.fresh = if self.opened == 0 {
            0
        } else if self.latest > 0 {
            open.iter().filter(|c| c.at > self.opened && !self.read.contains(&c.id)).count()
        } else {
            // a source without dates: as many as there are more than there were
            open.iter().skip(if self.had > 0 { self.had } else { open.len() }).filter(|c| !self.read.contains(&c.id)).count()
        };
        self.done = b.status == "Complete" && !open.is_empty() && open.iter().all(|c| self.read.contains(&c.id));
    }

    /// Its page was opened, or a chapter: nothing in it is new any more.
    pub fn visit(&mut self) {
        self.opened = crate::fmt::now();
        self.fresh = 0;
        self.had = self.chapters;
    }

    /// Marks from when a chapter went by its source's own number.
    fn rename(&mut self, b: &Book) {
        let old = |id: &str| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit());
        if !self.read.iter().any(|r| old(r)) && !self.place.as_ref().is_some_and(|p| old(&p.chapter)) {
            return;
        }
        for c in &b.chapters {
            let was = c.sid.to_string();
            if self.read.remove(&was) {
                self.read.insert(c.id.clone());
            }
            if let Some(p) = self.place.as_mut().filter(|p| p.chapter == was) {
                p.chapter = c.id.clone();
            }
        }
        self.read.retain(|r| !old(r));
        self.place = self.place.take().filter(|p| !old(&p.chapter));
    }
}

impl From<&Card> for Kept {
    fn from(c: &Card) -> Kept {
        Kept { key: c.key.clone(), title: c.title.clone(), native: c.native.clone(), author: c.author.clone(), cover: c.cover.clone(), kind: c.kind, adult: c.adult, ..Default::default() }
    }
}

const VERSION: u32 = 2;

#[derive(Serialize, Deserialize, Default)]
pub struct Store {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub books: Vec<Kept>,
    /// The source each title is read from: its AniList id → `sumi:<tag>-<id>`.
    #[serde(default)]
    pub linked: Vec<(i64, String)>,
    /// The ones it was read from before: what was downloaded from them is still that title's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was_linked: Vec<(i64, String)>,
    /// Books from the sites Read had before that AniList hasn't been asked about yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moving: Vec<Kept>,
}

/// `anilist:30013` → 30013.
pub fn media_of(key: &str) -> i64 {
    key.strip_prefix("anilist:").and_then(|id| id.parse().ok()).unwrap_or(0)
}

impl Store {
    pub fn get(&self, key: &str) -> Option<&Kept> {
        self.books.iter().find(|k| k.key == key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Kept> {
        self.books.iter_mut().find(|k| k.key == key)
    }

    /// The book, put on the desk if it isn't.
    pub fn keep(&mut self, b: &Book) -> &mut Kept {
        if !b.from.is_empty() && media_of(&b.key) > 0 {
            self.link(media_of(&b.key), &b.from);
        }
        let i = self.books.iter().position(|k| k.key == b.key).unwrap_or_else(|| {
            self.books.push(Kept::of(b));
            self.books.len() - 1
        });
        self.books[i].refresh(b);
        &mut self.books[i]
    }

    /// A title on the desk that hasn't any chapters yet.
    pub fn put(&mut self, c: &Card) {
        if self.get(&c.key).is_none() {
            let now = crate::fmt::now();
            self.books.push(Kept { added: now, opened: now, ..Kept::from(c) });
        }
    }

    /// The source's book a title is read from.
    pub fn from_for(&self, media: i64) -> Option<String> {
        self.linked.iter().find(|(m, _)| *m == media).map(|(_, k)| k.clone())
    }

    pub fn link(&mut self, media: i64, from: &str) {
        self.unlink(media);
        self.was_linked.retain(|(_, k)| k != from);
        self.linked.push((media, from.to_string()));
    }

    pub fn unlink(&mut self, media: i64) {
        if let Some(i) = self.linked.iter().position(|(m, _)| *m == media) {
            let one = self.linked.remove(i);
            self.was_linked.retain(|x| x.1 != one.1);
            self.was_linked.push(one);
        }
    }

    /// The title a source's book is read as, now or before.
    pub fn title_of(&self, from: &str) -> Option<i64> {
        self.linked.iter().chain(&self.was_linked).find(|(_, k)| k == from).map(|(m, _)| *m)
    }

    /// The AniList title a book is.
    pub fn media_for(&self, key: &str) -> i64 {
        match media_of(key) {
            0 => self.get(key).map(|k| k.anilist).unwrap_or(0),
            id => id,
        }
    }
}

// ── from the Read that had sites of its own ─────────────────────────────────

/// The sites Read once had. A key of one of them opens nothing any more.
pub fn is_gone(key: &str) -> bool {
    ["mplus:", "webtoon:", "rr:", "ao3:", "narou:", "kakuyomu:"].iter().any(|s| key.starts_with(s))
}

/// A book from before as the AniList title it is. Its place goes by the chapter's number;
/// the other marks were the site's own and mean nothing elsewhere.
pub fn renewed(mut k: Kept, media: i64) -> Kept {
    k.key = format!("anilist:{media}");
    k.anilist = 0;
    let site = k.place.take();
    let was_read = site.as_ref().is_some_and(|p| k.read.contains(&p.chapter));
    k.read.clear();
    if let Some(mut p) = site.filter(|p| p.number > 0.0) {
        p.chapter = super::sumidoku::by_number(p.number);
        if was_read {
            k.read.insert(p.chapter.clone());
        }
        k.place = Some(p);
    }
    // the sites gave their pictures to nobody but the reader they knew
    k.cover = Some(k.cover).filter(|c| c.contains("anilist.co")).unwrap_or_default();
    (k.chapters, k.had, k.fresh, k.latest, k.looked, k.done) = (0, 0, 0, 0, 0, false);
    k
}

impl Store {
    /// A title in the place of a book from before; the one read last counts when it was
    /// on the desk twice.
    pub fn welcome(&mut self, k: Kept) {
        match self.books.iter_mut().find(|x| x.key == k.key) {
            Some(x) if x.opened < k.opened => *x = k,
            Some(_) => {}
            None => self.books.push(k),
        }
    }
}

fn moved(old: Store) -> Store {
    let mut new = Store { version: VERSION, linked: old.linked.iter().filter(|(_, k)| k.starts_with("sumi:")).cloned().collect(), ..Default::default() };
    for mut k in old.books {
        let media = old.linked.iter().find(|(_, key)| *key == k.key).map(|(m, _)| *m).filter(|m| *m > 0).unwrap_or(k.anilist);
        if !is_gone(&k.key) {
            // one of Sumidoku's that's on AniList goes by its title too, and is read from where it was
            if k.key.starts_with("sumi:") && media > 0 {
                new.link(media, &k.key);
                k.key = format!("anilist:{media}");
                k.anilist = 0;
            }
            new.welcome(k);
        } else if media > 0 {
            new.welcome(renewed(k, media));
        } else if media == 0 {
            new.moving.push(k);
        }
    }
    new
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn path() -> PathBuf {
    crate::local::state_dir().join("read.json")
}

fn from_disk() -> Store {
    let empty = Store { version: VERSION, ..Default::default() };
    let Ok(raw) = std::fs::read(path()) else { return empty };
    let Ok(s) = serde_json::from_slice::<Store>(&raw) else {
        // the next change would write over it
        let _ = crate::local::write_private(&crate::local::state_dir().join("read-broken.json"), &raw, true);
        return empty;
    };
    if s.version >= VERSION {
        return s;
    }
    // what was there is kept beside it: this can't be undone otherwise
    if !s.books.is_empty() && crate::local::write_private(&crate::local::state_dir().join("read-before.json"), &raw, true).is_err() {
        return s;
    }
    let s = moved(s);
    if let Ok(b) = serde_json::to_vec(&s) {
        write(&b);
    }
    s
}

/// As it was last kept. A phone's private sessions come and go while Tubcal
/// runs: once one ends, what was read in it is forgotten.
#[allow(dead_code)]
pub fn reload() {
    *STORE.lock().unwrap() = Some(from_disk());
}

pub fn lock() -> MutexGuard<'static, Option<Store>> {
    let mut g = STORE.lock().unwrap();
    if g.is_none() {
        *g = Some(if crate::local::private() { Store { version: VERSION, ..Default::default() } } else { from_disk() });
    }
    g
}

/// Run `f` on the store, then write it out.
pub fn change<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    let mut g = lock();
    let out = f(g.as_mut().unwrap());
    if !crate::local::private() {
        if let Ok(b) = serde_json::to_vec(g.as_ref().unwrap()) {
            write(&b);
        }
    }
    out
}

pub fn read<T>(f: impl FnOnce(&Store) -> T) -> T {
    let g = lock();
    f(g.as_ref().unwrap())
}

fn write(b: &[u8]) {
    let _ = crate::local::write_private(&path(), b, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::model::Chapter;

    fn book(n: usize, complete: bool, dated: bool) -> Book {
        Book {
            key: "anilist:77".into(),
            from: "sumi:0a1b2c3d-7".into(),
            title: "A".into(),
            status: if complete { "Complete".into() } else { "Ongoing".into() },
            chapters: (1..=n).map(|i| Chapter { id: format!("c{i}"), sid: 100 + i as i64, title: format!("{i}"), number: i as f64, at: if dated { 1000 + i as i64 } else { 0 }, ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn new_chapters_count_from_your_last_visit() {
        let mut st = Store::default();
        let k = st.keep(&book(3, false, true));
        assert_eq!(k.fresh, 0, "a first look has nothing new");
        k.opened = 1002;
        k.read.extend(["c1".to_string(), "c2".to_string()]);
        let k = st.keep(&book(5, false, true));
        assert_eq!(k.chapters, 5);
        assert_eq!(k.fresh, 3, "3, 4 and 5 came out after the visit");
        k.read.extend(["c3", "c4", "c5"].map(String::from));
        assert!(st.keep(&book(5, true, true)).done);
        assert_eq!(st.media_for("anilist:77"), 77);
        assert_eq!(st.from_for(77).as_deref(), Some("sumi:0a1b2c3d-7"), "what it's read from is remembered with it");
        st.link(77, "sumi:0a1b2c3d-9");
        st.link(78, "sumi:0a1b2c3d-8");
        assert_eq!((st.from_for(77).as_deref(), st.title_of("sumi:0a1b2c3d-9"), st.title_of("sumi:0a1b2c3d-7")), (Some("sumi:0a1b2c3d-9"), Some(77), Some(77)), "downloads from the one before are still the title's");
        st.link(77, "sumi:0a1b2c3d-7");
        assert_eq!((st.linked.len(), st.was_linked.as_slice(), st.title_of("sumi:0a1b2c3d-5")), (2, &[(77, "sumi:0a1b2c3d-9".to_string())][..], None));
    }

    #[test]
    fn a_source_without_dates_has_new_chapters_too() {
        let mut st = Store::default();
        let k = st.keep(&book(3, false, false));
        assert_eq!(k.fresh, 0);
        k.visit();
        assert_eq!(st.keep(&book(3, false, false)).fresh, 0);
        let k = st.keep(&book(5, false, false));
        assert_eq!(k.fresh, 2);
        k.visit();
        assert_eq!(st.keep(&book(5, false, false)).fresh, 0);
    }

    #[test]
    fn books_of_the_old_sites_go_by_their_title() {
        let place = |chapter: &str, number: f64| Some(Place { chapter: chapter.into(), number, page: 3, pages: 20, at: 9, ..Default::default() });
        let k = |key: &str, anilist: i64, place: Option<Place>, read: &[&str]| Kept { key: key.into(), title: key.into(), cover: "https://cdn.example/a.jpg".into(), anilist, place, read: read.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let old = Store {
            books: vec![
                k("mplus:100020", 30013, place("1000486", 12.0), &["1000486", "1"]),
                k("rr:21220", -1, place("7", 7.0), &[]),
                k("webtoon:95", 0, place("95-3", 3.0), &[]),
                k("sumi:0a1b2c3d-7", 86, place("103", 0.0), &["101", "102", "999"]),
                k("sumi:0a1b2c3d-8", -1, None, &[]),
            ],
            linked: vec![(30013, "mplus:100020".into()), (86, "sumi:0a1b2c3d-7".into())],
            ..Default::default()
        };
        let mut new = moved(old);
        assert_eq!(new.books.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(), ["anilist:30013", "anilist:86", "sumi:0a1b2c3d-8"]);
        assert_eq!(new.moving.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(), ["webtoon:95"], "its title is still to be asked for");
        let op = new.get("anilist:30013").unwrap();
        assert_eq!((op.place.as_ref().unwrap().chapter.as_str(), op.read.len(), op.cover.as_str()), ("c12", 1, ""));
        assert_eq!(new.linked, [(86, "sumi:0a1b2c3d-7".to_string())]);
        // marks by the source's own numbers, once it has said which chapters those were
        let mut b = book(3, false, true);
        b.key = "anilist:86".into();
        let k = new.keep(&b);
        assert_eq!(k.place.as_ref().unwrap().chapter, "c3");
        let mut read: Vec<_> = k.read.iter().cloned().collect();
        read.sort();
        assert_eq!(read, ["c1", "c2"]);
    }
}

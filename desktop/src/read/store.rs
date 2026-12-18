//! What the room keeps on this computer: the books on your desk (the ones
//! you're reading or chose to keep), where you stopped in each, the chapters
//! you've read, and which AniList entry each book is. `state/read.json`,
//! written on every change; a private session keeps nothing.

use super::model::{Book, Kind};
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
    pub lang: String,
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
    /// The AniList entry it is (0: not looked for; -1: looked, none found).
    #[serde(default)]
    pub anilist: i64,
    /// Chapters out at the last look, and how many came out since you last
    /// opened it that you haven't read.
    #[serde(default)]
    pub chapters: usize,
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
        Kept {
            key: b.key.clone(),
            title: b.title.clone(),
            native: b.native.clone(),
            author: b.author.clone(),
            cover: b.cover.clone(),
            kind: b.kind,
            lang: b.lang.clone(),
            adult: b.adult,
            added: crate::fmt::now(),
            ..Default::default()
        }
    }

    /// The book's facts again (a cover found, a title changed).
    pub fn refresh(&mut self, b: &Book) {
        self.title = b.title.clone();
        if !b.native.is_empty() {
            self.native = b.native.clone();
        }
        self.author = b.author.clone();
        if !b.cover.is_empty() {
            self.cover = b.cover.clone();
        }
        self.kind = b.kind;
        self.lang = b.lang.clone();
        self.adult = b.adult;
        let open: Vec<_> = b.open_chapters().collect();
        self.chapters = open.len();
        self.latest = open.iter().map(|c| c.at).max().unwrap_or(0);
        self.fresh = open.iter().filter(|c| c.at > self.opened && self.opened > 0 && !self.read.contains(&c.id)).count();
        let all_read = !open.is_empty() && open.iter().all(|c| self.read.contains(&c.id));
        self.done = all_read && b.status == "Complete";
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct Store {
    #[serde(default)]
    pub books: Vec<Kept>,
    /// AniList entries matched to a book on a site: media id → book key.
    #[serde(default)]
    pub linked: Vec<(i64, String)>,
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
        if let Some(i) = self.books.iter().position(|k| k.key == b.key) {
            let k = &mut self.books[i];
            k.refresh(b);
            return k;
        }
        let mut k = Kept::of(b);
        k.refresh(b);
        self.books.push(k);
        self.books.last_mut().unwrap()
    }

    pub fn book_for(&self, media: i64) -> Option<String> {
        self.linked.iter().find(|(m, _)| *m == media).map(|(_, k)| k.clone())
    }

    pub fn link(&mut self, media: i64, key: &str) {
        self.linked.retain(|(m, k)| *m != media && k != key);
        if media > 0 {
            self.linked.push((media, key.to_string()));
        }
        if let Some(k) = self.get_mut(key) {
            k.anilist = media;
        }
    }

    pub fn media_for(&self, key: &str) -> i64 {
        self.linked.iter().find(|(_, k)| k == key).map(|(m, _)| *m).or_else(|| self.get(key).map(|k| k.anilist)).unwrap_or(0)
    }
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn path() -> PathBuf {
    crate::local::state_dir().join("read.json")
}

pub fn lock() -> MutexGuard<'static, Option<Store>> {
    let mut g = STORE.lock().unwrap();
    if g.is_none() {
        let st = if crate::local::private() {
            Store::default()
        } else {
            std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
        };
        *g = Some(st);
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
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("json.tmp");
    if std::fs::write(&tmp, b).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::rename(&tmp, &p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::model::Chapter;

    fn book(n: usize, complete: bool) -> Book {
        Book {
            key: "rr:1".into(),
            title: "A".into(),
            kind: Kind::WebNovel,
            status: if complete { "Complete".into() } else { "Ongoing".into() },
            chapters: (1..=n).map(|i| Chapter { id: i.to_string(), title: format!("{i}"), number: i as f64, at: 1000 + i as i64, ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn new_chapters_count_from_your_last_visit() {
        let mut st = Store::default();
        let k = st.keep(&book(3, false));
        assert_eq!(k.fresh, 0, "a first look has nothing new");
        k.opened = 1002;
        k.read.extend(["1".to_string(), "2".to_string()]);
        let k = st.keep(&book(5, false));
        assert_eq!(k.chapters, 5);
        assert_eq!(k.fresh, 3, "3, 4 and 5 came out after the visit");
        k.read.extend(["3", "4", "5"].map(String::from));
        let k = st.keep(&book(5, true));
        assert!(k.done);
        st.link(77, "rr:1");
        assert_eq!(st.media_for("rr:1"), 77);
        assert_eq!(st.book_for(77).as_deref(), Some("rr:1"));
    }
}

//! What the News room keeps on this computer, in two files:
//! - `news.json` in the app's state folder: your feeds and what you've read.
//!   It's small and written at once on every change.
//! - `news-stories.json` in the cache folder: the stories the feeds carried.
//!   It's written after each look at the feeds; losing it only means the next
//!   look fills it again.
//!
//! It sits behind one lock: the looks at the feeds happen off the interface
//! thread, the interface reads it while drawing.

use super::feeds::Fresh;
use crate::local::{cache_dir, state_dir};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Feed {
    pub id: String,
    pub url: String,
    /// As the feed calls itself.
    pub title: String,
    /// Your own name for it ("" = its title).
    #[serde(default)]
    pub name: String,
    /// Its site's front page.
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub added: i64,
    #[serde(default)]
    pub etag: String,
    #[serde(default)]
    pub modified: String,
    /// The last look, and the last one that worked.
    #[serde(default)]
    pub checked: i64,
    #[serde(default)]
    pub fetched: i64,
    #[serde(default)]
    pub error: String,
}

impl Feed {
    pub fn shown(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        if !self.title.is_empty() {
            return self.title.clone();
        }
        url::Url::parse(&self.url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_else(|| self.url.clone())
    }
}

/// Read ahead: not yet, done, or it didn't work (it isn't tried again).
pub const AHEAD_NOT: u8 = 0;
pub const AHEAD_DONE: u8 = 1;
pub const AHEAD_FAILED: u8 = 2;

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Story {
    pub id: String,
    pub feed: String,
    pub title: String,
    #[serde(default)]
    pub link: String,
    #[serde(default)]
    pub comments: String,
    #[serde(default)]
    pub author: String,
    /// When it came out, or when it was first seen if the feed doesn't say.
    pub at: i64,
    pub seen: i64,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub image: String,
    /// The picture's width as the feed gave it (0: not said).
    #[serde(default)]
    pub image_w: u32,
    #[serde(default)]
    pub counts: String,
    /// Its place in the feed's own order the last time it was read (0 = first).
    #[serde(default)]
    pub rank: usize,
    /// In the feed the last time it was read.
    #[serde(default)]
    pub current: bool,
    #[serde(default)]
    pub ahead: u8,
}

#[derive(Serialize, Deserialize, Default)]
struct Kept {
    #[serde(default)]
    feeds: Vec<Feed>,
    /// Story id → when you read it.
    #[serde(default)]
    read: HashMap<String, i64>,
}

#[derive(Serialize, Deserialize, Default)]
struct Cached {
    #[serde(default)]
    stories: Vec<Story>,
}

#[derive(Default)]
pub struct Store {
    pub feeds: Vec<Feed>,
    pub read: HashMap<String, i64>,
    pub stories: Vec<Story>,
    /// Read in a private session: marked while it lasts, and never written down.
    quiet: HashSet<String>,
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();

fn kept_path() -> PathBuf {
    state_dir().join("news.json")
}

fn cached_path() -> PathBuf {
    cache_dir().join("news-stories.json")
}

fn write(path: PathBuf, bytes: Vec<u8>) {
    let _ = crate::local::write_private(&path, &bytes, false);
}

fn store() -> &'static Mutex<Store> {
    STORE.get_or_init(|| {
        let kept: Kept = std::fs::read(kept_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let cached: Cached = std::fs::read(cached_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let ids: HashSet<&str> = kept.feeds.iter().map(|f| f.id.as_str()).collect();
        let stories = cached.stories.into_iter().filter(|s| ids.contains(s.feed.as_str())).collect();
        Mutex::new(Store { feeds: kept.feeds, read: kept.read, stories, quiet: HashSet::new() })
    })
}

/// The store, held for as long as the guard lives: keep it short.
pub fn lock() -> MutexGuard<'static, Store> {
    store().lock().unwrap_or_else(|e| e.into_inner())
}

/// Write the small file (feeds, read marks).
pub fn save_kept() {
    let bytes = {
        let s = lock();
        let read: HashMap<_, _> = s.read.iter().filter(|(id, _)| !s.is_quiet(id)).collect();
        serde_json::to_vec_pretty(&serde_json::json!({ "feeds": s.feeds, "read": read })).unwrap_or_default()
    };
    write(kept_path(), bytes);
}

/// Write the stories.
pub fn save_stories() {
    let bytes = {
        let s = lock();
        serde_json::to_vec(&serde_json::json!({ "stories": s.stories })).unwrap_or_default()
    };
    write(cached_path(), bytes);
}

pub fn feed_id(url: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    h.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect()
}

impl Store {
    pub fn feed(&self, id: &str) -> Option<&Feed> {
        self.feeds.iter().find(|f| f.id == id)
    }

    pub fn story(&self, id: &str) -> Option<&Story> {
        self.stories.iter().find(|s| s.id == id)
    }

    pub fn is_read(&self, id: &str) -> bool {
        self.read.contains_key(id)
    }

    pub fn has_url(&self, url: &str) -> bool {
        self.feeds.iter().any(|f| f.url == url)
    }

    pub fn unread_in(&self, feed: &str) -> usize {
        self.stories.iter().filter(|s| s.feed == feed && !self.read.contains_key(&s.id)).count()
    }

    pub fn add_feed(&mut self, url: &str, title: &str, site: &str) -> String {
        let id = feed_id(url);
        if !self.feeds.iter().any(|f| f.id == id) {
            self.feeds.push(Feed { id: id.clone(), url: url.into(), title: title.into(), site: site.into(), added: crate::fmt::now(), ..Default::default() });
        }
        id
    }

    /// A feed from another reader's list: the name you gave it there is kept
    /// as your own until the feed shows it's simply its title.
    pub fn add_named(&mut self, url: &str, name: &str) -> String {
        let id = self.add_feed(url, "", "");
        if let Some(f) = self.feeds.iter_mut().find(|f| f.id == id) {
            if f.name.is_empty() && f.title.is_empty() {
                f.name = name.to_string();
            }
        }
        id
    }

    pub fn remove_feed(&mut self, id: &str) {
        self.feeds.retain(|f| f.id != id);
        let gone: HashSet<String> = self.stories.iter().filter(|s| s.feed == id).map(|s| s.id.clone()).collect();
        self.stories.retain(|s| s.feed != id);
        self.read.retain(|k, _| !gone.contains(k));
    }

    /// What a look at a feed found. Stories you've seen keep their read mark
    /// and when they were first seen; the feed's text of them is refreshed.
    /// A story that has left the feed stays until it's older than `keep_days`.
    /// Answers how many came in new.
    pub fn take(&mut self, feed: &str, title: &str, site: &str, fresh: Vec<Fresh>, keep_days: i64) -> usize {
        let now = crate::fmt::now();
        if let Some(f) = self.feeds.iter_mut().find(|f| f.id == feed) {
            if !title.is_empty() {
                f.title = title.to_string();
                // a name that is only the title again isn't a name of your own
                if f.name == f.title {
                    f.name.clear();
                }
            }
            if !site.is_empty() {
                f.site = site.to_string();
            }
        }
        let mut new = 0;
        let mut here: HashSet<String> = HashSet::new();
        // the first look at a feed counts only its newest few as new: a feed
        // with years of posts shouldn't arrive as a wall of unread
        let first = !self.stories.iter().any(|s| s.feed == feed);
        let mut index: HashMap<String, usize> = self.stories.iter().enumerate().map(|(i, s)| (s.id.clone(), i)).collect();
        for (rank, f) in fresh.into_iter().enumerate() {
            if !here.insert(f.id.clone()) {
                continue;
            }
            match index.get(&f.id) {
                Some(&i) => {
                    let s = &mut self.stories[i];
                    if s.feed != feed {
                        // another feed has it already: it stays there
                        continue;
                    }
                    s.title = f.title;
                    s.link = f.link;
                    s.comments = f.comments;
                    s.author = f.author;
                    if let Some(t) = f.published {
                        s.at = t;
                    }
                    if !f.summary.is_empty() || s.ahead != AHEAD_DONE {
                        s.summary = f.summary;
                    }
                    s.html = f.html;
                    // a picture found by reading ahead (often a larger one) stays
                    if s.ahead != AHEAD_DONE || s.image.is_empty() {
                        s.image = f.image;
                        s.image_w = f.image_w;
                    }
                    s.counts = f.counts;
                    s.rank = rank;
                    s.current = true;
                }
                None => {
                    new += 1;
                    let at = f.published.unwrap_or(now);
                    if first && (rank >= 30 || now - at > 7 * 86400) {
                        self.read.insert(f.id.clone(), now);
                    }
                    index.insert(f.id.clone(), self.stories.len());
                    self.stories.push(Story {
                        id: f.id,
                        feed: feed.to_string(),
                        title: f.title,
                        link: f.link,
                        comments: f.comments,
                        author: f.author,
                        at,
                        seen: now,
                        summary: f.summary,
                        html: f.html,
                        image: f.image,
                        image_w: f.image_w,
                        counts: f.counts,
                        rank,
                        current: true,
                        ahead: AHEAD_NOT,
                    });
                }
            }
        }
        let old = now - keep_days * 86400;
        self.stories.retain(|s| s.feed != feed || here.contains(&s.id) || s.seen > old);
        for s in self.stories.iter_mut().filter(|s| s.feed == feed && !here.contains(&s.id)) {
            s.current = false;
        }
        // read marks only for stories still kept, or read lately: a mark can come from your
        // phone before the feed that has the story was looked at here
        let ids: HashSet<&str> = self.stories.iter().map(|s| s.id.as_str()).collect();
        let lately = crate::fmt::now() - 3 * 86_400;
        self.read.retain(|k, at| ids.contains(k.as_str()) || *at > lately);
        new
    }

    pub fn set_read(&mut self, id: &str, read: bool) -> bool {
        if read {
            if self.read.contains_key(id) {
                return false;
            }
            self.read.insert(id.to_string(), crate::fmt::now());
            if crate::local::private() {
                self.quiet.insert(id.to_string());
            }
        } else if self.read.remove(id).is_none() {
            return false;
        } else {
            self.quiet.remove(id);
        }
        true
    }

    /// Read in this private session.
    pub fn is_quiet(&self, id: &str) -> bool {
        self.quiet.contains(id)
    }

    /// The private session is over: what was read in it is forgotten.
    pub fn forget_quiet(&mut self) {
        for id in std::mem::take(&mut self.quiet) {
            self.read.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(id: &str, at: i64) -> Fresh {
        Fresh { id: id.into(), title: id.into(), link: format!("https://x.example/{id}"), published: Some(at), ..Default::default() }
    }

    #[test]
    fn taking_a_feed() {
        let now = crate::fmt::now();
        let mut s = Store::default();
        let f = s.add_feed("https://x.example/rss", "X", "https://x.example/");
        assert_eq!(s.take(&f, "X", "", vec![fresh("a", now - 60), fresh("b", now - 120)], 30), 2);
        assert_eq!(s.unread_in(&f), 2);
        assert!(s.set_read("a", true));
        // a second look: a stays read, c is new, b has left the feed but stays
        assert_eq!(s.take(&f, "X", "", vec![fresh("c", now), fresh("a", now - 60)], 30), 1);
        assert!(s.is_read("a"));
        assert_eq!(s.stories.len(), 3);
        assert!(!s.story("b").unwrap().current);
        assert_eq!(s.story("c").unwrap().rank, 0);
        // gone and old: dropped, with its read mark, which stays a few days for a story
        // that's still to come
        s.read.insert("b".into(), now);
        s.read.insert("a".into(), now - 40 * 86400);
        s.stories.iter_mut().for_each(|x| x.seen = now - 40 * 86400);
        s.take(&f, "X", "", vec![fresh("c", now)], 30);
        assert_eq!(s.stories.len(), 1);
        assert!(!s.read.contains_key("a") && s.read.contains_key("b"));
    }

    #[test]
    fn what_a_private_session_read_is_forgotten() {
        let mut s = Store::default();
        s.set_read("before", true);
        s.set_read("in it", true);
        s.quiet.insert("in it".into());
        s.forget_quiet();
        assert!(s.is_read("before") && !s.is_read("in it") && s.quiet.is_empty());
    }

    #[test]
    fn a_first_look_keeps_only_recent_news_new() {
        let now = crate::fmt::now();
        let mut s = Store::default();
        let f = s.add_feed("https://y.example/rss", "Y", "");
        let items: Vec<Fresh> = (0..40).map(|i| fresh(&format!("s{i}"), now - i * 3600)).chain([fresh("old", now - 30 * 86400)]).collect();
        s.take(&f, "Y", "", items, 90);
        assert_eq!(s.unread_in(&f), 30);
        assert!(s.is_read("old"));
    }

    #[test]
    fn removing_a_feed_takes_its_stories() {
        let mut s = Store::default();
        let f = s.add_feed("https://z.example/rss", "Z", "");
        s.take(&f, "Z", "", vec![fresh("z1", 1)], 30);
        s.set_read("z1", true);
        s.remove_feed(&f);
        assert!(s.stories.is_empty() && s.read.is_empty() && s.feeds.is_empty());
    }
}

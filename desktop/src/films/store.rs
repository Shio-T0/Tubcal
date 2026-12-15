//! What the Films room keeps on this computer, in two files in the app's state
//! folder:
//! - `films.json`: what you've watched and when (the diary), how far you got
//!   into each film, the films found in your folders, and the room's choices.
//!   It names films, so it stays here: nothing of it goes to the server.
//! - `tmdb.json`: your TMDB key and session, readable by you alone (0600).
//!
//! Both sit behind one lock: the folder scan and the player's places are
//! written off the interface thread too.

use crate::local::state_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// A film's place: where you stopped, of how long, and when.
#[derive(Serialize, Deserialize, Clone, Copy, Default, Debug)]
pub struct Place {
    pub pos: f64,
    pub dur: f64,
    pub at: i64,
}

/// What's remembered of a film you've touched, so the diary and the lists
/// can be drawn without asking TMDB.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Brief {
    pub title: String,
    #[serde(default)]
    pub year: String,
    #[serde(default)]
    pub poster: String,
    #[serde(default)]
    pub still: String,
    #[serde(default)]
    pub runtime: i64,
    #[serde(default)]
    pub director: String,
    #[serde(default)]
    pub genres: Vec<String>,
}

/// A film file in one of your folders.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Local {
    pub path: String,
    pub size: u64,
    pub mtime: i64,
    /// What its name says.
    pub title: String,
    #[serde(default)]
    pub year: i32,
    /// The film it is on TMDB (0: not found, or not asked yet).
    #[serde(default)]
    pub id: i64,
    /// TMDB was asked and found nothing.
    #[serde(default)]
    pub unknown: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Data {
    /// Film id → each time you finished it (unix seconds).
    #[serde(default)]
    pub watched: HashMap<i64, Vec<i64>>,
    #[serde(default)]
    pub places: HashMap<i64, Place>,
    #[serde(default)]
    pub briefs: HashMap<i64, Brief>,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub files: Vec<Local>,
    /// Look on the Internet Archive for films free to watch.
    #[serde(default = "yes")]
    pub archive: bool,
    /// A film you've watched comes off your TMDB watchlist.
    #[serde(default = "yes")]
    pub off_watchlist: bool,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub language: String,
    /// The room's own choices: shelf, sort, view…
    #[serde(default)]
    pub view: HashMap<String, String>,
}

fn yes() -> bool {
    true
}

impl Default for Data {
    fn default() -> Self {
        Data {
            watched: HashMap::new(),
            places: HashMap::new(),
            briefs: HashMap::new(),
            folders: Vec::new(),
            files: Vec::new(),
            archive: true,
            off_watchlist: true,
            region: String::new(),
            language: String::new(),
            view: HashMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Account {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub account: i64,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub avatar: String,
}

struct Both {
    data: Data,
    account: Account,
}

static S: Mutex<Option<Both>> = Mutex::new(None);

fn data_path() -> PathBuf {
    state_dir().join("films.json")
}

fn account_path() -> PathBuf {
    state_dir().join("tmdb.json")
}

fn lock() -> MutexGuard<'static, Option<Both>> {
    let mut g = S.lock().unwrap();
    if g.is_none() {
        let data = std::fs::read(data_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut account: Account = std::fs::read(account_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // a token handed over in a plain file (`tmdb-token`) is taken in once
        if account.token.is_empty() {
            let handed = state_dir().join("tmdb-token");
            if let Ok(t) = std::fs::read_to_string(&handed) {
                let t = t.trim().to_string();
                if !t.is_empty() {
                    account.token = t;
                    write_private(&account_path(), &serde_json::to_vec_pretty(&account).unwrap_or_default());
                    let _ = std::fs::remove_file(&handed);
                }
            }
        }
        *g = Some(Both { data, account });
    }
    g
}

fn write_private(path: &PathBuf, bytes: &[u8]) {
    let dir = state_dir();
    let _ = std::fs::create_dir_all(&dir);
    let tmp = path.with_extension("json.tmp");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(&tmp);
        let ok = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).and_then(|mut f| f.write_all(bytes)).is_ok();
        if ok {
            let _ = std::fs::rename(&tmp, path);
        }
    }
    #[cfg(not(unix))]
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn save_data(d: &Data) {
    write_private(&data_path(), &serde_json::to_vec_pretty(d).unwrap_or_default());
}

/// Read, and perhaps change, what's kept; a change is written at once.
pub fn read<R>(f: impl FnOnce(&Data) -> R) -> R {
    let g = lock();
    f(&g.as_ref().unwrap().data)
}

pub fn change<R>(f: impl FnOnce(&mut Data) -> R) -> R {
    let mut g = lock();
    let both = g.as_mut().unwrap();
    let r = f(&mut both.data);
    save_data(&both.data);
    r
}

pub fn account() -> Account {
    lock().as_ref().unwrap().account.clone()
}

pub fn set_account(f: impl FnOnce(&mut Account)) {
    let mut g = lock();
    let both = g.as_mut().unwrap();
    f(&mut both.account);
    write_private(&account_path(), &serde_json::to_vec_pretty(&both.account).unwrap_or_default());
}

// ── what you've watched ─────────────────────────────────────────────────────

pub fn times_watched(id: i64) -> Vec<i64> {
    read(|d| d.watched.get(&id).cloned().unwrap_or_default())
}

pub fn watched(id: i64) -> bool {
    read(|d| d.watched.get(&id).is_some_and(|v| !v.is_empty()))
}

/// Marked watched at or after `since`.
pub fn watched_since(id: i64, since: i64) -> bool {
    read(|d| d.watched.get(&id).is_some_and(|v| v.iter().any(|t| *t >= since)))
}

/// Watched at `at`. A second mark within six hours of the last is the same
/// sitting, not another.
pub fn mark_watched(id: i64, at: i64) -> bool {
    change(|d| {
        let v = d.watched.entry(id).or_default();
        if v.last().is_some_and(|last| (at - last).abs() < 6 * 3600) {
            return false;
        }
        v.push(at);
        v.sort_unstable();
        true
    })
}

/// Take back the last mark (or every mark).
pub fn unmark_watched(id: i64, all: bool) {
    change(|d| {
        if all {
            d.watched.remove(&id);
        } else if let Some(v) = d.watched.get_mut(&id) {
            v.pop();
            if v.is_empty() {
                d.watched.remove(&id);
            }
        }
    });
}

pub fn place(id: i64) -> Option<Place> {
    read(|d| d.places.get(&id).copied())
}

pub fn brief(id: i64) -> Option<Brief> {
    read(|d| d.briefs.get(&id).cloned())
}

pub fn remember(id: i64, b: Brief) {
    if id <= 0 || b.title.is_empty() {
        return;
    }
    let same = read(|d| {
        d.briefs.get(&id).is_some_and(|o| o.title == b.title && o.poster == b.poster && o.runtime == b.runtime && o.director == b.director)
    });
    if !same {
        change(|d| {
            let e = d.briefs.entry(id).or_default();
            e.title = b.title;
            if !b.year.is_empty() {
                e.year = b.year;
            }
            if !b.poster.is_empty() {
                e.poster = b.poster;
            }
            if !b.still.is_empty() {
                e.still = b.still;
            }
            if b.runtime > 0 {
                e.runtime = b.runtime;
            }
            if !b.director.is_empty() {
                e.director = b.director;
            }
            if !b.genres.is_empty() {
                e.genres = b.genres;
            }
        });
    }
}

pub fn view(key: &str) -> String {
    read(|d| d.view.get(key).cloned().unwrap_or_default())
}

pub fn set_view(key: &str, value: &str) {
    change(|d| {
        d.view.insert(key.to_string(), value.to_string());
    });
}

//! What the Films room keeps on this computer, in `films.json` in the app's
//! state folder: what you've watched and when (the diary), how far you got
//! into each film, your watchlist, ratings and favourites, the films found in
//! your folders, and the room's choices. It names films, so it stays here:
//! nothing of it goes to the server. It's written readable by you alone.
//!
//! Positive ids are Wikidata items, negative ids are IMDb titles. The old
//! TMDB format used different numbers. Keep its folders and choices.
//!
//! It sits behind one lock: the folder scan and the player's places are
//! written off the interface thread too.

use crate::backend::movie;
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
/// can be drawn without asking Wikipedia.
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
    /// Its article on English Wikipedia.
    #[serde(default)]
    pub wiki: String,
}

/// A film on one of your lists, and when it went on.
#[derive(Serialize, Deserialize, Clone, Copy, Default, Debug)]
pub struct Mark {
    pub id: i64,
    pub at: i64,
    /// A rating, out of ten.
    #[serde(default)]
    pub value: f64,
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
    /// The film it is (0: not found, or not asked yet).
    #[serde(default)]
    pub id: i64,
    /// Wikipedia was asked and found nothing.
    #[serde(default)]
    pub unknown: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Data {
    /// "wikidata": positive ids are Wikidata items, not the old TMDB numbers.
    #[serde(default)]
    pub ids: String,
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
    #[serde(default)]
    pub disable_p2p: bool,
    /// A film you've watched comes off your watchlist.
    #[serde(default = "yes")]
    pub off_watchlist: bool,
    /// Your lists, the newest first.
    #[serde(default)]
    pub watchlist: Vec<Mark>,
    #[serde(default)]
    pub favourites: Vec<Mark>,
    #[serde(default)]
    pub ratings: Vec<Mark>,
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
            ids: "wikidata".into(),
            watched: HashMap::new(),
            places: HashMap::new(),
            briefs: HashMap::new(),
            folders: Vec::new(),
            files: Vec::new(),
            archive: true,
            disable_p2p: false,
            off_watchlist: true,
            watchlist: Vec::new(),
            favourites: Vec::new(),
            ratings: Vec::new(),
            region: String::new(),
            language: String::new(),
            view: HashMap::new(),
        }
    }
}

impl Data {
    /// What's newly known of a film, over what was.
    pub fn know(&mut self, id: i64, b: Brief) {
        let e = self.briefs.entry(id).or_default();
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
        if !b.wiki.is_empty() {
            e.wiki = b.wiki;
        }
    }
}

static S: Mutex<Option<Data>> = Mutex::new(None);

fn data_path() -> PathBuf {
    state_dir().join("films.json")
}

fn lock() -> MutexGuard<'static, Option<Data>> {
    let mut g = S.lock().unwrap();
    if g.is_none() {
        let mut data: Data = std::fs::read(data_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if data.ids != "wikidata" {
            // TMDB's numbers: what they name can't be carried over
            data.ids = "wikidata".into();
            data.watched.clear();
            data.places.clear();
            data.briefs.clear();
            for f in &mut data.files {
                f.id = 0;
                f.unknown = false;
            }
            let _ = save_data(&data);
        }
        *g = Some(data);
    }
    g
}

fn save_data(d: &Data) -> std::io::Result<()> {
    crate::local::write_private(&data_path(), &serde_json::to_vec_pretty(d)?, false)
}

/// No streams from peers: you turned them off, or the P2P module isn't here.
pub fn p2p_disabled() -> bool {
    movie::peers().is_none() || p2p_turned_off()
}

pub fn p2p_turned_off() -> bool {
    read(|d| d.disable_p2p)
}

pub(super) fn set_p2p_disabled(disabled: bool) -> std::io::Result<()> {
    let mut g = lock();
    let data = g.as_mut().unwrap();
    data.disable_p2p = disabled;
    save_data(data)
}

/// Read, and perhaps change, what's kept; a change is written at once.
pub fn read<R>(f: impl FnOnce(&Data) -> R) -> R {
    let g = lock();
    f(g.as_ref().unwrap())
}

pub fn change<R>(f: impl FnOnce(&mut Data) -> R) -> R {
    let mut g = lock();
    let d = g.as_mut().unwrap();
    let r = f(d);
    let _ = save_data(d);
    r
}

// ── your lists ──────────────────────────────────────────────────────────────

pub fn listed(id: i64) -> bool {
    read(|d| d.watchlist.iter().any(|m| m.id == id))
}

pub fn favourite(id: i64) -> bool {
    read(|d| d.favourites.iter().any(|m| m.id == id))
}

pub fn rating(id: i64) -> f64 {
    read(|d| d.ratings.iter().find(|m| m.id == id).map(|m| m.value).unwrap_or(0.0))
}

/// On or off a list (`list`: watchlist | favourites).
pub fn set_listed(list: &str, id: i64, on: bool, at: i64) {
    change(|d| {
        let l = if list == "favourites" { &mut d.favourites } else { &mut d.watchlist };
        l.retain(|m| m.id != id);
        if on {
            l.insert(0, Mark { id, at, value: 0.0 });
        }
    });
}

/// Your rating, out of ten (0 takes it off).
pub fn rate(id: i64, value: f64, at: i64) {
    change(|d| {
        d.ratings.retain(|m| m.id != id);
        if value > 0.0 {
            d.ratings.insert(0, Mark { id, at, value });
        }
    });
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
    if id == 0 || b.title.is_empty() {
        return;
    }
    let same = read(|d| {
        d.briefs.get(&id).is_some_and(|o| {
            o.title == b.title
                && (b.poster.is_empty() || o.poster == b.poster)
                && (b.still.is_empty() || o.still == b.still)
                && (b.genres.is_empty() || o.genres == b.genres)
                && (b.runtime == 0 || o.runtime == b.runtime)
                && (b.director.is_empty() || o.director == b.director)
                && (b.year.is_empty() || o.year == b.year)
                && (b.wiki.is_empty() || o.wiki == b.wiki)
        })
    });
    if !same {
        change(|d| d.know(id, b));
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

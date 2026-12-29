//! What the room keeps on this computer, in `films.json` in the app's state
//! folder: what you've watched and when, how far you got into each film and
//! episode, your list, ratings and favourites, the files found in your folders,
//! your add-ons, and the room's choices. It names what you watch, so nothing of
//! it goes to a server. It's written readable by you alone.
//!
//! A title is known by its key, "movie:tt0047478" or "series:tt0944947"
//! (`meta::key`). What plays is a film's key, or for an episode the series' key,
//! a space and the episode's id: no id has a space in it (`meta::fit`).
//!
//! Until 1.20 it held films only, by number: Wikidata's, or IMDb's below zero.
//! `renew` turns those into keys. "movie:Q163038" is a film whose IMDb number
//! isn't known yet; `settle` puts it right once Wikidata has been asked.
//!
//! It sits behind one lock: the folder scan and the player's places are
//! written off the interface thread too.

use crate::backend::movie;
use crate::local::state_dir;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// Where you stopped, of how long, and when.
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Place {
    pub pos: f64,
    pub dur: f64,
    pub at: i64,
    /// An episode's words, "S1 E2 · The Kingsroad", to show it without asking.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// What's remembered of a title you've touched, so your lists can be drawn
/// without asking an add-on.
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

/// A title on one of your lists, and when it went on.
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Mark {
    pub key: String,
    pub at: i64,
    /// A rating, out of ten.
    #[serde(default)]
    pub value: f64,
}

/// A video file in one of your folders.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Local {
    pub path: String,
    pub size: u64,
    pub mtime: i64,
    /// What its name says.
    pub title: String,
    #[serde(default)]
    pub year: i32,
    /// "S01E02" in its name; both 0 for a film.
    #[serde(default)]
    pub season: i64,
    #[serde(default)]
    pub episode: i64,
    /// What it is, as what plays is known ("": not found, or not asked yet).
    #[serde(default)]
    pub plays: String,
    /// It was looked for and isn't known.
    #[serde(default)]
    pub unknown: bool,
}

/// A Stremio add-on you've added. Its link can hold a sign-in, so it's never
/// shown, logged or sent to the phone.
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Addon {
    pub url: String,
    /// What it calls itself ("" until it's been asked).
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub off: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Data {
    /// "keys": what `renew` makes of the older kinds of file.
    #[serde(default)]
    pub ids: String,
    /// What plays → each time you finished it (unix seconds).
    #[serde(default)]
    pub watched: HashMap<String, Vec<i64>>,
    #[serde(default)]
    pub places: HashMap<String, Place>,
    /// By title.
    #[serde(default)]
    pub briefs: HashMap<String, Brief>,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub files: Vec<Local>,
    /// Look on the Internet Archive for films free to watch.
    #[serde(default = "yes")]
    pub archive: bool,
    #[serde(default)]
    pub disable_p2p: bool,
    /// Your Stremio add-ons, in the order they're asked and shown. None: the ones
    /// that come with Tubcal haven't been put in yet (`addons::all`).
    #[serde(default)]
    pub addons: Option<Vec<Addon>>,
    /// The next episode starts by itself.
    #[serde(default = "yes")]
    pub follow_on: bool,
    /// A film you've watched comes off your list.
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
            ids: NOW.into(),
            watched: HashMap::new(),
            places: HashMap::new(),
            briefs: HashMap::new(),
            folders: Vec::new(),
            files: Vec::new(),
            archive: true,
            disable_p2p: false,
            addons: None,
            follow_on: true,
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
    /// What's newly known of a title, over what was.
    pub fn know(&mut self, key: &str, b: Brief) {
        let e = self.briefs.entry(key.to_string()).or_default();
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
    }

    /// Films whose IMDb number is known now: old key → new key.
    fn settle(&mut self, found: &HashMap<String, String>) {
        for (old, new) in found {
            for list in [&mut self.watchlist, &mut self.favourites, &mut self.ratings] {
                // it may be there under both already
                let both = list.iter().any(|m| m.key == *new);
                list.retain(|m| m.key != *old || !both);
                list.iter_mut().filter(|m| m.key == *old).for_each(|m| m.key.clone_from(new));
            }
            if let Some(b) = self.briefs.remove(old) {
                self.briefs.entry(new.clone()).or_insert(b);
            }
            if let Some(p) = self.places.remove(old) {
                let e = self.places.entry(new.clone()).or_default();
                if e.at <= p.at {
                    *e = p;
                }
            }
            if let Some(times) = self.watched.remove(old) {
                let e = self.watched.entry(new.clone()).or_default();
                e.extend(times);
                e.sort_unstable();
                e.dedup();
            }
            self.files.iter_mut().filter(|f| f.plays == *old).for_each(|f| f.plays.clone_from(new));
        }
    }
}

const NOW: &str = "keys";

/// The key of a film an older file knew by number.
pub fn key_of_number(n: i64) -> Option<String> {
    match n {
        0 => None,
        n if n < 0 => Some(format!("movie:tt{:07}", n.unsigned_abs())),
        n => Some(format!("movie:Q{n}")),
    }
}

/// A file of an older version, as this one writes it. None: it's of this one.
fn renew(mut v: Value) -> Option<Value> {
    let ids = v.get("ids").and_then(Value::as_str).unwrap_or_default().to_string();
    if ids == NOW {
        return None;
    }
    let o = v.as_object_mut()?;
    let key = |v: &Value| v.as_i64().or_else(|| v.as_str()?.parse().ok()).and_then(key_of_number);
    for map in ["watched", "places", "briefs"] {
        let old = o.remove(map).unwrap_or_default();
        // before Wikidata they were TMDB's numbers, which name something else now
        let kept: serde_json::Map<String, Value> =
            if ids == "wikidata" { old.as_object().into_iter().flatten().filter_map(|(k, v)| Some((key(&json!(k))?, v.clone()))).collect() } else { Default::default() };
        o.insert(map.into(), Value::Object(kept));
    }
    for list in ["watchlist", "favourites", "ratings"] {
        let marks = o.get(list).and_then(Value::as_array).cloned().unwrap_or_default();
        let marks: Vec<Value> = marks.iter().filter_map(|m| Some(json!({ "key": key(&m["id"])?, "at": m["at"].as_i64().unwrap_or(0), "value": m["value"].as_f64().unwrap_or(0.0) }))).collect();
        o.insert(list.into(), json!(marks));
    }
    for f in o.get_mut("files").and_then(Value::as_array_mut).into_iter().flatten() {
        let plays = (ids == "wikidata").then(|| key(&f["id"])).flatten().unwrap_or_default();
        // what wasn't known may be an episode
        f["unknown"] = json!(false);
        f["plays"] = json!(plays);
    }
    // there was one add-on of Tubcal's own, and before there was a list one that took its place
    let mut own_off = o.remove("own_addon_off").is_some_and(|v| v == true);
    let mut addons = o.remove("addons").and_then(|a| a.as_array().cloned()).unwrap_or_default();
    let one = o.get_mut("view").and_then(Value::as_object_mut).and_then(|view| view.remove("stremio"));
    if let Some(url) = one.as_ref().and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty())
        && !addons.iter().any(|a| a["url"] == url)
    {
        addons.push(json!({ "url": url }));
        own_off = true;
    }
    let mut all: Vec<Value> = super::addons::OWN.iter().map(|(url, name)| json!({ "url": url, "name": name, "off": own_off && *url == super::addons::PUBLIC_DOMAIN })).collect();
    all.extend(addons.into_iter().filter(|a| !super::addons::OWN.iter().any(|(url, _)| a["url"] == *url)));
    o.insert("addons".into(), json!(all));
    o.insert("ids".into(), json!(NOW));
    Some(v)
}

static S: Mutex<Option<Data>> = Mutex::new(None);

fn data_path() -> PathBuf {
    state_dir().join("films.json")
}

/// What an older version wrote, or what can't be read, stays beside it.
fn set_aside(bytes: &[u8]) {
    let _ = crate::local::write_private(&state_dir().join("films-old.json"), bytes, false);
}

fn load() -> Data {
    let Ok(bytes) = std::fs::read(data_path()) else { return Data::default() };
    let read = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| match renew(v.clone()) {
        Some(new) => serde_json::from_value(new).ok().map(|d| (d, true)),
        None => serde_json::from_value(v).ok().map(|d| (d, false)),
    });
    match read {
        Some((d, false)) => d,
        Some((d, true)) => {
            set_aside(&bytes);
            let _ = save_data(&d);
            d
        }
        None => {
            set_aside(&bytes);
            Data::default()
        }
    }
}

fn lock() -> MutexGuard<'static, Option<Data>> {
    let mut g = S.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(load());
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

pub fn listed(key: &str) -> bool {
    read(|d| d.watchlist.iter().any(|m| m.key == key))
}

pub fn favourite(key: &str) -> bool {
    read(|d| d.favourites.iter().any(|m| m.key == key))
}

pub fn rating(key: &str) -> f64 {
    read(|d| d.ratings.iter().find(|m| m.key == key).map(|m| m.value).unwrap_or(0.0))
}

/// On or off a list (`list`: watchlist | favourites).
pub fn set_listed(list: &str, key: &str, on: bool, at: i64) {
    change(|d| {
        let l = if list == "favourites" { &mut d.favourites } else { &mut d.watchlist };
        l.retain(|m| m.key != key);
        if on {
            l.insert(0, Mark { key: key.into(), at, value: 0.0 });
        }
    });
}

/// Your rating, out of ten (0 takes it off).
pub fn rate(key: &str, value: f64, at: i64) {
    change(|d| {
        d.ratings.retain(|m| m.key != key);
        if value > 0.0 {
            d.ratings.insert(0, Mark { key: key.into(), at, value });
        }
    });
}

// ── what you've watched ─────────────────────────────────────────────────────

/// How an episode is known: its series, and its own id.
pub fn episode_key(series: &str, id: &str) -> String {
    format!("{series} {id}")
}

/// The title something that plays belongs to.
pub fn title_of(plays: &str) -> &str {
    plays.split_once(' ').map_or(plays, |x| x.0)
}

pub fn times_watched(plays: &str) -> Vec<i64> {
    read(|d| d.watched.get(plays).cloned().unwrap_or_default())
}

pub fn watched(plays: &str) -> bool {
    read(|d| d.watched.get(plays).is_some_and(|v| !v.is_empty()))
}

/// Watched at `at`. A second mark within six hours of the last is the same
/// sitting, not another.
pub fn mark_watched(plays: &str, at: i64) -> bool {
    change(|d| {
        let v = d.watched.entry(plays.to_string()).or_default();
        if v.last().is_some_and(|last| (at - last).abs() < 6 * 3600) {
            return false;
        }
        v.push(at);
        v.sort_unstable();
        true
    })
}

/// Take back the last mark (or every mark).
pub fn unmark_watched(plays: &str, all: bool) {
    change(|d| {
        if all {
            d.watched.remove(plays);
        } else if let Some(v) = d.watched.get_mut(plays) {
            v.pop();
            if v.is_empty() {
                d.watched.remove(plays);
            }
        }
    });
}

pub fn place(plays: &str) -> Option<Place> {
    read(|d| d.places.get(plays).cloned())
}

pub fn brief(key: &str) -> Option<Brief> {
    read(|d| d.briefs.get(key).cloned())
}

pub fn remember(key: &str, b: Brief) {
    if key.is_empty() || b.title.is_empty() {
        return;
    }
    let same = read(|d| {
        d.briefs.get(key).is_some_and(|o| {
            o.title == b.title
                && (b.poster.is_empty() || o.poster == b.poster)
                && (b.still.is_empty() || o.still == b.still)
                && (b.genres.is_empty() || o.genres == b.genres)
                && (b.runtime == 0 || o.runtime == b.runtime)
                && (b.director.is_empty() || o.director == b.director)
                && (b.year.is_empty() || o.year == b.year)
        })
    });
    if !same {
        change(|d| d.know(key, b));
    }
}

/// Films from an older version that wait for their IMDb number, as Wikidata's.
pub fn unsettled() -> Vec<String> {
    read(|d| {
        let keys = d.watched.keys().chain(d.places.keys()).chain(d.briefs.keys()).chain([&d.watchlist, &d.favourites, &d.ratings].into_iter().flatten().map(|m| &m.key)).chain(d.files.iter().map(|f| &f.plays));
        let mut all: Vec<String> = keys.filter_map(|k| k.strip_prefix("movie:Q")).map(|n| format!("Q{n}")).collect();
        all.sort_unstable();
        all.dedup();
        all
    })
}

/// Their numbers, as far as they were found: "Q163038" → "tt0047478".
pub fn settle(found: &HashMap<String, String>) {
    let found: HashMap<String, String> = found.iter().filter(|(_, tt)| super::meta::imdb(tt).is_some()).map(|(q, tt)| (format!("movie:{q}"), format!("movie:{tt}"))).collect();
    if !found.is_empty() {
        change(|d| d.settle(&found));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn renewed(v: Value) -> Data {
        serde_json::from_value(renew(v).unwrap()).unwrap()
    }

    #[test]
    fn what_an_older_version_kept_is_all_there_under_its_new_name() {
        let d = renewed(json!({
            "ids": "wikidata", "watched": { "-47478": [100, 200] }, "places": { "13417189": { "pos": 60.0, "dur": 600.0, "at": 5 } },
            "briefs": { "13417189": { "title": "A film", "year": "1950", "wiki": "A film" } },
            "watchlist": [{ "id": 13417189, "at": 7 }, { "id": 0, "at": 8 }], "ratings": [{ "id": -47478, "at": 9, "value": 8.0 }],
            "files": [{ "path": "/f/a.mkv", "size": 1, "mtime": 2, "title": "a", "id": -47478, "unknown": false }, { "path": "/f/b.mkv", "size": 1, "mtime": 2, "title": "b", "unknown": true }],
            "disable_p2p": true, "own_addon_off": true, "addons": [{ "url": "https://example.org/key/manifest.json", "name": "Mine" }], "view": { "shelf": "diary" },
        }));
        assert_eq!(d.watched["movie:tt0047478"], [100, 200]);
        assert_eq!((d.places["movie:Q13417189"].pos, d.briefs["movie:Q13417189"].title.as_str()), (60.0, "A film"));
        assert_eq!(d.watchlist, [Mark { key: "movie:Q13417189".into(), at: 7, value: 0.0 }]);
        assert_eq!(d.ratings[0].value, 8.0);
        assert_eq!((d.files[0].plays.as_str(), d.files[1].plays.as_str(), d.files[1].unknown), ("movie:tt0047478", "", false));
        assert!(d.disable_p2p && d.archive && d.follow_on && d.view["shelf"] == "diary");
        let addons = d.addons.clone().unwrap();
        assert_eq!(addons.len(), crate::films::addons::OWN.len() + 1);
        assert!(addons.iter().find(|a| a.url == crate::films::addons::PUBLIC_DOMAIN).unwrap().off && addons.last().unwrap().name == "Mine");
        // once is enough, and what's written then is read back as it was
        let again = serde_json::to_value(&d).unwrap();
        assert!(renew(again.clone()).is_none());
        assert_eq!(serde_json::from_value::<Data>(again).unwrap().watchlist, d.watchlist);
    }

    #[test]
    fn the_oldest_files_lose_their_numbers_and_keep_the_rest() {
        let d = renewed(json!({ "watched": { "603": [1] }, "folders": ["/films"], "files": [{ "path": "/films/a.mkv", "size": 1, "mtime": 2, "title": "a", "id": 603 }], "view": { "stremio": " https://example.org/manifest.json " } }));
        assert!(d.watched.is_empty() && d.files[0].plays.is_empty() && d.folders == ["/films"]);
        let addons = d.addons.unwrap();
        assert_eq!(addons.last().unwrap().url, "https://example.org/manifest.json");
        assert!(!d.view.contains_key("stremio"));
    }

    #[test]
    fn a_film_that_gets_its_number_is_one_film() {
        let mut d = Data::default();
        let (old, new) = ("movie:Q1".to_string(), "movie:tt0000001".to_string());
        d.watchlist = vec![Mark { key: old.clone(), at: 1, value: 0.0 }, Mark { key: "movie:Q2".into(), at: 1, value: 0.0 }];
        d.ratings = vec![Mark { key: new.clone(), at: 2, value: 7.0 }, Mark { key: old.clone(), at: 1, value: 5.0 }];
        d.know(&old, Brief { title: "One".into(), ..Default::default() });
        d.watched = HashMap::from([(old.clone(), vec![5, 9]), (new.clone(), vec![7, 9])]);
        d.places = HashMap::from([(old.clone(), Place { pos: 1.0, dur: 9.0, at: 4, ..Default::default() }), (new.clone(), Place { pos: 2.0, dur: 9.0, at: 8, ..Default::default() })]);
        d.settle(&HashMap::from([(old.clone(), new.clone())]));
        assert_eq!(d.watchlist.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), [new.as_str(), "movie:Q2"]);
        assert_eq!(d.ratings, [Mark { key: new.clone(), at: 2, value: 7.0 }]);
        assert_eq!((d.watched[&new].as_slice(), d.places[&new].pos, d.briefs[&new].title.as_str()), (&[5, 7, 9][..], 2.0, "One"));
        assert!(!d.watched.contains_key(&old) && !d.places.contains_key(&old) && !d.briefs.contains_key(&old));
    }

    #[test]
    fn an_episode_belongs_to_its_series() {
        let e = episode_key("series:tt0944947", "tt0944947:1:2");
        assert_eq!(title_of(&e), "series:tt0944947");
        assert_eq!(title_of("movie:tt0047478"), "movie:tt0047478");
    }
}

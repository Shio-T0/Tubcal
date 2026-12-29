//! What the room's pages are made of, before anything is drawn: the computer and
//! the phone lay out the same titles, lists and days from it.

use super::meta::{self, Episode, Kind, Title};
use super::store::{self, Brief, Data, Place};
use super::{addons, shape};
use crate::api::Get;
use crate::fmt;
use chrono::{Datelike, Local, TimeZone};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Past this, your place is let go: you finished it.
pub const FINISHED_AT: f64 = 0.95;
/// Past this share of it, it counts as watched.
pub const WATCHED_AT: f64 = 0.8;

pub fn this_year() -> i32 {
    Local::now().year()
}

/// The picture a title shows wide: a still of it, or its poster set on a blur of
/// itself (`images` makes that from the address).
pub fn wide(still: &str, poster: &str) -> String {
    match (still, poster) {
        ("", "") => String::new(),
        ("", p) => format!("wide:{p}"),
        (s, _) => s.to_string(),
    }
}

pub fn brief_of(t: &Title) -> Brief {
    Brief { title: t.name.clone(), year: t.year.clone(), poster: t.poster.clone(), still: t.still.clone(), runtime: t.minutes, director: shape::names(&t.directors), genres: t.genres.clone(), ..Default::default() }
}

/// A title as far as it's known here: its page if it was ever read, else the few
/// words kept with your lists.
pub fn known(key: &str) -> Option<Title> {
    addons::known(key).or_else(|| {
        let (kind, id) = meta::parts(key)?;
        let b = store::brief(key)?;
        Some(Title { kind, id: id.into(), name: b.title, year: b.year, poster: b.poster, still: b.still, minutes: b.runtime, genres: b.genres, ..Default::default() })
    })
}

// ── where you are ───────────────────────────────────────────────────────────

/// Where to start: where you stopped, unless that was the very start or the end.
pub fn start_at(plays: &str) -> f64 {
    match store::place(plays) {
        Some(p) if unfinished(&p) => (p.pos - 2.0).max(0.0),
        _ => 0.0,
    }
}

fn unfinished(p: &Place) -> bool {
    p.dur > 0.0 && p.pos > 30.0 && p.pos / p.dur < FINISHED_AT
}

/// What the player says of your place, written down. True: it counts as watched
/// from now on.
pub fn progress(plays: &str, pos: f64, dur: f64, label: &str, now: i64) -> bool {
    if dur <= 0.0 || plays.is_empty() {
        return false;
    }
    let share = pos / dur;
    store::change(|d| {
        if share >= FINISHED_AT {
            d.places.remove(plays);
        } else if pos > 30.0 {
            d.places.insert(plays.into(), Place { pos, dur, at: now, label: label.into() });
        }
    });
    share >= WATCHED_AT && store::mark_watched(plays, now)
}

/// The episode a series goes on with: the one you're in, else the one after the
/// last you've seen. `None`: you've seen all there is.
pub fn up_next<'a>(d: &Data, series: &str, episodes: &'a [Episode], now: i64) -> Option<&'a Episode> {
    let plays = |id: &str| store::episode_key(series, id);
    let seen = |id: &str| d.watched.get(&plays(id)).and_then(|t| t.last()).copied();
    let started = episodes.iter().filter_map(|e| d.places.get(&plays(&e.id)).filter(|p| unfinished(p)).map(|p| (p.at, e))).max_by_key(|x| x.0);
    let finished = episodes.iter().filter_map(|e| seen(&e.id)).max().unwrap_or(0);
    match started {
        Some((at, e)) if at >= finished => Some(e),
        _ => meta::next(episodes, &|id| seen(id).is_some(), now),
    }
}

/// Something to go on with.
#[derive(Clone, Debug, PartialEq)]
pub struct Going {
    pub key: String,
    pub plays: String,
    /// "S1 E2, Traces to Nowhere"; "" for a film.
    pub label: String,
    /// How far in, 0 to 1. 0: an episode you haven't started.
    pub share: f64,
    /// Seconds left; 0 when it hasn't been started.
    pub left: f64,
    pub at: i64,
}

pub fn episode_words(e: &Episode) -> String {
    let place = meta::place(e);
    if e.name.is_empty() { place } else { format!("{place}, {}", e.name) }
}

/// Films you're in the middle of and the next episode of what you're watching,
/// the last touched first. Read from what's kept: nobody is asked.
pub fn going(now: i64) -> Vec<Going> {
    let (watched, places) = store::read(|d| (d.watched.clone(), d.places.clone()));
    let d = Data { watched, places, ..Default::default() };
    let open: Vec<(&String, &Place)> = d.places.iter().filter(|x| unfinished(x.1)).collect();
    let begun = |plays: &str, label: String, p: &Place| Going { key: store::title_of(plays).into(), plays: plays.into(), label, share: p.pos / p.dur, left: p.dur - p.pos, at: p.at };
    let mut out: Vec<Going> = open.iter().filter(|(k, _)| !k.contains(' ')).map(|(k, p)| begun(k, String::new(), p)).collect();
    // each series once, by when it was last touched
    let mut series: HashMap<&str, i64> = HashMap::new();
    let marks = d.watched.iter().map(|(k, t)| (k, t.last().copied().unwrap_or(0)));
    for (plays, at) in open.iter().map(|(k, p)| (*k, p.at)).chain(marks).filter(|x| x.0.contains(' ')) {
        let last = series.entry(store::title_of(plays)).or_default();
        *last = at.max(*last);
    }
    for (key, at) in series {
        let one = match addons::known(key) {
            Some(t) => up_next(&d, key, &t.episodes, now).map(|e| {
                let plays = store::episode_key(key, &e.id);
                match d.places.get(&plays).filter(|p| unfinished(p)) {
                    Some(p) => begun(&plays, episode_words(e), p),
                    None => Going { key: key.into(), plays, label: episode_words(e), share: 0.0, left: 0.0, at },
                }
            }),
            // its page isn't kept any more, but the place you're in is
            None => open.iter().filter(|(k, _)| k.contains(' ') && store::title_of(k) == key).max_by_key(|x| x.1.at).map(|(k, p)| begun(k, p.label.clone(), p)),
        };
        out.extend(one.map(|g| Going { at, ..g }));
    }
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.key.cmp(&b.key)));
    out
}

/// A film you've seen, or a series with nothing left to see.
pub fn seen(key: &str) -> bool {
    if !key.starts_with("series:") {
        return store::watched(key);
    }
    let begun = store::read(|d| d.watched.keys().any(|k| store::title_of(k) == key && k != key));
    begun && known(key).is_some_and(|t| store::read(|d| up_next(d, key, &t.episodes, fmt::now()).is_none()))
}

/// How far in you are, 0 to 1.
pub fn share_of(plays: &str) -> f64 {
    store::place(plays).filter(|p| p.dur > 0.0 && p.pos / p.dur < FINISHED_AT).map_or(0.0, |p| (p.pos / p.dur).clamp(0.0, 1.0))
}

/// Seconds left of what you've begun; 0 when you haven't.
pub fn left_of(plays: &str) -> f64 {
    store::place(plays).filter(unfinished).map_or(0.0, |p| p.dur - p.pos)
}

/// What "Play" plays.
pub fn play_next(t: &Title) -> String {
    let key = t.key();
    if t.kind == Kind::Movie {
        return key;
    }
    let now = fmt::now();
    let next = store::read(|d| up_next(d, &key, &t.episodes, now).map(|e| e.id.clone()));
    // all seen: from the start again
    let first = || t.episodes.iter().find(|e| e.season > 0 && meta::out(e, now)).map(|e| e.id.clone());
    next.or_else(first).map(|id| store::episode_key(&key, &id)).unwrap_or_default()
}

/// "1h 42m, ends at 22:41", or what's left of it and when that ends.
pub fn when_words(t: &Title, left: f64, now: i64) -> String {
    if left > 0.0 { format!("{}, ends at {}", fmt::left(left), shape::ends_at(left / 60.0, now)) } else { super::ways::length_words(t.minutes, now) }
}

/// What the band beside its picture says: the year, the length, the score.
pub fn band(t: &Title) -> Vec<String> {
    let (first, last) = t.year.split_once(['–', '-']).unwrap_or((&t.year, ""));
    let mut out = vec![first.trim().to_string()];
    if t.kind == Kind::Series {
        if !last.trim().is_empty() && last.trim() != first.trim() {
            out.push(format!("to {}", last.trim()));
        }
        let seasons = t.seasons().into_iter().filter(|s| *s > 0).count();
        if seasons > 0 {
            out.push(fmt::plural_of(seasons, "season", "seasons"));
        }
    } else {
        out.push(shape::runtime(t.minutes));
    }
    if t.score > 0.0 {
        out.push(format!("IMDb {:.1}", t.score));
    }
    out.retain(|l| !l.is_empty());
    out
}

// ── your library ────────────────────────────────────────────────────────────

/// The shelves of your library, and what each is called.
pub const SHELVES: [(&str, &str); 6] = [("watchlist", "To watch"), ("watching", "Watching"), ("watched", "Watched"), ("favourites", "Favourites"), ("rated", "Rated"), ("files", "On this computer")];

/// A title on one of them, and when it got there.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub key: String,
    pub at: i64,
}

/// The keys on a shelf, the newest first. `kind`: only films, or only series.
pub fn shelf(which: &str, kind: Option<Kind>) -> Vec<Kept> {
    store::read(|d| shelf_of(d, which, kind))
}

fn shelf_of(d: &Data, which: &str, kind: Option<Kind>) -> Vec<Kept> {
    let marks = |l: &[store::Mark]| l.iter().map(|m| Kept { key: m.key.clone(), at: m.at }).collect::<Vec<_>>();
    // what was watched or begun, each title once
    let touched = |all: &mut dyn Iterator<Item = (&String, i64)>| {
        let mut last: HashMap<String, i64> = HashMap::new();
        for (plays, at) in all {
            let e = last.entry(store::title_of(plays).to_string()).or_default();
            *e = at.max(*e);
        }
        last.into_iter().map(|(key, at)| Kept { key, at }).collect::<Vec<_>>()
    };
    let mut out = match which {
        "watchlist" => marks(&d.watchlist),
        "favourites" => marks(&d.favourites),
        "rated" => marks(&d.ratings),
        // films you've finished; a series is among those you're watching
        "watched" => touched(&mut d.watched.iter().filter(|(k, t)| !k.contains(' ') && !t.is_empty()).map(|(k, t)| (k, *t.last().unwrap()))),
        "watching" => touched(&mut d.watched.iter().filter(|(k, _)| k.contains(' ')).map(|(k, t)| (k, t.last().copied().unwrap_or(0))).chain(d.places.iter().filter(|x| unfinished(x.1)).map(|(k, p)| (k, p.at)))),
        "files" => touched(&mut d.files.iter().filter(|f| !f.plays.is_empty()).map(|f| (&f.plays, f.mtime))),
        _ => Vec::new(),
    };
    out.retain(|k| meta::parts(&k.key).is_some_and(|(k, _)| kind.is_none_or(|want| want == k)));
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.key.cmp(&b.key)));
    out
}

// ── what's coming ───────────────────────────────────────────────────────────

/// An episode or a film with its day.
#[derive(Clone, Debug, PartialEq)]
pub struct Coming {
    pub key: String,
    pub plays: String,
    pub name: String,
    /// "S2 E1, Winter is here"; "" for a film.
    pub label: String,
    pub still: String,
    pub at: i64,
}

/// What you follow: on your list, a favourite, or a series you've begun.
pub fn followed() -> Vec<String> {
    let mut seen = HashSet::new();
    ["watchlist", "watching", "favourites"].into_iter().flat_map(|s| shelf(s, None)).map(|k| k.key).filter(|k| seen.insert(k.clone())).take(120).collect()
}

/// The episodes and films of these that come out between two moments, in order.
pub fn coming(titles: &[Title], from: i64, to: i64) -> Vec<Coming> {
    let (mut out, now) = (Vec::new(), fmt::now());
    for t in titles {
        let key = t.key();
        let still = wide(&t.still, &t.poster);
        if t.kind == Kind::Movie && (from..to).contains(&t.released) {
            out.push(Coming { plays: key.clone(), name: t.name.clone(), label: String::new(), still: still.clone(), at: t.released, key: key.clone() });
        }
        for e in t.episodes.iter().filter(|e| e.season > 0 && (from..to).contains(&e.released)) {
            // before it's out, an episode's address leads to no picture
            let still = if e.still.is_empty() || !meta::out(e, now) { still.clone() } else { e.still.clone() };
            out.push(Coming { key: key.clone(), plays: store::episode_key(&key, &e.id), name: t.name.clone(), label: episode_words(e), still, at: e.released });
        }
    }
    out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.plays.cmp(&b.plays)));
    out
}

/// "Today", "Tomorrow", "Yesterday", "Friday 2 January"; with its year when that
/// isn't plain.
pub fn day_words(at: i64, now: i64) -> String {
    let day = |t: i64| Local.timestamp_opt(t, 0).single().map(|d| d.date_naive());
    let (Some(d), Some(today)) = (day(at), day(now)) else { return String::new() };
    match (d - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        n if n.abs() < 200 => d.format("%A %-d %B").to_string(),
        _ => d.format("%A %-d %B %Y").to_string(),
    }
}

/// A day on its own, as a page writes it: "8 April 1990".
pub fn date_words(at: i64) -> String {
    // a day with no hour is UTC's midnight, and would be the day before in the west
    chrono::DateTime::from_timestamp(at, 0).filter(|_| at != 0).map(|d| d.format("%-d %B %Y").to_string()).unwrap_or_default()
}

// ── a title's page ──────────────────────────────────────────────────────────

/// A line of the page: what it is and its words. Names lead to a search.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fact {
    pub label: &'static str,
    pub values: Vec<String>,
    pub search: bool,
}

pub fn facts(t: &Title) -> Vec<Fact> {
    let one = |label, s: String| Fact { label, values: vec![s], search: false };
    let many = |one: &'static str, many: &'static str, v: &[String], most: usize| Fact { label: if v.len() == 1 { one } else { many }, values: v.iter().take(most).cloned().collect(), search: true };
    let all = [
        many("Director", "Directors", &t.directors, 4),
        many("Writer", "Writers", &t.writers, 4),
        Fact { label: "Cast", ..many("Cast", "Cast", &t.cast, 12) },
        Fact { search: false, ..many("Genre", "Genres", &t.genres, 6) },
        one("Released", if t.kind == Kind::Movie { date_words(t.released) } else { String::new() }),
        one("Country", t.country.clone()),
        one("Awards", t.awards.trim_end_matches('.').to_string()),
    ];
    all.into_iter().filter(|f| f.values.iter().any(|v| !v.is_empty())).collect()
}

/// Where to look for it on a streaming service: JustWatch's search, in your country.
pub fn justwatch(name: &str, region: &str) -> String {
    let country = match region.to_ascii_lowercase().as_str() {
        "gb" => "uk".to_string(),
        c => c.to_string(),
    };
    let q: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
    format!("https://www.justwatch.com/{country}/search?q={q}")
}

// ── Saved ───────────────────────────────────────────────────────────────────

/// Its name in Saved, the same on the phone and the computer.
pub fn saved_id(key: &str) -> String {
    match meta::parts(key) {
        Some((Kind::Movie, id)) if meta::imdb(id).is_some() => format!("imdb:film:{id}"),
        Some((Kind::Series, id)) if meta::imdb(id).is_some() => format!("imdb:series:{id}"),
        _ => format!("stremio:{key}"),
    }
}

/// Its page on the web, for a computer without the room.
fn web_page(key: &str) -> String {
    meta::parts(key).and_then(|(_, id)| meta::imdb(id)).map(|id| format!("https://www.imdb.com/title/{id}/")).unwrap_or_default()
}

pub fn saved_item(key: &str, b: &Brief) -> Value {
    let series = key.starts_with("series:");
    json!({
        "id": saved_id(key), "platform": "imdb", "title": b.title, "url": web_page(key), "thumbnail": b.poster, "source": if b.director.is_empty() { &b.year } else { &b.director }, "author": b.director,
        "extra": { "kind": if series { "series" } else { "film" }, "key": key, "year": b.year },
    })
}

/// The title a saved entry is about. One saved by an older version is known by
/// Wikidata's number, or TMDB's, which has to be looked up first (`free::of_tmdb`).
pub enum Saved {
    Key(String),
    Tmdb(i64),
}

pub fn of_saved(item: &Value) -> Option<Saved> {
    let id = item.s("id");
    let number = |prefix: &str| id.strip_prefix(prefix);
    let key = number("imdb:film:")
        .map(|i| meta::key(Kind::Movie, i))
        .or_else(|| number("imdb:series:").map(|i| meta::key(Kind::Series, i)))
        .or_else(|| number("stremio:").map(String::from))
        .or_else(|| number("wikidata:film:").filter(|q| shape::qid(q) > 0).map(|q| meta::key(Kind::Movie, q)));
    match key {
        Some(k) => meta::parts(&k).is_some().then_some(Saved::Key(k)),
        None => number("tmdb:movie:")?.parse().ok().map(Saved::Tmdb),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series() -> Title {
        let ep = |s: i64, n: i64, released: &str| json!({ "id": format!("tt0000009:{s}:{n}"), "season": s, "episode": n, "name": format!("Part {s}{n}"), "released": released });
        meta::title(
            &json!({ "id": "tt0000009", "type": "series", "name": "A show", "videos": [ep(1, 1, "2020-01-01"), ep(1, 2, "2020-01-08"), ep(2, 1, "2030-01-01"), ep(0, 1, "2020-05-05")] }),
            Kind::Series,
        )
        .unwrap()
    }

    #[test]
    fn a_series_goes_on_where_you_are() {
        let t = series();
        let key = t.key();
        let plays = |id: &str| store::episode_key(&key, id);
        let now = meta::when("2026-01-01");
        let mut d = Data::default();
        let next = |d: &Data| up_next(d, &key, &t.episodes, now).map(|e| e.id.clone());
        assert_eq!(next(&d).as_deref(), Some("tt0000009:1:1"));
        d.watched.insert(plays("tt0000009:1:1"), vec![100]);
        assert_eq!(next(&d).as_deref(), Some("tt0000009:1:2"));
        // watched again, and stopped halfway
        d.places.insert(plays("tt0000009:1:1"), Place { pos: 600.0, dur: 1800.0, at: 200, ..Default::default() });
        assert_eq!(next(&d).as_deref(), Some("tt0000009:1:1"));
        d.watched.insert(plays("tt0000009:1:2"), vec![300]);
        assert_eq!(next(&d), None, "the next season isn't out");
    }

    #[test]
    fn what_comes_out_when() {
        let (from, to) = (meta::when("2029-12-01"), meta::when("2030-02-01"));
        let all = coming(&[series()], from, to);
        assert_eq!(all.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["S2 E1, Part 21"]);
        assert!(coming(&[series()], to, to + 1).is_empty());
        let now = Local::now().timestamp();
        assert_eq!((day_words(now, now).as_str(), day_words(now + 86400, now).as_str()), ("Today", "Tomorrow"));
        assert_eq!(date_words(meta::when("1990-04-08")), "8 April 1990");
    }

    #[test]
    fn a_title_is_on_a_shelf_once() {
        let mut d = Data::default();
        d.watched = HashMap::from([("series:tt1 tt1:1:1".to_string(), vec![5]), ("series:tt1 tt1:1:2".into(), vec![9]), ("movie:tt2".into(), vec![7])]);
        d.places.insert("movie:tt3".into(), Place { pos: 100.0, dur: 1000.0, at: 8, ..Default::default() });
        let keys = |which, kind| shelf_of(&d, which, kind).into_iter().map(|k| k.key).collect::<Vec<_>>();
        assert_eq!(keys("watching", None), ["series:tt1", "movie:tt3"]);
        assert_eq!(keys("watching", Some(Kind::Movie)), ["movie:tt3"]);
        assert_eq!(keys("watched", None), ["movie:tt2"]);
    }

    #[test]
    fn a_saved_entry_leads_back_to_its_title() {
        for key in ["movie:tt0047478", "series:tt0098936", "series:kitsu:1", "movie:Q163038"] {
            let item = saved_item(key, &Brief { title: "x".into(), ..Default::default() });
            assert!(matches!(of_saved(&item), Some(Saved::Key(k)) if k == key), "{key}");
        }
        assert!(matches!(of_saved(&json!({ "id": "wikidata:film:Q163038" })), Some(Saved::Key(k)) if k == "movie:Q163038"));
        assert!(matches!(of_saved(&json!({ "id": "tmdb:movie:603" })), Some(Saved::Tmdb(603))));
        assert!(of_saved(&json!({ "id": "yt:abc" })).is_none());
    }

    #[test]
    fn a_page_says_what_is_known_and_nothing_else() {
        let t = Title { directors: vec!["Akira Kurosawa".into()], released: meta::when("1954-04-26"), ..Default::default() };
        let f = facts(&t);
        assert_eq!(f.iter().map(|f| (f.label, f.values[0].as_str(), f.search)).collect::<Vec<_>>(), [("Director", "Akira Kurosawa", true), ("Released", "26 April 1954", false)]);
    }

    #[test]
    fn the_band_says_what_matters_before_you_start() {
        let film = Title { kind: Kind::Movie, year: "1953".into(), minutes: 137, score: 8.1, ..Default::default() };
        assert_eq!(band(&film), ["1953", "2 h 17 min", "IMDb 8.1"]);
        let series = Title { kind: Kind::Series, year: "1990–1991".into(), ..Default::default() };
        assert_eq!(band(&series), ["1990", "to 1991"]);
        assert!(band(&Title::default()).is_empty());
    }
}

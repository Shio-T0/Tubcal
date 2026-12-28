//! Films on Android: the desktop room's catalogue (Wikidata, Wikipedia, the
//! Internet Archive), its lists and its diary, and the calls Kotlin makes to
//! them (rooms/films).
#![allow(dead_code)]

use tubcal_core::*;

#[path = "../../../../desktop/modules/films/src/films"]
mod films {
    pub mod gather;
    pub mod ia;
    pub mod library;
    pub mod lookup;
    pub mod movie_api;
    pub mod shape;
    pub mod share;
    pub mod store;
    pub mod wiki;

    pub fn known_or_brief(id: i64) -> shape::Film {
        crate::film(id)
    }
}

/// JSON, read by name (the desktop's `api.rs`).
mod api {
    pub use tubcal_core::backend::kit::*;
}

use bridge::{Answer, n, s, yes};
use chrono::{Datelike, Duration, Local, NaiveDate};
use films::shape::{Details, Facts, Film as F, Person};
use films::{gather, ia, library, lookup, movie_api, shape, share, store, wiki};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tubcal_core::backend::{Backend, MoviePlayback, movie};

phone!("tubcal/films/Lib", open, call);

/// What's been seen of films while Tubcal runs.
#[derive(Default)]
struct Data {
    known: HashMap<i64, F>,
    facts: HashMap<i64, Facts>,
    /// What plays here: a film's Archive item ("" = looked, none).
    archive: HashMap<i64, String>,
    details: HashMap<i64, Details>,
    streams: HashMap<i64, Vec<movie_api::Stream>>,
    free: Vec<F>,
    lately: Vec<F>,
    lately_here: bool,
    chart: Vec<(F, i64)>,
    leads: HashMap<i64, Vec<String>>,
    intros: HashMap<i64, String>,
}

static D: OnceLock<Mutex<Data>> = OnceLock::new();
static BACKEND: OnceLock<Backend> = OnceLock::new();
/// The film stream that plays: dropped, its local address stops answering.
static PLAYING: Mutex<Option<MoviePlayback>> = Mutex::new(None);

fn data() -> MutexGuard<'static, Data> {
    D.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn open() -> Result<(), String> {
    let b = Backend::open(&local::state_dir(), local::private())?;
    let _ = BACKEND.set(b);
    Ok(())
}

/// The P2P module is a library of its own here: this one only writes down what's
/// asked for, and Kotlin takes it there.
struct Elsewhere;

struct Nothing;

impl movie::Transfer for Nothing {
    fn captions(&self) -> Vec<tubcal_core::backend::MovieSubtitle> {
        Vec::new()
    }
    fn close(&self) {}
}

impl movie::Peers for Elsewhere {
    fn content_id(&self, hash: &str) -> Option<String> {
        (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) || hash.len() == 32).then(|| hash.to_ascii_lowercase())
    }
    fn open(&self, _: &Backend, source: movie::PeerSource) -> (std::sync::Arc<dyn movie::Transfer>, movie::Opener) {
        let words = match source {
            movie::PeerSource::Content(id, file) => json!({ "id": id, "file": file }),
            movie::PeerSource::Described(url) => json!({ "at": url }),
        };
        (std::sync::Arc::new(Nothing), Box::new(move || Ok(format!("p2p:{words}"))))
    }
    fn set_off(&self, _: bool) {}
}

// ── what a film is on a list ────────────────────────────────────────────────

fn remember(films: &[F]) {
    let mut d = data();
    for f in films.iter().filter(|f| f.id != 0) {
        let e = d.known.entry(f.id).or_default();
        let old = std::mem::replace(e, f.clone());
        // what one list leaves out, another knew
        let keep = |new: &mut String, old: String| {
            if new.is_empty() {
                *new = old
            }
        };
        keep(&mut e.poster, old.poster);
        keep(&mut e.still, old.still);
        keep(&mut e.year, old.year);
        keep(&mut e.wiki, old.wiki);
        keep(&mut e.maker, old.maker);
        keep(&mut e.overview, old.overview);
        if e.minutes == 0 {
            e.minutes = old.minutes;
        }
        if e.genres.is_empty() {
            e.genres = old.genres;
        }
    }
}

fn film(id: i64) -> F {
    if let Some(f) = data().known.get(&id) {
        return f.clone();
    }
    let b = store::brief(id).unwrap_or_default();
    F { id, title: b.title, year: b.year, poster: b.poster, still: b.still, wiki: b.wiki, maker: b.director, minutes: b.runtime, genres: b.genres, ..Default::default() }
}

fn minutes_of(d: &Data, f: &F) -> i64 {
    [d.facts.get(&f.id).map(|x| x.minutes), d.known.get(&f.id).map(|x| x.minutes), Some(f.minutes), store::brief(f.id).map(|b| b.runtime)].into_iter().flatten().find(|m| *m > 0).unwrap_or(0)
}

fn maker_of(d: &Data, f: &F) -> String {
    let named = d.facts.get(&f.id).map(|x| shape::names(&x.directors.iter().take(2).cloned().collect::<Vec<_>>()));
    [named, Some(f.maker.clone()), d.known.get(&f.id).map(|x| x.maker.clone()), store::brief(f.id).map(|b| b.director)].into_iter().flatten().find(|m| !m.is_empty()).unwrap_or_default()
}

fn year_of(d: &Data, f: &F) -> String {
    [Some(f.year.clone()), d.facts.get(&f.id).map(|x| x.year.clone()), store::brief(f.id).map(|b| b.year)].into_iter().flatten().find(|y| !y.is_empty()).unwrap_or_default()
}

fn brief_of(id: i64) -> store::Brief {
    let f = film(id);
    let d = data();
    store::Brief {
        title: f.title.clone(),
        year: year_of(&d, &f),
        poster: f.poster.clone(),
        still: f.still.clone(),
        runtime: minutes_of(&d, &f),
        director: maker_of(&d, &f),
        genres: if f.genres.is_empty() { d.facts.get(&id).map(|x| x.genres.clone()).unwrap_or_default() } else { f.genres.clone() },
        wiki: f.wiki,
    }
}

/// A film you've done something with is remembered in a few words.
fn touched(id: i64) {
    store::remember(id, brief_of(id));
}

fn row(f: &F, note: String) -> Value {
    let d = data();
    let minutes = minutes_of(&d, f);
    let maker = maker_of(&d, f);
    let genres = if f.genres.is_empty() { d.facts.get(&f.id).map(|x| x.genres.clone()).unwrap_or_default() } else { f.genres.clone() };
    let mut line: Vec<String> = vec![if maker.is_empty() { gather::kinds(&genres, 1) } else { maker }];
    if minutes > 0 {
        line.push(shape::runtime(minutes));
    }
    line.retain(|x| !x.is_empty());
    let place = store::place(f.id).filter(|p| p.dur > 0.0 && p.pos / p.dur < gather::FINISHED_AT);
    json!({
        "id": f.id, "title": f.title, "year": year_of(&d, f), "line": line.join(" · "), "note": note, "poster": f.poster, "still": f.still, "stars": if f.mine > 0.0 { f.mine } else { store::rating(f.id) },
        "watched": store::watched(f.id), "listed": store::listed(f.id), "plays": d.archive.get(&f.id).is_some_and(|x| !x.is_empty()) || !library::files_for(f.id).is_empty(),
        "part": place.map(|p| p.pos / p.dur).unwrap_or(0.0), "left": place.map(|p| p.dur - p.pos).unwrap_or(0.0), "minutes": minutes,
    })
}

fn rows(films: &[F]) -> Vec<Value> {
    films.iter().map(|f| row(f, String::new())).collect()
}

/// The facts of these, fetched when they aren't known.
fn learn(ids: Vec<i64>) {
    let mut want: Vec<i64> = {
        let d = data();
        ids.into_iter().filter(|id| *id > 0 && !d.facts.contains_key(id)).collect()
    };
    want.sort_unstable();
    want.dedup();
    if want.is_empty() {
        return;
    }
    let got = lookup::facts(&want);
    let mut d = data();
    for (id, f) in got {
        if let Some(k) = d.known.get_mut(&id) {
            if k.year.is_empty() {
                k.year = f.year.clone();
            }
            if k.wiki.is_empty() {
                k.wiki = f.wiki.clone();
            }
        }
        d.facts.insert(id, f);
    }
}

/// Films for a page: known from now on, with their facts.
fn told(films: &[F]) -> Vec<Value> {
    remember(films);
    learn(films.iter().map(|f| f.id).collect());
    rows(films)
}

fn region(a: &Value) -> String {
    let own = store::read(|d| d.region.clone());
    if own.is_empty() { s(a, "country").to_ascii_uppercase() } else { own }
}

fn on_list(marks: impl Fn(&store::Data) -> &Vec<store::Mark>) -> Vec<F> {
    let marks: Vec<store::Mark> = store::read(|d| marks(d).clone());
    marks.into_iter().map(|m| F { mine: m.value, ..film(m.id) }).filter(|f| !f.title.is_empty()).collect()
}

fn going() -> Vec<F> {
    let mut places: Vec<(i64, store::Place)> = store::read(|d| d.places.iter().map(|(k, v)| (*k, *v)).collect());
    places.retain(|(_, p)| p.dur > 0.0 && p.pos / p.dur < gather::FINISHED_AT);
    places.sort_by_key(|x| std::cmp::Reverse(x.1.at));
    places.into_iter().take(12).map(|(id, _)| film(id)).filter(|f| !f.title.is_empty()).collect()
}

// ── tonight ─────────────────────────────────────────────────────────────────

/// The first page from what's known now; `fetch` brings a part of it.
fn tonight(a: &Value) -> Value {
    let now = fmt::now();
    let this = gather::this_year();
    let listed: Vec<F> = on_list(|d| &d.watchlist).into_iter().filter(|x| !store::watched(x.id)).collect();
    let (free, chart, lately, here) = {
        let d = data();
        (d.free.clone(), d.chart.clone(), d.lately.clone(), d.lately_here)
    };
    // tonight's films: from your watchlist when there is one, then what's free here,
    // then the week's most read
    let fit = |f: &&F| !store::watched(f.id) && !f.poster.is_empty();
    let mut pick: Vec<F> = listed.iter().filter(fit).cloned().collect();
    let own = !pick.is_empty();
    if pick.is_empty() {
        pick = free.iter().filter(fit).cloned().collect();
    }
    if pick.is_empty() {
        pick = chart.iter().map(|x| &x.0).filter(fit).take(10).cloned().collect();
    }
    pick.sort_by_key(|x| gather::day_hash(x.id));
    pick.truncate(5);
    let features: Vec<Value> = pick
        .iter()
        .map(|f| {
            let mut r = row(f, String::new());
            let left = if r["left"].as_f64().unwrap_or(0.0) > 0.0 { r["left"].as_f64().unwrap_or(0.0) / 60.0 } else { r["minutes"].as_f64().unwrap_or(0.0) };
            let d = data();
            let intro = d.intros.get(&f.id).unwrap_or(&f.overview);
            r["ends"] = json!(shape::ends_at(left, now));
            r["words"] = json!(gather::first_paragraphs(intro, 1));
            r["with"] = json!(shape::names(d.leads.get(&f.id).map(Vec::as_slice).unwrap_or(&[])));
            r
        })
        .collect();
    let seen: HashSet<i64> = store::read(|d| d.files.iter().filter(|x| x.id > 0).map(|x| x.id).collect());
    let place = regions::region_name(&region(a));
    json!({
        "features": features, "own": own, "going": rows(&going()), "listed": rows(&listed.into_iter().take(20).collect::<Vec<_>>()), "free": rows(&free),
        "yours": rows(&seen.into_iter().take(20).map(film).collect::<Vec<_>>()), "lately_title": if here { format!("Out lately in {place}") } else { "Out lately".into() },
        "lately": lately.iter().map(|x| row(x, if x.date.is_empty() { String::new() } else { shape::day(&x.date, this) })).collect::<Vec<_>>(),
        "chart": chart.iter().take(10).map(|(x, n)| row(x, format!("{} readings", fmt::count(*n)))).collect::<Vec<_>>(),
    })
}

fn fetch(a: &Value) -> Answer {
    let country = regions::region_item(&region(a));
    match s(a, "part") {
        "chart" => {
            let chart = lookup::most_read()?;
            let films: Vec<F> = chart.iter().map(|x| x.0.clone()).collect();
            remember(&films);
            data().chart = chart;
            learn(films.iter().map(|f| f.id).collect());
        }
        "lately" => {
            let (films, here) = gather::lately(country);
            remember(&films);
            {
                let mut d = data();
                d.lately = films.clone();
                d.lately_here = here;
            }
            learn(films.iter().map(|f| f.id).collect());
        }
        "again" => {
            wiki::expire("");
        }
        "free" => {
            if store::read(|d| d.archive) && data().free.is_empty() {
                let got = gather::free_films(country.unwrap_or(0), gather::this_year());
                let films: Vec<F> = got.iter().map(|x| x.0.clone()).collect();
                remember(&films);
                {
                    let mut d = data();
                    d.archive.extend(got.into_iter().map(|(f, item)| (f.id, item)));
                    d.free = films.clone();
                }
                learn(films.iter().map(|f| f.id).collect());
            }
        }
        // who they star, how their articles start, and what's missing of your own
        _ => {
            let ids: Vec<i64> = a["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
            let mine: Vec<i64> = store::read(|d| d.watchlist.iter().map(|m| m.id).chain(d.places.keys().copied()).take(80).collect());
            learn(ids.iter().copied().chain(mine).collect());
            let want: Vec<F> = ids.into_iter().filter(|id| *id > 0 && !data().leads.contains_key(id)).map(film).collect();
            let got = gather::in_full(&want);
            let mut d = data();
            for (id, leads, intro) in got {
                d.leads.insert(id, leads);
                if !intro.is_empty() {
                    d.intros.insert(id, intro);
                }
            }
        }
    }
    Ok(Value::Null)
}

// ── a film ──────────────────────────────────────────────────────────────────

fn person(p: &Person) -> Value {
    json!({ "id": p.id, "name": p.name, "role": p.role, "wiki": p.wiki, "face": p.face })
}

fn pairs(v: &[(i64, String)]) -> Vec<Value> {
    v.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect()
}

fn fact(f: &gather::Fact) -> Value {
    json!({ "label": f.label, "value": f.value, "link": f.link })
}

/// The Wikidata number of a film the computer knows by its IMDb number.
fn real(id: i64) -> Result<i64, String> {
    let Some(imdb) = movie_api::imdb(id) else { return Ok(id) };
    let (found, _) = lookup::search(&format!("haswbstatement:P345={imdb}"), "relevance", 0, 1, "", wiki::MONTH)?;
    found.first().map(|f| f.id).ok_or_else(|| "Wikipedia doesn’t have this film.".into())
}

/// Its page: the record, its article, and what they come to.
fn page(yours: i64, a: &Value) -> Answer {
    let id = real(yours)?;
    let reg = region(a);
    let country = regions::region_item(&reg);
    let this = gather::this_year();
    let e = lookup::record(id)?;
    let names = lookup::labels(&shape::names_needed(&e));
    let mut d = shape::details(id, &e, &names);
    d.free = shape::free_words(&e, &names, country.unwrap_or(0), this).unwrap_or_default();
    let art = if d.film.wiki.is_empty() { None } else { lookup::article(&d.film.wiki).ok() };
    if let Some(x) = &art {
        d.film.poster = x.picture.clone();
    }
    d.film.overview = match &art {
        Some(x) => x.parts.first().map(|p| p.1.clone()).unwrap_or_default(),
        None => e["descriptions"]["en"]["value"].as_str().unwrap_or("").to_string(),
    };
    remember(std::slice::from_ref(&d.film));
    {
        let mut x = data();
        let f = x.facts.entry(id).or_default();
        if d.film.minutes > 0 {
            f.minutes = d.film.minutes;
        }
        let makers: Vec<String> = d.crew.iter().find(|c| c.0 == "Directed by").map(|c| c.1.iter().map(|p| p.name.clone()).collect()).unwrap_or_default();
        if !makers.is_empty() {
            f.directors = makers;
        }
        f.year = d.film.year.clone();
        f.genres = d.film.genres.clone();
    }
    if yours != id {
        let f = F { id: yours, ..d.film.clone() };
        remember(&[f]);
    }
    let known = id;
    let id = yours;
    if store::listed(id) || store::watched(id) || store::place(id).is_some() || store::favourite(id) || store::rating(id) > 0.0 {
        touched(id);
    }
    let f = &d.film;
    let mut cast = d.cast.clone();
    shape::by_mention(&mut cast, &f.overview, |p| p.name.as_str());
    let parts = art.map(|x| x.parts).unwrap_or_default();
    let section = |names: &[&str], words: &[&str]| shape::section(&parts, names, words).unwrap_or("").to_string();
    let kicker: Vec<String> = [f.year.clone(), gather::kinds(&gather::kinds_named(f), 3), gather::certificate(&d, country)].into_iter().filter(|x| !x.is_empty()).collect();
    let out = json!({
        "real": known, "film": row(&F { id, ..f.clone() }, String::new()), "kicker": kicker.join(" · "), "original": d.original, "overview": gather::first_paragraphs(&f.overview, 2), "wide": gather::still_of(f),
        "directed": f.maker, "with": shape::names(&cast.iter().take(4).map(|p| p.name.clone()).collect::<Vec<_>>()),
        "cast": cast.iter().take(40).map(person).collect::<Vec<_>>(), "crew": d.crew.iter().map(|(role, p)| json!({ "role": role, "people": p.iter().map(person).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "story": section(&["Plot", "Synopsis", "Plot summary", "Premise", "Summary", "Story"], &["plot"]),
        "reception": section(&["Reception", "Critical reception", "Critical response", "Release and reception"], &["reception", "critical"]),
        "scores": d.scores.iter().map(|(site, score)| json!({ "label": site, "value": score })).collect::<Vec<_>>(),
        "facts": gather::facts(&d, &reg, this).iter().map(fact).collect::<Vec<_>>(), "links": gather::links(&d).iter().map(fact).collect::<Vec<_>>(),
        "releases": gather::releases(&d, this).into_iter().map(|(place, day)| json!({ "label": place, "value": day })).collect::<Vec<_>>(),
        "subjects": d.subjects.iter().map(|(k, x)| json!({ "id": k, "name": gather::capital(x) })).collect::<Vec<_>>(), "series": pairs(&d.series),
        "article": if f.wiki.is_empty() { String::new() } else { shape::article_url(&f.wiki) }, "wiki": f.wiki, "elsewhere": gather::justwatch(&f.title, &reg),
        "trailer": d.trailer, "free": d.free, "imdb": !d.imdb.is_empty(),
    });
    data().details.insert(id, d);
    Ok(out)
}

/// The faces and the pictures, which take longer.
fn pictures(id: i64) -> Answer {
    let Some(d) = data().details.get(&id).cloned() else { return Ok(json!({ "faces": {}, "stills": [] })) };
    let mut people: Vec<String> = d.cast.iter().take(40).chain(d.crew.iter().flat_map(|c| c.1.iter())).map(|p| p.wiki.clone()).filter(|t| !t.is_empty()).collect();
    people.sort();
    people.dedup();
    let faces = lookup::faces(&people);
    let stills = if d.film.wiki.is_empty() { Vec::new() } else { lookup::stills(&d.film.wiki, &d.film.poster) };
    if let Some(first) = stills.first() {
        if let Some(k) = data().known.get_mut(&id) {
            k.still = first.clone();
        }
    }
    Ok(json!({ "faces": faces, "stills": stills.into_iter().take(24).collect::<Vec<_>>() }))
}

/// Films like it, and the others of its series.
fn like(id: i64) -> Answer {
    let films = lookup::films_titled(&lookup::like_it(id), false, wiki::MONTH).unwrap_or_default();
    let films: Vec<F> = films.into_iter().filter(|f| f.id != id).take(18).collect();
    Ok(json!(told(&films)))
}

fn series(id: i64) -> Answer {
    let films = gather::series(id)?;
    remember(&films);
    learn(films.iter().map(|f| f.id).collect());
    Ok(json!({ "films": films.iter().map(|f| row(f, gather::date_note(f))).collect::<Vec<_>>(), "span": gather::span_of(&films) }))
}

/// Everything of yours about a film.
fn you(id: i64) -> Value {
    let now = fmt::now();
    let f = film(id);
    let minutes = minutes_of(&data(), &f) as f64;
    let place = store::place(id).filter(|p| p.dur > 0.0 && p.pos / p.dur < gather::FINISHED_AT);
    let left = place.map(|p| (p.dur - p.pos) / 60.0).unwrap_or(minutes);
    json!({
        "listed": store::listed(id), "favourite": store::favourite(id), "rating": store::rating(id), "times": store::times_watched(id), "pos": place.map(|p| p.pos).unwrap_or(0.0),
        "dur": place.map(|p| p.dur).unwrap_or(0.0), "stopped": place.map(|p| p.at).unwrap_or(0), "ends": shape::ends_at(left, now), "start": gather::start_at(id),
        "files": library::files_for(id).iter().map(|x| json!({ "path": x.path, "size": x.size, "words": library::file_words(x) })).collect::<Vec<_>>(),
    })
}

/// The Internet Archive's copy, for a film that may be shown freely.
fn free_copy(id: i64) -> Answer {
    let Some(d) = data().details.get(&id).cloned() else { return Ok(Value::Null) };
    if d.free.is_empty() || !store::read(|x| x.archive) {
        return Ok(Value::Null);
    }
    let item = gather::free_copy(d.film.id, &d.archive, &d.film.title, &d.original, d.film.year.parse().unwrap_or(0), d.film.minutes as f64);
    data().archive.insert(id, item.as_ref().map(|x| x.id.clone()).unwrap_or_default());
    Ok(item.map(|x| copy(&x)).unwrap_or(Value::Null))
}

fn copy(x: &ia::Item) -> Value {
    json!({
        "page": x.page, "subs": x.subs.iter().map(|u| json!({ "url": u.url, "label": u.label, "lang": u.lang, "machine": u.machine })).collect::<Vec<_>>(),
        "rungs": x.rungs.iter().map(|r| json!({ "height": r.height, "url": r.url, "size": r.size, "seconds": r.seconds, "note": r.note() })).collect::<Vec<_>>(),
    })
}

/// What your Stremio add-on has for it. Asked only when you want to watch it.
/// Films from YTS aren't looked for here.
fn streams(id: i64) -> Answer {
    let imdb = {
        let d = data();
        d.details.get(&id).map(|x| x.imdb.clone()).unwrap_or_default()
    };
    let Some(key) = movie_api::film_id(&imdb) else { return Err("This film has no IMDb number, which the add-on goes by.".into()) };
    let mut found = movie_api::provider_streams(key, false)?;
    if store::p2p_disabled() && !found.is_empty() {
        found.retain(|x| !x.source.is_p2p());
        if found.is_empty() {
            return Err("The add-on only has streams from other people's computers, and those are off.".into());
        }
    }
    let out = found.iter().map(|x| json!({ "title": x.title, "choice": x.choice, "note": x.note, "height": x.height, "p2p": x.source.is_p2p() })).collect();
    data().streams.insert(id, found);
    Ok(Value::Array(out))
}

/// One of `streams`, ready to play: an address on this phone, or what P2P has to fetch.
fn stream(id: i64, i: i64, lang: &str) -> Answer {
    let x = data().streams.get(&id).and_then(|v| v.get(i as usize)).cloned().ok_or("Look for its streams again.")?;
    let b = BACKEND.get().ok_or("Films hasn't opened.")?;
    let (guard, open) = b.prepare_movie(x.source);
    let subs: Vec<_> = guard.subtitles();
    let at = open()?;
    let subs = bridge::captions(subs, lang);
    *PLAYING.lock().unwrap_or_else(|e| e.into_inner()) = Some(guard);
    match at.strip_prefix("p2p:").and_then(|w| serde_json::from_str::<Value>(w).ok()) {
        Some(peer) => Ok(json!({ "peer": peer, "subs": subs })),
        None => Ok(json!({ "url": at, "subs": subs })),
    }
}

/// The player's progress. Says when the film went in the diary.
fn progress(id: i64, a: &Value) -> Value {
    let num = |k: &str| a[k].as_f64().filter(|x| x.is_finite()).unwrap_or(0.0);
    let (pos, dur) = (num("position"), num("duration"));
    if local::private() || id == 0 || dur <= 0.0 {
        return json!({});
    }
    let now = fmt::now();
    store::change(|d| {
        if pos / dur >= gather::FINISHED_AT {
            d.places.remove(&id);
        } else if pos > 30.0 {
            d.places.insert(id, store::Place { pos, dur, at: now });
        }
    });
    if store::brief(id).is_none_or(|b| b.title.is_empty()) {
        touched(id);
    }
    if pos / dur < gather::WATCHED_AT || store::watched_since(id, now - 6 * 3600) || !store::mark_watched(id, now) {
        return json!({});
    }
    let off = store::read(|d| d.off_watchlist) && store::listed(id);
    if off {
        store::set_listed("watchlist", id, false, now);
    }
    json!({ "watched": true, "off": off })
}

fn mark(id: i64, a: &Value) {
    let now = fmt::now();
    let on = yes(a, "on");
    match s(a, "what") {
        "watchlist" => store::set_listed("watchlist", id, on, now),
        "favourite" => store::set_listed("favourites", id, on, now),
        "rating" => store::rate(id, a["value"].as_f64().unwrap_or(0.0).clamp(0.0, 10.0), now),
        "watched" if on => {
            store::mark_watched(id, a["at"].as_i64().filter(|t| *t > 0).unwrap_or(now));
        }
        // one time of them
        "watched" => match a["at"].as_i64().filter(|t| *t > 0) {
            Some(at) => store::change(|d| {
                if let Some(v) = d.watched.get_mut(&id) {
                    v.retain(|t| *t != at);
                    if v.is_empty() {
                        d.watched.remove(&id);
                    }
                }
            }),
            None => store::unmark_watched(id, false),
        },
        "place" => store::change(|d| {
            d.places.remove(&id);
        }),
        _ => {}
    }
    touched(id);
}

// ── lists ───────────────────────────────────────────────────────────────────

/// Two weeks of days films come out.
fn calendar(a: &Value) -> Answer {
    let reg = region(a);
    let today = Local::now().date_naive();
    let from = today - Duration::days(today.weekday().num_days_from_monday() as i64) + Duration::weeks(n(a, "offset") * 2);
    let to = from + Duration::days(13);
    let country = regions::region_item(&reg).filter(|_| !yes(a, "anywhere"));
    let found = lookup::coming(from, to, country)?;
    let films: Vec<F> = found.iter().map(|x| x.1.clone()).collect();
    remember(&films);
    learn(films.iter().map(|f| f.id).collect());
    let mut days: Vec<(NaiveDate, Vec<F>)> = Vec::new();
    for (d, f) in found {
        let Ok(d) = NaiveDate::parse_from_str(&d, "%Y-%m-%d") else { continue };
        match days.iter_mut().find(|x| x.0 == d) {
            Some(x) => x.1.push(f),
            None => days.push((d, vec![f])),
        }
    }
    days.sort_by_key(|x| x.0);
    let days: Vec<Value> = days
        .into_iter()
        .map(|(d, mut films)| {
            films.sort_by_key(|f| std::cmp::Reverse(f.fame));
            json!({ "day": d.day(), "weekday": d.format("%A").to_string(), "month": d.format("%B").to_string(), "today": d == today, "past": d < today, "films": rows(&films) })
        })
        .collect();
    let span = if from.month() == to.month() { format!("{} – {}", from.day(), to.format("%-d %B")) } else { format!("{} – {}", from.format("%-d %B"), to.format("%-d %B")) };
    Ok(json!({ "span": span, "place": regions::region_name(&reg), "days": days }))
}

fn paged(films: Vec<F>, next: Option<i64>) -> Value {
    json!({ "items": told(&films), "next": next.filter(|x| *x < 10_000) })
}

/// The films of a year or a decade.
fn years(a: &Value) -> Answer {
    let (decade, year, from) = (n(a, "decade") as i32, n(a, "year") as i32, n(a, "from"));
    let (one, last) = if year > 0 { (year, year) } else { (decade, (decade + 9).min(gather::this_year() + 1)) };
    let (cats, asked) = lookup::year_categories(one..=last);
    let how = match s(a, "sort") {
        "az" => "title_natural_asc",
        "random" => "random",
        _ => "incoming_links_desc",
    };
    let (films, next) = lookup::search(&format!("incategory:{cats}"), how, from, 40, &asked, if how == "random" { 1 } else { wiki::DAY })?;
    Ok(paged(films, if how == "random" { Some(from + 40) } else { next }))
}

fn find(a: &Value) -> Answer {
    let (q, from) = (s(a, "words").trim().to_string(), n(a, "from"));
    match s(a, "kind") {
        "people" => {
            let (people, next) = lookup::people_named(&q, from)?;
            let items: Vec<Value> = people.iter().map(|p| json!({ "id": p.id, "name": p.title, "role": gather::capital(&p.overview), "face": p.poster })).collect();
            Ok(json!({ "items": items, "next": next }))
        }
        "series" => {
            let sets = lookup::series_named(&q)?;
            let titles: Vec<String> = sets.iter().map(|x| x.2.clone()).filter(|t| !t.is_empty()).collect();
            let pics = lookup::films_titled(&titles, false, wiki::WEEK).unwrap_or_default();
            let items: Vec<Value> = sets
                .iter()
                .map(|(id, name, article)| {
                    let pic = pics.iter().find(|p| p.wiki == *article || p.id == *id).cloned().unwrap_or_default();
                    json!({ "id": id, "name": name, "role": if pic.overview.is_empty() { "A series of films".into() } else { gather::capital(&pic.overview) }, "face": pic.poster })
                })
                .collect();
            Ok(json!({ "items": items, "next": null }))
        }
        _ if !q.is_empty() => lookup::films_named(&q, from).map(|(films, next)| paged(films, next)),
        // looking through: kinds, within a decade when one is chosen
        _ => {
            let mut terms: Vec<String> = a["genres"].as_array().into_iter().flatten().filter_map(|g| shape::GENRES.iter().find(|x| g == x.0)).map(|x| format!("\"{}\"", x.2)).collect();
            let mut asked = String::new();
            match n(a, "decade") as i32 {
                0 => terms.insert(0, "hastemplate:\"Infobox film\"".into()),
                d => {
                    let (cats, x) = lookup::year_categories(d..=(d + 9).min(gather::this_year() + 1));
                    terms.insert(0, format!("incategory:{cats}"));
                    asked = x;
                }
            }
            let random = s(a, "sort") == "random";
            let (films, next) = lookup::search(&terms.join(" "), if random { "random" } else { "incoming_links_desc" }, from, 40, &asked, if random { 1 } else { wiki::DAY })?;
            Ok(paged(films, if random { Some(from + 40) } else { next }))
        }
    }
}

/// One of your lists.
fn list(a: &Value) -> Value {
    match s(a, "which") {
        "favourites" => json!(rows(&on_list(|d| &d.favourites))),
        "rated" => json!(rows(&on_list(|d| &d.ratings))),
        "diary" => {
            let mut all: Vec<(i64, i64)> = store::read(|d| d.watched.iter().flat_map(|(id, v)| v.iter().map(|t| (*id, *t))).collect());
            all.sort_by_key(|x| std::cmp::Reverse(x.1));
            let mut before: HashMap<i64, usize> = HashMap::new();
            for (id, _) in &all {
                *before.entry(*id).or_default() += 1;
            }
            let lines: Vec<Value> = all
                .into_iter()
                .take(2000)
                .map(|(id, at)| {
                    let left = before.entry(id).or_default();
                    *left -= 1;
                    json!({ "at": at, "again": *left > 0, "film": row(&film(id), String::new()) })
                })
                .collect();
            json!(lines)
        }
        "files" => store::read(|d| d.files.clone())
            .iter()
            .map(|x| json!({ "path": x.path, "words": library::file_words(x), "title": x.title, "film": if x.id != 0 { row(&film(x.id), String::new()) } else { Value::Null } }))
            .collect(),
        _ => json!(rows(&on_list(|d| &d.watchlist))),
    }
}

/// Your diary, counted.
fn numbers() -> Value {
    let all: Vec<(i64, i64)> = store::read(|d| d.watched.iter().flat_map(|(id, v)| v.iter().map(|t| (*id, *t))).collect());
    let unique: HashSet<i64> = all.iter().map(|x| x.0).collect();
    let ratings: Vec<store::Mark> = store::read(|d| d.ratings.clone());
    let (mut decades, mut genres, mut makers) = (HashMap::<i32, usize>::new(), HashMap::<String, usize>::new(), HashMap::<String, usize>::new());
    let mut minutes = HashMap::new();
    {
        let films: Vec<F> = unique.iter().map(|id| film(*id)).collect();
        let d = data();
        for f in &films {
            minutes.insert(f.id, minutes_of(&d, f));
            if let Ok(y) = year_of(&d, f).parse::<i32>() {
                *decades.entry(y / 10 * 10).or_default() += 1;
            }
            let mut names: Vec<String> = (if f.genres.is_empty() { d.facts.get(&f.id).map(|x| x.genres.clone()).unwrap_or_default() } else { f.genres.clone() }).iter().map(|g| shape::genre_word(g)).filter(|g| !g.is_empty()).collect();
            names.sort();
            names.dedup();
            names.into_iter().for_each(|g| *genres.entry(g).or_default() += 1);
            let maker = maker_of(&d, f);
            if !maker.is_empty() {
                *makers.entry(maker).or_default() += 1;
            }
        }
    }
    let bars = |mut v: Vec<(String, usize)>, most: usize, sort: bool| -> Vec<Value> {
        if sort {
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        }
        v.truncate(most);
        v.into_iter().map(|(name, n)| json!({ "name": name, "n": n })).collect()
    };
    let mut by_decade: Vec<(i32, usize)> = decades.into_iter().collect();
    by_decade.sort_unstable();
    let mut stars = vec![0usize; 11];
    ratings.iter().for_each(|m| stars[m.value.round().clamp(0.0, 10.0) as usize] += 1);
    let today = Local::now().date_naive();
    let months: Vec<(String, usize)> = (0..12)
        .rev()
        .map(|back| {
            let of = today.with_day(1).unwrap_or(today) - chrono::Months::new(back);
            let n = all.iter().filter(|(_, t)| chrono::DateTime::from_timestamp(*t, 0).is_some_and(|t| { let t = t.with_timezone(&Local); t.year() == of.year() && t.month() == of.month() })).count();
            (of.format("%b").to_string(), n)
        })
        .collect();
    json!({
        "films": unique.len(), "again": all.len() - unique.len(), "hours": all.iter().map(|(id, _)| minutes.get(id).copied().unwrap_or(0)).sum::<i64>() / 60,
        "average": if ratings.is_empty() { 0.0 } else { ratings.iter().map(|m| m.value).sum::<f64>() / ratings.len() as f64 },
        "decades": bars(by_decade.into_iter().map(|(d, n)| (format!("{d}s"), n)).collect(), 20, false), "kinds": bars(genres.into_iter().collect(), 8, true),
        "makers": bars(makers.into_iter().filter(|x| x.1 > 1).collect(), 8, true), "months": bars(months, 12, false),
        "ratings": (1..=10).map(|r| json!({ "name": r.to_string(), "n": stars[r] })).collect::<Vec<_>>(),
    })
}

// ── people and sets ─────────────────────────────────────────────────────────

fn who(id: i64) -> Answer {
    let x = gather::someone(id)?;
    let e = &x.record;
    let at = |a: &str, b: &str, c: &str| e[a][b][c].as_str().unwrap_or("").to_string();
    let parts = gather::parts(&x);
    let films: Vec<F> = parts.iter().map(|p| p.1.clone()).collect();
    remember(&films);
    learn(films.iter().map(|f| f.id).collect());
    let mut depts: Vec<(String, HashSet<i64>)> = Vec::new();
    for (dept, f, _) in &parts {
        match depts.iter_mut().find(|d| d.0 == *dept) {
            Some(d) => _ = d.1.insert(f.id),
            None => depts.push((dept.clone(), HashSet::from([f.id]))),
        }
    }
    depts.sort_by_key(|d| std::cmp::Reverse(d.1.len()));
    // one line a film: a director who also wrote it has both parts on it
    let work: Vec<Value> = depts
        .iter()
        .map(|(dept, _)| {
            let mut lines: Vec<(F, String)> = Vec::new();
            for (_, f, role) in parts.iter().filter(|p| p.0 == *dept) {
                match lines.iter_mut().find(|l| l.0.id == f.id) {
                    Some(l) if !role.is_empty() && !l.1.contains(role.as_str()) => l.1 = format!("{}, {role}", l.1).trim_start_matches(", ").into(),
                    Some(_) => {}
                    None => lines.push((f.clone(), role.clone())),
                }
            }
            lines.sort_by(|a, b| b.0.date.is_empty().cmp(&a.0.date.is_empty()).then(b.0.date.cmp(&a.0.date)));
            json!({ "name": dept, "films": lines.into_iter().map(|(f, role)| row(&f, role)).collect::<Vec<_>>() })
        })
        .collect();
    let mut uniq: Vec<F> = Vec::new();
    films.iter().for_each(|f| {
        if !uniq.iter().any(|u| u.id == f.id) {
            uniq.push(f.clone())
        }
    });
    let (count, seen) = (uniq.len(), uniq.iter().filter(|f| store::watched(f.id)).count());
    uniq.retain(|f| !f.poster.is_empty());
    uniq.sort_by_key(|f| std::cmp::Reverse(f.fame));
    uniq.truncate(12);
    let wiki = at("sitelinks", "enwiki", "title");
    let label = at("labels", "en", "value");
    let jobs: Vec<String> = shape::items(e, "P106").into_iter().filter_map(|i| x.names.get(&i)).map(|l| l.name.clone()).filter(|x| !x.is_empty()).take(3).collect();
    Ok(json!({
        "name": if label.is_empty() { shape::plain_title(&wiki) } else { label }, "face": x.face, "life": gather::life(&x), "jobs": gather::capital(&shape::names(&jobs)),
        "bio": if x.bio.is_empty() { gather::capital(&at("descriptions", "en", "value")) } else { x.bio.clone() }, "article": if wiki.is_empty() { String::new() } else { shape::article_url(&wiki) },
        "films": count, "seen": seen, "known": rows(&uniq), "work": work,
    }))
}

fn set(a: &Value) -> Answer {
    let (kind, id) = (s(a, "kind"), n(a, "id"));
    let h = gather::set_head(kind, id)?;
    Ok(json!({ "name": h.name, "line": h.line, "words": h.overview, "logo": h.logo }))
}

// ── the calls ───────────────────────────────────────────────────────────────

fn call(what: &str, a: Value) -> Answer {
    let id = n(&a, "id");
    Ok(match what {
        "private" => Value::Null,
        // whether the P2P module is on this phone
        "peers" => {
            movie::set_peers(yes(&a, "on").then(|| std::sync::Arc::new(Elsewhere) as _));
            Value::Null
        }
        "tonight" => tonight(&a),
        "fetch" => return fetch(&a),
        "film" => {
            let f = film(id);
            json!({ "film": row(&f, String::new()), "wide": gather::still_of(&f), "words": f.overview })
        }
        "page" => return page(id, &a),
        "pictures" => return pictures(id),
        "like" => return like(id),
        "series" => return series(id),
        "you" => you(id),
        "free_copy" => return free_copy(id),
        "copy_of" => {
            let item = data().archive.get(&id).cloned().filter(|x| !x.is_empty());
            match item {
                Some(x) => copy(&gather::archive_item(&x)?),
                None => Value::Null,
            }
        }
        "streams" => return streams(id),
        "stream" => return stream(id, n(&a, "at"), s(&a, "lang")),
        "stop" => {
            *PLAYING.lock().unwrap_or_else(|e| e.into_inner()) = None;
            Value::Null
        }
        "progress" => progress(id, &a),
        "mark" => {
            mark(id, &a);
            Value::Null
        }
        // what of yours the lists show on every film
        "mine" => store::read(|d| {
            let marks = |l: &[store::Mark]| -> Vec<i64> { l.iter().map(|m| m.id).collect() };
            json!({
                "listed": marks(&d.watchlist), "favourites": marks(&d.favourites), "stars": d.ratings.iter().map(|m| (m.id.to_string(), json!(m.value))).collect::<Map<_, _>>(),
                "watched": d.watched.iter().filter(|x| !x.1.is_empty()).map(|x| *x.0).collect::<Vec<_>>(),
                "places": d.places.iter().filter(|x| x.1.dur > 0.0 && x.1.pos / x.1.dur < gather::FINISHED_AT).map(|(id, p)| (id.to_string(), json!(p.pos / p.dur))).collect::<Map<_, _>>(),
            })
        }),
        "going" => json!(going().iter().map(|f| {
            let p = store::place(f.id);
            let mut r = row(f, String::new());
            r["at"] = json!(p.map(|p| p.at).unwrap_or(0));
            r
        }).collect::<Vec<_>>()),
        "calendar" => return calendar(&a),
        "years" => return years(&a),
        "find" => return find(&a),
        "genres" => shape::GENRES.iter().map(|g| json!([g.0, g.1])).collect(),
        "list" => list(&a),
        "numbers" => numbers(),
        "who" => return who(id),
        "set" => return set(&a),
        "set_films" => {
            let random = s(&a, "sort") == "random";
            let from = n(&a, "from");
            let (films, next, total) = gather::set_films(s(&a, "kind"), id, s(&a, "sort"), from)?;
            let mut out = paged(films, if random { Some(from + 40) } else { next.filter(|x| *x < total) });
            out["whole"] = json!(total);
            out
        }
        // your own files, as Kotlin found them in the folders you gave
        "files" => {
            let seen = a["files"].as_array().into_iter().flatten().filter(|x| shape::is_film_file(s(x, "name"))).map(|x| library::Seen { path: s(x, "path").into(), name: s(x, "name").into(), folder: s(x, "folder").into(), size: n(x, "size") as u64, mtime: n(x, "mtime") }).collect();
            let (all, unknown) = library::settle(seen);
            json!({ "all": all, "unknown": unknown })
        }
        "saved" => {
            let f = film(id);
            let d = data();
            let (maker, year) = (maker_of(&d, &f), year_of(&d, &f));
            let mut source = vec![year.clone(), maker];
            source.retain(|x| !x.is_empty());
            json!({
                "id": gather::saved_id(id), "platform": if id < 0 { "imdb" } else { "wikidata" }, "title": f.title, "url": gather::film_url(&f),
                "thumbnail": f.poster, "source": source.join(" · "), "published_at": 0,
                "extra": { "kind": "film", "film_id": id, "wiki": f.wiki, "year": year, "description": f.overview, "still": f.still },
            })
        }
        "regions" => regions::REGIONS.iter().map(|r| json!([r.0, regions::region_name(r.0)])).collect(),
        "choices" => store::read(|d| json!({ "region": d.region, "archive": d.archive, "off_watchlist": d.off_watchlist, "p2p_off": d.disable_p2p, "addon": d.view.get("stremio").cloned().unwrap_or_default() })),
        "choose" => {
            let v = &a["value"];
            let on = v.as_bool().unwrap_or(false);
            match s(&a, "key") {
                "addon" => {
                    let at = v.as_str().unwrap_or("").trim();
                    movie_api::stremio::check(at)?;
                    store::set_view("stremio", at);
                }
                k => store::change(|d| match k {
                    "region" => d.region = v.as_str().unwrap_or("").into(),
                    "archive" => d.archive = on,
                    "off_watchlist" => d.off_watchlist = on,
                    "p2p_off" => d.disable_p2p = on,
                    _ => {}
                }),
            }
            Value::Null
        }
        "shares" => Value::Object(share::shares(s(&a, "kind"))),
        "take" => {
            share::take(s(&a, "kind"), a["changes"].as_object().unwrap_or(&Map::new()));
            Value::Null
        }
        _ => return Err(format!("films: {what}?")),
    })
}

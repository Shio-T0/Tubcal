//! What the room's pages are made of, before anything is drawn: the computer
//! and the phone lay out the same films, facts and lives from it.

use super::shape::{self, Details, Film as F};
use super::wiki::{self, MONTH, WEEK};
use super::{ia, lookup, movie_api, store};
use crate::api::Get;
use chrono::{Datelike, Local};
use serde_json::{Value, json};

pub fn this_year() -> i32 {
    Local::now().year()
}

/// The picture a film shows wide: a still of it, or its poster set on a
/// blur of itself (`images` makes that from the address).
pub fn still_of(f: &F) -> String {
    if !f.still.is_empty() {
        f.still.clone()
    } else if !f.poster.is_empty() {
        format!("wide:{}", f.poster)
    } else {
        String::new()
    }
}

/// Its kinds in words: "Comedy, Drama".
pub fn kinds(genres: &[String], most: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    for x in genres.iter().map(|x| shape::genre_word(x)).filter(|x| !x.is_empty()) {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out.truncate(most);
    out.join(", ")
}

/// The first `n` paragraphs of a text.
pub fn first_paragraphs(text: &str, n: usize) -> String {
    text.split("\n").map(str::trim).filter(|p| !p.is_empty()).take(n).collect::<Vec<_>>().join("\n\n")
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

// ── tonight ─────────────────────────────────────────────────────────────────

/// A number that's the same all day for a film, so tonight's choice doesn't
/// change each time you look.
pub fn day_hash(id: i64) -> u64 {
    let day = chrono::Local::now().num_days_from_ce() as u64;
    let mut x = (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ day.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x.wrapping_mul(0x94D0_49BB_1331_11EB)
}

/// The week's most read, and what came out these four weeks: here, or anywhere.
pub fn week(country: Option<i64>) -> Result<(Vec<(F, i64)>, Vec<F>, bool), String> {
    let chart = lookup::most_read()?;
    let (lately, here) = lately(country);
    Ok((chart, lately, here))
}

/// What came out these four weeks: here (true), else anywhere.
pub fn lately(country: Option<i64>) -> (Vec<F>, bool) {
    let today = chrono::Local::now().date_naive();
    let from = today - chrono::Duration::days(28);
    let mut here = country.is_some();
    let mut lately = match country {
        Some(c) => lookup::coming(from, today, Some(c)).unwrap_or_default(),
        None => Vec::new(),
    };
    if lately.len() < 4 {
        here = false;
        lately = lookup::coming(from, today, None).unwrap_or_default();
    }
    let mut lately: Vec<F> = lately.into_iter().map(|(_, f)| f).filter(|f| !f.poster.is_empty()).collect();
    lately.sort_by(|a, b| b.fame.cmp(&a.fame));
    lately.truncate(14);
    (lately, here)
}

/// Who films star and how their articles start (a record and an intro each, kept a day).
pub fn in_full(want: &[F]) -> Vec<(i64, Vec<String>, String)> {
    let titles: Vec<String> = want.iter().map(|f| f.wiki.clone()).filter(|t| !t.is_empty()).collect();
    let intros = lookup::intros(&titles);
    let mut out = Vec::new();
    for f in want {
        let intro = intros.get(&f.wiki).cloned().unwrap_or_default();
        let leads: Vec<String> = match lookup::record(f.id) {
            Ok(e) => {
                let ids: Vec<i64> = shape::items(&e, "P161").into_iter().take(16).collect();
                let names = lookup::labels(&ids);
                let mut cast: Vec<String> = ids.iter().filter_map(|i| names.get(i)).map(|l| l.name.clone()).filter(|n| !n.is_empty()).collect();
                // as its article bills them
                shape::by_mention(&mut cast, &intro, |n| n.as_str());
                cast.truncate(3);
                cast
            }
            Err(_) => Vec::new(),
        };
        out.push((f.id, leads, intro));
    }
    out
}

/// Films that may be shown freely and that the Internet Archive has: the film, and its item there.
pub fn free_films(country: i64, this: i32) -> Vec<(F, String)> {
    let mut out = Vec::new();
    let Ok(docs) = wiki::cached("ia:popular:1", wiki::WEEK, || {
        ia::popular(1).map(|d| Value::Array(d.into_iter().map(|x| json!({"id": x.id, "title": x.title, "year": x.year, "minutes": x.minutes, "licence": x.licence})).collect()))
    }) else {
        return out;
    };
    let docs: Vec<Value> = docs
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|d| {
            let year = d.i("year").unwrap_or(0);
            // a short isn't the feature-length film wanted here
            let minutes = d.f("minutes").unwrap_or(0.0);
            year > 0 && ia::free(d.s("licence"), year as i32, this) && !(minutes > 0.0 && minutes < 40.0)
        })
        .collect();
    let tied = lookup::films_of_archive(&docs.iter().map(|d| d.s("id").to_string()).collect::<Vec<_>>());
    let mut asked = 0;
    let mut found: Vec<(F, String)> = Vec::new();
    for d in docs {
        if found.len() >= 24 {
            break;
        }
        let iid = d.s("id").to_string();
        let film = match tied.get(&iid) {
            Some(id) => lookup::films_of_items(&[*id]).ok().and_then(|v| v.into_iter().next()),
            None if asked < 16 => {
                asked += 1;
                let key = format!("ia:place:{iid}");
                let (title, year) = (d.s("title").to_string(), d.i("year").unwrap_or(0) as i32);
                let v = wiki::cached(&key, wiki::MONTH, || {
                    Ok(match lookup::place(&title, year)? {
                        Some(f) => json!({ "id": f.id }),
                        None => Value::Null,
                    })
                })
                .unwrap_or(Value::Null);
                v.i("id").and_then(|id| lookup::films_of_items(&[id]).ok()).and_then(|v| v.into_iter().next())
            }
            None => None,
        };
        let Some(mut f) = film else { continue };
        if f.poster.is_empty() || found.iter().any(|(x, _): &(F, String)| x.id == f.id) {
            continue;
        }
        // the Archive knows how long its copy runs
        if f.minutes == 0 {
            f.minutes = d.f("minutes").unwrap_or(0.0).round() as i64;
        }
        found.push((f, iid));
    }
    // only the films Wikidata says may be shown freely: an upload's
    // own "public domain" proves nothing
    let ids: Vec<i64> = found.iter().map(|(f, _)| f.id).collect();
    let Ok(free) = lookup::free_to_show(&ids, country, this) else { return out };
    out.extend(found.into_iter().filter(|(f, _)| free.contains_key(&f.id)).take(12));
    out
}

// ── ways to watch it ────────────────────────────────────────────────────────

/// Past this, your place is let go: you finished it.
pub const FINISHED_AT: f64 = 0.95;
/// Past this share of it, it counts as watched.
pub const WATCHED_AT: f64 = 0.8;

/// Where to start: where you stopped, unless that was the very start or the end.
pub fn start_at(id: i64) -> f64 {
    match store::place(id) {
        Some(p) if p.dur > 0.0 && p.pos > 30.0 && p.pos / p.dur < FINISHED_AT => (p.pos - 2.0).max(0.0),
        _ => 0.0,
    }
}

/// An Internet Archive item's files (the metadata kept a week).
pub fn archive_item(id: &str) -> Result<ia::Item, String> {
    let v = wiki::cached(&format!("ia:meta:{id}"), wiki::WEEK, || ia::meta(id))?;
    Ok(ia::read_item(id, &v))
}

/// The Internet Archive's copy of a film that may be shown freely, if it has one.
/// Whether it may is asked first (`shape::free_words`).
pub fn free_copy(id: i64, named: &[String], title: &str, original: &str, year: i32, minutes: f64) -> Option<ia::Item> {
    let this = this_year();
    // (not "ia:find:<id>": 1.8.0 kept TMDB's numbers under that)
    let found = wiki::cached(&format!("ia:found:Q{id}"), MONTH, || {
        // the Archive's copy Wikidata names, when it says so of itself too
        for iid in named {
            if let Ok(item) = archive_item(iid) {
                if !item.rungs.is_empty() && ia::free(&item.licence, year, this) {
                    return Ok(json!({ "id": item.id, "licence": item.licence, "year": year }));
                }
            }
        }
        let mut doc = ia::find(title, year, minutes, this)?;
        if doc.is_none() && !original.is_empty() {
            doc = ia::find(original, year, minutes, this)?;
        }
        Ok(match doc {
            Some(d) => json!({ "id": d.id, "licence": d.licence, "year": d.year }),
            None => Value::Null,
        })
    })
    .ok()?;
    let iid = found.s("id").to_string();
    if iid.is_empty() {
        return None;
    }
    let item = archive_item(&iid).ok()?;
    if item.rungs.is_empty() {
        return None;
    }
    Some(item)
}

/// Where to look for it streaming: JustWatch's search, in your country.
pub fn justwatch(title: &str, region: &str) -> String {
    let cc = match region.to_ascii_lowercase().as_str() {
        "gb" => "uk".to_string(),
        c => c.to_string(),
    };
    let q: String = url::form_urlencoded::byte_serialize(title.as_bytes()).collect();
    format!("https://www.justwatch.com/{cc}/search?q={q}")
}

// ── a film's page ───────────────────────────────────────────────────────────

/// A line of the page: what it is, its words, and where it leads (a page here, or an address).
#[derive(Clone, Debug, Default)]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub link: String,
}

fn fact(label: &str, value: String, link: String) -> Fact {
    Fact { label: label.into(), value, link }
}

/// Its certificate where you are.
pub fn certificate(d: &Details, country: Option<i64>) -> String {
    country.and_then(|c| d.certificates.iter().find(|x| x.0 == c)).map(|x| x.1.clone()).unwrap_or_else(|| d.catalogue_certificate.clone())
}

/// Its kinds, those its article names first.
pub fn kinds_named(f: &F) -> Vec<String> {
    let mut named: Vec<String> = f.genres.clone();
    let lead = f.overview.to_lowercase();
    named.sort_by_key(|g| lead.find(&shape::genre_word(g).to_lowercase()).unwrap_or(usize::MAX));
    named
}

pub fn facts(d: &Details, region: &str, this: i32) -> Vec<Fact> {
    let f = &d.film;
    let id = f.id;
    let country = crate::regions::region_item(region);
    let cert = certificate(d, country);
    let mut facts: Vec<Fact> = Vec::new();
    let here = country.and_then(|c| d.releases.iter().find(|r| r.places.contains(&c) && r.precision >= 11));
    let first = shape::first_release(&d.releases);
    if let Some(r) = here {
        facts.push(fact("Out here", format!("{} in {}", shape::day(&r.date, this + 100), crate::regions::region_name(region)), String::new()));
    }
    if let Some(r) = first.filter(|r| here.is_none_or(|h| h.date != r.date)) {
        let when = if r.precision >= 11 { shape::day(&r.date, this + 100) } else { r.date[..4].to_string() };
        facts.push(fact(if here.is_some() { "First out" } else { "Released" }, when, String::new()));
    }
    if f.minutes > 0 {
        facts.push(fact("Runs", format!("{} ({} minutes)", shape::runtime(f.minutes), f.minutes), String::new()));
    }
    if id < 0 {
        if !cert.is_empty() {
            facts.push(fact("Certificate", cert, String::new()));
        }
        if !f.genres.is_empty() {
            facts.push(fact("Kind", kinds(&f.genres, f.genres.len()), String::new()));
        }
        for (label, score) in &d.scores {
            facts.push(fact(label, score.clone(), String::new()));
        }
    } else if !cert.is_empty() {
        facts.push(fact("Certificate", format!("{cert} in {}", crate::regions::region_name(region)), String::new()));
    }
    // a label once, over the facts it heads
    fn under(facts: &mut Vec<Fact>, label: &str, value: String, link: String) {
        let shown = if facts.iter().any(|x| x.label == label) { "" } else { label };
        facts.push(fact(shown, value, link));
    }
    for (gid, name) in &d.genres {
        under(&mut facts, "Kind", capital(&shape::genre_word(name)), format!("film-set:genre:{gid}"));
    }
    for (cid, name) in &d.companies {
        under(&mut facts, "Made by", name.clone(), format!("film-set:company:{cid}"));
    }
    for (sid, name) in &d.series {
        under(&mut facts, "Part of", name.clone(), format!("film-set:series:{sid}"));
    }
    if let Some((pid, name)) = &d.follows {
        facts.push(fact("Follows", name.clone(), format!("film:{pid}")));
    }
    if let Some((nid, name)) = &d.followed_by {
        facts.push(fact("Followed by", name.clone(), format!("film:{nid}")));
    }
    for (bid, name, desc) in &d.based_on {
        let what = if desc.is_empty() { name.clone() } else { format!("{name}, {desc}") };
        let link = if desc.contains("film") { format!("film:{bid}") } else { String::new() };
        under(&mut facts, "Based on", what, link);
    }
    let mut join = |label: &str, many: &str, v: &[String]| {
        if !v.is_empty() {
            facts.push(fact(if v.len() > 1 { many } else { label }, v.join(", "), String::new()));
        }
    };
    join("Country", "Countries", &d.countries);
    join("Language", "Languages", &d.languages);
    join("Set in", "Set in", &d.set_in);
    join("Filmed in", "Filmed in", &d.filmed_in);
    join("Distributed by", "Distributed by", &d.distributors);
    if !d.colour.is_empty() {
        facts.push(fact("Colour", capital(&d.colour), String::new()));
    }
    if !d.budget.is_empty() {
        facts.push(fact("Budget", d.budget.clone(), String::new()));
    }
    if !d.box_office.is_empty() {
        facts.push(fact("Box office", d.box_office.clone(), String::new()));
    }
    for a in d.awards.iter().take(10) {
        let shown = if facts.iter().any(|x| x.label == "Won") { "" } else { "Won" };
        facts.push(fact(shown, a.clone(), String::new()));
    }
    if d.nominations > d.awards.len() {
        facts.push(fact(if d.awards.is_empty() { "Awards" } else { "" }, format!("Nominated {} times in all", d.nominations), String::new()));
    }
    facts
}

/// Its pages elsewhere.
pub fn links(d: &Details) -> Vec<Fact> {
    let f = &d.film;
    let id = f.id;
    let mut links = Vec::new();
    if !f.wiki.is_empty() {
        links.push(fact("Wikipedia", String::new(), shape::article_url(&f.wiki)));
    }
    if id > 0 {
        links.push(fact("Wikidata", String::new(), format!("https://www.wikidata.org/wiki/Q{id}")));
    }
    if !d.imdb.is_empty() {
        links.push(fact("IMDb", String::new(), format!("https://www.imdb.com/title/{}/", d.imdb)));
    }
    if !d.letterboxd.is_empty() {
        links.push(fact("Letterboxd", String::new(), format!("https://letterboxd.com/film/{}/", d.letterboxd)));
    }
    if !d.rotten.is_empty() {
        links.push(fact("Rotten Tomatoes", String::new(), format!("https://www.rottentomatoes.com/{}", d.rotten)));
    }
    if !d.metacritic.is_empty() {
        links.push(fact("Metacritic", String::new(), format!("https://www.metacritic.com/{}", d.metacritic)));
    }
    if !d.tmdb.is_empty() {
        links.push(fact("TMDB", String::new(), format!("https://www.themoviedb.org/movie/{}", d.tmdb)));
    }
    if d.homepage.starts_with("https://") || d.homepage.starts_with("http://") {
        links.push(fact("Its own site", String::new(), d.homepage.clone()));
    }
    links
}

/// The days it came out, by place.
pub fn releases(d: &Details, this: i32) -> Vec<(String, String)> {
    d.releases
        .iter()
        .filter(|r| r.precision >= 11)
        .take(24)
        .map(|r| {
            let places: Vec<String> = r.places.iter().filter_map(|p| if *p == 13780930 { Some("Worldwide".to_string()) } else { d.places.get(p).cloned() }).collect();
            (if places.is_empty() { "Anywhere".into() } else { places.join(", ") }, shape::day(&r.date, this + 100))
        })
        .collect()
}

// ── a person ────────────────────────────────────────────────────────────────

/// What's read about someone, off the interface thread.
pub struct Someone {
    pub record: Value,
    pub names: std::collections::HashMap<i64, shape::Label>,
    pub bio: String,
    pub face: String,
    pub credits: Vec<lookup::Credit>,
    pub films: Vec<F>,
}

/// Their record, their article's start and their films.
pub fn someone(id: i64) -> Result<Someone, String> {
    let record = lookup::record(id)?;
    let mut want: Vec<i64> = Vec::new();
    for prop in ["P19", "P20", "P106"] {
        want.extend(shape::items(&record, prop));
    }
    let names = lookup::labels(&want);
    let wiki = record.at("sitelinks").at("enwiki").s("title").to_string();
    let (bio, face) = match lookup::article(&wiki) {
        Ok(a) if !wiki.is_empty() => (a.parts.first().map(|p| p.1.clone()).unwrap_or_default(), a.picture),
        _ => (String::new(), String::new()),
    };
    let credits = lookup::filmography(id)?;
    let mut ids: Vec<i64> = credits.iter().map(|c| c.film).collect();
    ids.sort_unstable();
    ids.dedup();
    let films = lookup::films_of_items(&ids)?;
    Ok(Someone { record, names, bio, face, credits, films })
}

/// The part someone had, from the statement that names them.
pub fn department_of(prop: &str) -> (&'static str, &'static str) {
    match prop {
        "P161" => ("Acting", ""),
        "P2438" => ("Acting", "Narrator"),
        "P57" => ("Directing", "Director"),
        "P58" => ("Writing", "Screenplay"),
        "P162" => ("Producing", "Producer"),
        "P1431" => ("Producing", "Executive producer"),
        "P86" => ("Music", "Music"),
        "P344" => ("Camera", "Director of photography"),
        "P1040" => ("Editing", "Editor"),
        _ => ("Crew", ""),
    }
}

/// "22 June 1906" (or "1906"), from a time and its precision.
pub fn long_day(t: &(String, i64)) -> String {
    if t.1 >= 11 {
        chrono::NaiveDate::parse_from_str(&t.0, "%Y-%m-%d").map(|x| x.format("%-d %B %Y").to_string()).unwrap_or_default()
    } else {
        t.0.get(..4).unwrap_or("").trim_start_matches('0').to_string()
    }
}

/// Where and when they were born, and died.
pub fn life(s: &Someone) -> Vec<String> {
    let e = &s.record;
    let name = |id: i64| s.names.get(&id).map(|l| l.name.clone()).unwrap_or_default();
    let time = |prop: &str| shape::statements(e, prop).first().and_then(|st| shape::time_of(st.at("mainsnak")));
    let place = |prop: &str| shape::items(e, prop).into_iter().map(name).find(|n| !n.is_empty()).unwrap_or_default();
    let (born, died) = (time("P569"), time("P570"));
    let age = |to: Option<&(String, i64)>| -> Option<i64> {
        let b = born.as_ref().filter(|b| b.1 >= 11)?;
        let a = chrono::NaiveDate::parse_from_str(&b.0, "%Y-%m-%d").ok()?;
        let end = match to {
            Some(t) if t.1 >= 11 => chrono::NaiveDate::parse_from_str(&t.0, "%Y-%m-%d").ok()?,
            Some(_) => return None,
            None => Local::now().date_naive(),
        };
        Some(end.years_since(a)? as i64)
    };
    let mut life = Vec::new();
    if let Some(b) = &born {
        let mut line = format!("Born {}", long_day(b));
        let at = place("P19");
        if !at.is_empty() {
            line.push_str(&format!(" in {at}"));
        }
        if died.is_none() {
            if let Some(a) = age(None) {
                line.push_str(&format!(" ({a})"));
            }
        }
        life.push(line);
    }
    if let Some(d) = &died {
        let a = age(Some(d)).map(|a| format!(", aged {a}")).unwrap_or_default();
        let at = place("P20");
        let at = if at.is_empty() { String::new() } else { format!(" in {at}") };
        life.push(format!("{} {}{at}{a}", if born.is_some() { "died" } else { "Died" }, long_day(d)));
    }
    life
}

/// Their films, once for each part they had in each: the department, the film, the part.
pub fn parts(s: &Someone) -> Vec<(String, F, String)> {
    let by_id: std::collections::HashMap<i64, F> = s.films.iter().map(|f| (f.id, f.clone())).collect();
    let mut all: Vec<(String, F, String)> = Vec::new();
    for c in &s.credits {
        let Some(mut f) = by_id.get(&c.film).cloned() else { continue };
        if c.date.len() >= 4 {
            f.year = c.date[..4].to_string();
            f.date = c.date.clone();
        }
        f.fame = c.fame;
        let (dept, job) = department_of(&c.job);
        let role = if dept == "Acting" && job.is_empty() {
            if c.character.is_empty() { String::new() } else { format!("as {}", c.character) }
        } else {
            job.to_string()
        };
        all.push((dept.to_string(), f, role));
    }
    all
}

// ── a series, a studio, a kind, a subject ───────────────────────────────────

/// What's read about a set: its name, its line, its words, its logo.
pub struct SetHead {
    pub name: String,
    pub line: String,
    pub overview: String,
    pub logo: String,
}

pub fn set_head(kind: &str, id: i64) -> Result<SetHead, String> {
    let e = lookup::record(id)?;
    let wiki = e.at("sitelinks").at("enwiki").s("title").to_string();
    let label = e.at("labels").at("en").s("value").to_string();
    let description = e.at("descriptions").at("en").s("value").to_string();
    let mut line = Vec::new();
    if kind == "company" {
        let founded = shape::statements(&e, "P571").first().and_then(|st| shape::time_of(st.at("mainsnak"))).map(|t| t.0[..4].trim_start_matches('0').to_string());
        let mut want = shape::items(&e, "P159");
        want.extend(shape::items(&e, "P17"));
        let names = lookup::labels(&want);
        let place = |p: &str| shape::items(&e, p).into_iter().filter_map(|i| names.get(&i)).map(|l| l.name.clone()).find(|n| !n.is_empty());
        if let Some(y) = founded.filter(|y| !y.is_empty()) {
            line.push(format!("Founded {y}"));
        }
        if let Some(h) = place("P159").or_else(|| place("P17")) {
            line.push(h);
        }
    }
    let overview = if wiki.is_empty() {
        capital(&description)
    } else {
        lookup::intros(std::slice::from_ref(&wiki)).get(&wiki).cloned().map(|t| first_paragraphs(&t, 2)).unwrap_or_else(|| capital(&description))
    };
    let logo = shape::texts(&e, "P154")
        .into_iter()
        .next()
        .map(|f| {
            let name: String = url::form_urlencoded::byte_serialize(f.replace(' ', "_").as_bytes()).collect();
            format!("https://commons.wikimedia.org/wiki/Special:FilePath/{name}?width=300")
        })
        .unwrap_or_default();
    let name = if kind == "genre" { capital(&shape::genre_word(&label)) } else if kind == "about" { capital(&label) } else { label };
    if line.is_empty() && kind != "series" && !description.is_empty() && !overview.contains(&description) {
        line.push(capital(&description));
    }
    Ok(SetHead { name, line: line.join(" · "), overview, logo })
}

/// A series' films, in order.
pub fn series(id: i64) -> Result<Vec<F>, String> {
    let parts = lookup::series(id)?;
    let titles: Vec<String> = parts.iter().map(|p| p.2.clone()).filter(|t| !t.is_empty()).collect();
    let found = lookup::films_titled(&titles, false, WEEK)?;
    let by: std::collections::HashMap<String, F> = found.into_iter().map(|f| (f.wiki.clone(), f)).collect();
    let mut out = Vec::new();
    let without: Vec<i64> = parts.iter().filter(|p| p.2.is_empty()).map(|p| p.0).collect();
    let named = lookup::labels(&without);
    for (fid, date, article) in parts {
        let mut f = match by.get(&article) {
            Some(f) if !article.is_empty() => f.clone(),
            _ => match named.get(&fid) {
                Some(l) if !l.name.is_empty() => F { id: fid, title: l.name.clone(), ..Default::default() },
                _ => continue,
            },
        };
        if date.len() >= 10 {
            f.date = date.clone();
        }
        if date.len() >= 4 {
            f.year = date[..4].to_string();
        }
        out.push(f);
    }
    Ok(out)
}

pub fn date_note(f: &F) -> String {
    // a day Wikidata knows only the year of comes as that year's first
    if !f.date.is_empty() && !f.date.ends_with("-01-01") {
        shape::day(&f.date, this_year() + 100)
    } else if !f.year.is_empty() {
        f.year.clone()
    } else {
        "Its date isn't known yet".into()
    }
}

/// "1979 to 2017".
pub fn span_of(parts: &[F]) -> String {
    let years: Vec<&str> = parts.iter().map(|f| f.year.as_str()).filter(|y| !y.is_empty()).collect();
    match (years.first(), years.last()) {
        (Some(a), Some(b)) if a != b => format!("{a} to {b}"),
        (Some(a), _) => a.to_string(),
        _ => String::new(),
    }
}

/// A set's films, forty at a time, and how many there are.
#[allow(clippy::type_complexity)]
pub fn set_films(kind: &str, id: i64, sort: &str, offset: i64) -> Result<(Vec<F>, Option<i64>, i64), String> {
    let prop = match kind {
        "company" => "P272",
        "about" => "P921",
        _ => "P136",
    };
    let how = if sort == "random" { "random" } else { "incoming_links_desc" };
    lookup::films_with(prop, id, how, offset)
}

/// Its name in Saved, the same on the phone and the computer.
pub fn saved_id(id: i64) -> String {
    if let Some(imdb) = movie_api::imdb(id) {
        return format!("imdb:film:{imdb}");
    }
    format!("wikidata:film:Q{id}")
}

pub fn film_url(f: &F) -> String {
    if let Some(imdb) = movie_api::imdb(f.id) {
        format!("https://www.imdb.com/title/{imdb}/")
    } else if f.wiki.is_empty() {
        format!("https://www.wikidata.org/wiki/Q{}", f.id)
    } else {
        shape::article_url(&f.wiki)
    }
}

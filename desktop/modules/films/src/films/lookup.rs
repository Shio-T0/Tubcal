//! What the pages ask Wikipedia and Wikidata, made of `wiki`'s calls and read
//! by `shape`. Everything here runs off the interface thread.
//!
//! The pattern, where a question is about many films: Wikipedia's or
//! Wikidata's search finds them (fast, ranked), then one query to the query
//! service over just those items fills in what search can't say (dates,
//! lengths, who made them). The query service is slow at scanning all of
//! Wikidata, and fast at looking up a list.

use super::shape::{self, Facts, Film, Label};
use super::wiki::{self, DAY, HOUR, MONTH, WEEK};
use crate::api::Get;
use chrono::NaiveDate;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// What Wikidata calls a film: a film, a feature, an animated one, an anime
/// film, a documentary, a TV film, a silent film, a short, one still being
/// made.
const FILM_TYPES: &str = "wd:Q11424 wd:Q24869 wd:Q202866 wd:Q29168811 wd:Q20650540 wd:Q93204 wd:Q506240 wd:Q226730 wd:Q24862 wd:Q17517379 wd:Q117209498 wd:Q18011172";
/// The same, for Wikidata's search.
const FILM_SEARCH: &str =
    "haswbstatement:P31=Q11424|P31=Q24869|P31=Q202866|P31=Q29168811|P31=Q20650540|P31=Q93204|P31=Q506240|P31=Q226730|P31=Q24862|P31=Q17517379|P31=Q117209498|P31=Q18011172";
const ENWIKI: &str = "<https://en.wikipedia.org/>";

/// What's asked of Wikipedia about each film in a list.
const FILM_PROPS: [(&str, &str); 6] =
    [("piprop", "thumbnail"), ("pithumbsize", "500"), ("pilicense", "any"), ("pilimit", "50"), ("ppprop", "wikibase_item"), ("cllimit", "max")];

fn values(ids: &[i64]) -> String {
    ids.iter().map(|i| format!("wd:Q{i}")).collect::<Vec<_>>().join(" ")
}

// ── films from Wikipedia ────────────────────────────────────────────────────

/// A search of Wikipedia's articles, as films: those found, and the offset
/// of the next page if there is one. `categories` are asked of each page
/// (for its year); `sort` is CirrusSearch's (relevance, incoming_links_desc,
/// random…).
pub fn search(q: &str, sort: &str, offset: i64, limit: i64, categories: &str, ttl: i64) -> Result<(Vec<Film>, Option<i64>), String> {
    let (off, lim) = (offset.to_string(), limit.to_string());
    let prop = if categories.is_empty() { "pageimages|pageprops|description" } else { "pageimages|pageprops|description|categories" };
    let mut p: Vec<(&str, &str)> =
        vec![("generator", "search"), ("gsrsearch", q), ("gsrnamespace", "0"), ("gsrlimit", &lim), ("gsroffset", &off), ("gsrsort", sort), ("prop", prop), ("clcategories", categories)];
    p.extend(FILM_PROPS);
    if offset == 0 {
        p.retain(|(k, _)| *k != "gsroffset");
    }
    let v = wiki::wikipedia(&p, ttl)?;
    Ok((shape::films_of(&v), shape::next_offset(&v)))
}

/// Films by name.
pub fn films_named(q: &str, offset: i64) -> Result<(Vec<Film>, Option<i64>), String> {
    search(&format!("{q} hastemplate:\"Infobox film\""), "relevance", offset, 30, "", DAY)
}

/// The categories for some years, as search wants them: "1960_films|1961_films".
pub fn year_categories(years: impl IntoIterator<Item = i32>) -> (String, String) {
    let ys: Vec<i32> = years.into_iter().collect();
    let search = ys.iter().map(|y| format!("{y}_films")).collect::<Vec<_>>().join("|");
    let asked = ys.iter().map(|y| format!("Category:{y} films")).collect::<Vec<_>>().join("|");
    (search, asked)
}

/// Articles by title, as films, in the order given (those that aren't a
/// Wikidata item are left out). `films_only`: only articles with a film's
/// infobox.
pub fn films_titled(titles: &[String], films_only: bool, ttl: i64) -> Result<Vec<Film>, String> {
    let mut by_title: HashMap<String, Film> = HashMap::new();
    for chunk in titles.chunks(50) {
        let joined = chunk.join("|");
        let prop = if films_only { "pageimages|pageprops|description|templates" } else { "pageimages|pageprops|description" };
        let mut p: Vec<(&str, &str)> = vec![("titles", &joined), ("redirects", "1"), ("prop", prop), ("tltemplates", if films_only { "Template:Infobox film" } else { "" }), ("tllimit", if films_only { "max" } else { "" })];
        p.extend(FILM_PROPS);
        let v = wiki::wikipedia(&p, ttl)?;
        // a title asked for may have been normalised or redirected
        let mut to: HashMap<String, String> = HashMap::new();
        for key in ["normalized", "redirects"] {
            for r in v.at("query").list(key) {
                to.insert(r.s("from").to_string(), r.s("to").to_string());
            }
        }
        for page in v.at("query").list("pages") {
            if films_only && page.list("templates").is_empty() {
                continue;
            }
            let f = shape::film_from_page(page);
            if f.id > 0 {
                by_title.insert(page.s("title").to_string(), f);
            }
        }
        for t in chunk {
            let mut fin = t.clone();
            for _ in 0..3 {
                match to.get(&fin) {
                    Some(n) => fin = n.clone(),
                    None => break,
                }
            }
            if let Some(f) = by_title.get(&fin).cloned() {
                by_title.insert(t.clone(), f);
            }
        }
    }
    let mut seen = HashSet::new();
    Ok(titles.iter().filter_map(|t| by_title.get(t).cloned()).filter(|f| seen.insert(f.id)).collect())
}

// ── a few facts about many films ────────────────────────────────────────────

/// Dates, lengths, directors and kinds of films, from the query service
/// (each film's kept a week).
pub fn facts(ids: &[i64]) -> HashMap<i64, Facts> {
    let mut out = HashMap::new();
    let mut want = Vec::new();
    for id in ids {
        match wiki::fresh(&format!("facts:Q{id}"), WEEK).and_then(|v| serde_json::from_value::<Facts>(v).ok()) {
            Some(f) => {
                out.insert(*id, f);
            }
            None if !want.contains(id) => want.push(*id),
            None => {}
        }
    }
    for chunk in want.chunks(120) {
        let q = format!(
            r#"SELECT ?film (MIN(?day) AS ?d) (MIN(?any) AS ?y) (SAMPLE(?secs) AS ?m)
  (GROUP_CONCAT(DISTINCT ?dn; separator="|") AS ?dirs) (GROUP_CONCAT(DISTINCT ?gn; separator="|") AS ?genres)
  (SAMPLE(?article) AS ?a) (SAMPLE(?links) AS ?l) WHERE {{
  VALUES ?film {{ {} }}
  OPTIONAL {{ ?film p:P577/psv:P577 ?tv . ?tv wikibase:timeValue ?day ; wikibase:timePrecision ?pr . FILTER(?pr >= 11) }}
  OPTIONAL {{ ?film wdt:P577 ?any }}
  OPTIONAL {{ ?film p:P2047/psn:P2047/wikibase:quantityAmount ?secs }}
  OPTIONAL {{ ?film wdt:P57 ?dir . ?dir rdfs:label ?dn . FILTER(LANG(?dn) = "en") }}
  OPTIONAL {{ ?film wdt:P136 ?g . ?g rdfs:label ?gn . FILTER(LANG(?gn) = "en") }}
  OPTIONAL {{ ?article schema:about ?film ; schema:isPartOf {ENWIKI} }}
  OPTIONAL {{ ?film wikibase:sitelinks ?links }}
}} GROUP BY ?film"#,
            values(chunk)
        );
        let rows = match wiki::query(&q, WEEK) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("films: facts: {e}");
                continue;
            }
        };
        let got: HashMap<i64, Facts> = shape::facts_rows(&rows).into_iter().collect();
        for id in chunk {
            let f = got.get(id).cloned().unwrap_or_default();
            wiki::put(&format!("facts:Q{id}"), &serde_json::to_value(&f).unwrap_or(Value::Null));
            out.insert(*id, f);
        }
    }
    out
}

// ── records ─────────────────────────────────────────────────────────────────

/// Wikidata's records of some items, merged (`props` as wbgetentities takes them).
pub fn entities(ids: &[i64], props: &str, ttl: i64) -> Result<Value, String> {
    let mut all = serde_json::Map::new();
    let mut want: Vec<i64> = ids.iter().copied().filter(|i| *i > 0).collect();
    want.sort_unstable();
    want.dedup();
    for chunk in want.chunks(50) {
        let joined = chunk.iter().map(|i| format!("Q{i}")).collect::<Vec<_>>().join("|");
        let v = wiki::wikidata(&[("action", "wbgetentities"), ("ids", &joined), ("props", props), ("languages", "en"), ("sitefilter", "enwiki")], ttl)?;
        if let Some(m) = v.get("entities").and_then(Value::as_object) {
            for (k, e) in m {
                all.insert(k.clone(), e.clone());
            }
        }
    }
    Ok(json!({ "entities": all }))
}

/// Which of these films Wikidata says may be shown freely where you are
/// (`country`, a Wikidata item; 0: the United States), and why, in words
/// (`shape::free_words`). Kept a week.
pub fn free_to_show(ids: &[i64], country: i64, this_year: i32) -> Result<HashMap<i64, String>, String> {
    let v = entities(ids, "claims", WEEK)?;
    let record = |id: i64| v.at("entities").at(&format!("Q{id}")).clone();
    let licences: Vec<i64> = ids.iter().flat_map(|id| shape::items(&record(*id), "P275")).collect();
    let names = if licences.is_empty() { HashMap::new() } else { labels(&licences) };
    Ok(ids
        .iter()
        .filter_map(|id| {
            let e = record(*id);
            if e.is_null() || e.get("missing").is_some() {
                return None;
            }
            shape::free_words(&e, &names, country, this_year).map(|w| (*id, w))
        })
        .collect())
}

/// The names (and articles) of items.
pub fn labels(ids: &[i64]) -> HashMap<i64, Label> {
    entities(ids, "labels|descriptions|sitelinks", MONTH).map(|v| shape::labels_of(&v)).unwrap_or_default()
}

/// One item's whole record.
pub fn record(id: i64) -> Result<Value, String> {
    let v = entities(&[id], "labels|descriptions|claims|sitelinks", DAY)?;
    let e = v.at("entities").at(&format!("Q{id}")).clone();
    if e.get("missing").is_some() || e.is_null() {
        return Err("Wikidata has no such film.".into());
    }
    Ok(e)
}

/// An article in full: its text (in parts), its picture and its line.
pub struct Article {
    pub parts: Vec<(String, String)>,
    pub picture: String,
}

pub fn article(title: &str) -> Result<Article, String> {
    let v = wiki::wikipedia(
        &[
            ("titles", title),
            ("redirects", "1"),
            ("prop", "extracts|pageimages"),
            ("explaintext", "1"),
            ("exsectionformat", "wiki"),
            ("piprop", "thumbnail"),
            ("pithumbsize", "500"),
            ("pilicense", "any"),
        ],
        DAY,
    )?;
    let page = v.at("query").list("pages").first().cloned().unwrap_or(Value::Null);
    Ok(Article { parts: shape::sections(page.s("extract")), picture: page.at("thumbnail").s("source").to_string() })
}

/// The first part of each article, by title (twenty at most at once).
pub fn intros(titles: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for chunk in titles.chunks(20) {
        let joined = chunk.join("|");
        let Ok(v) = wiki::wikipedia(&[("titles", &joined), ("redirects", "1"), ("prop", "extracts"), ("exintro", "1"), ("explaintext", "1"), ("exlimit", "20")], DAY) else { continue };
        let mut from: HashMap<String, String> = HashMap::new();
        for key in ["normalized", "redirects"] {
            for r in v.at("query").list(key) {
                from.insert(r.s("to").to_string(), r.s("from").to_string());
            }
        }
        for page in v.at("query").list("pages") {
            let text = page.s("extract").trim().to_string();
            if text.is_empty() {
                continue;
            }
            let mut t = page.s("title").to_string();
            out.insert(t.clone(), text.clone());
            while let Some(f) = from.get(&t) {
                out.insert(f.clone(), text.clone());
                t = f.clone();
            }
        }
    }
    out
}

/// An article's pictures that would do as stills.
pub fn stills(title: &str, poster: &str) -> Vec<String> {
    let Ok(v) = wiki::wikipedia(
        &[("generator", "images"), ("titles", title), ("gimlimit", "50"), ("prop", "imageinfo"), ("iiprop", "url|size|mime"), ("iiurlwidth", "1280")],
        WEEK,
    ) else {
        return Vec::new();
    };
    shape::stills_of(&v, poster).into_iter().map(|(u, ..)| u).collect()
}

/// Faces: each article's picture, by title.
pub fn faces(titles: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for chunk in titles.chunks(50) {
        let joined = chunk.join("|");
        let Ok(v) = wiki::wikipedia(&[("titles", &joined), ("redirects", "1"), ("prop", "pageimages"), ("piprop", "thumbnail"), ("pithumbsize", "320"), ("pilimit", "50"), ("pilicense", "any")], MONTH)
        else {
            continue;
        };
        let mut from: HashMap<String, String> = HashMap::new();
        for key in ["normalized", "redirects"] {
            for r in v.at("query").list(key) {
                from.insert(r.s("to").to_string(), r.s("from").to_string());
            }
        }
        for page in v.at("query").list("pages") {
            let pic = page.at("thumbnail").s("source").to_string();
            if pic.is_empty() {
                continue;
            }
            let mut t = page.s("title").to_string();
            out.insert(t.clone(), pic.clone());
            while let Some(f) = from.get(&t) {
                out.insert(f.clone(), pic.clone());
                t = f.clone();
            }
        }
    }
    out
}

// ── films like it ───────────────────────────────────────────────────────────

/// Films that share its makers, its series or its source, the most shared
/// first (a director counts for more than an actor): their articles.
pub fn like_it(id: i64) -> Vec<String> {
    let q = format!(
        r#"SELECT ?o ?p (COUNT(DISTINCT ?who) AS ?n) (SAMPLE(?links) AS ?l) (SAMPLE(?article) AS ?a) WHERE {{
  VALUES ?p {{ wdt:P57 wdt:P58 wdt:P161 wdt:P86 wdt:P344 wdt:P179 wdt:P144 wdt:P1040 }}
  wd:Q{id} ?p ?who .
  ?o ?p ?who .
  FILTER(?o != wd:Q{id})
  ?o wdt:P31 ?type . VALUES ?type {{ {FILM_TYPES} }}
  ?o wikibase:sitelinks ?links .
  ?article schema:about ?o ; schema:isPartOf {ENWIKI} .
}} GROUP BY ?o ?p"#
    );
    let rows = match wiki::query(&q, WEEK) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("films: like it: {e}");
            return Vec::new();
        }
    };
    let weight = |p: &str| match p.rsplit('/').next().unwrap_or("") {
        "P179" => 4,
        "P57" | "P144" => 3,
        "P58" => 2,
        _ => 1,
    };
    let mut score: HashMap<String, (i64, i64)> = HashMap::new();
    for r in &rows {
        let a = shape::article_of(shape::cell(r, "a"));
        if a.is_empty() {
            continue;
        }
        let n: i64 = shape::cell(r, "n").parse().unwrap_or(0);
        let l: i64 = shape::cell(r, "l").parse().unwrap_or(0);
        let e = score.entry(a).or_insert((0, l));
        e.0 += weight(shape::cell(r, "p")) * n;
    }
    let mut v: Vec<(String, (i64, i64))> = score.into_iter().filter(|(_, (s, _))| *s >= 2).collect();
    v.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(b.1.1.cmp(&a.1.1)));
    v.into_iter().take(24).map(|(a, _)| a).collect()
}

// ── films that belong together ──────────────────────────────────────────────

/// The films of a series, in order: (item, its date, its article). Those
/// that say they're part of it; for a franchise that has no such parts, the
/// films of it that English Wikipedia writes about.
pub fn series(id: i64) -> Result<Vec<(i64, String, String)>, String> {
    let members = |prop: &str| -> Result<Vec<i64>, String> {
        let s = wiki::wikidata(&[("list", "search"), ("srsearch", &format!("haswbstatement:{prop}=Q{id}")), ("srlimit", "200"), ("srprop", "")], DAY)?;
        Ok(s.at("query").list("search").iter().map(|x| shape::qid(x.s("title"))).filter(|i| *i > 0).collect())
    };
    let mut ids = members("P179")?;
    let franchise = ids.len() < 2;
    if franchise {
        ids = members("P8345")?;
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let q = format!(
        r#"SELECT ?film (MIN(?date) AS ?d) (SAMPLE(?ord) AS ?o) (SAMPLE(?article) AS ?a) WHERE {{
  VALUES ?film {{ {} }}
  ?film wdt:P31 ?type . VALUES ?type {{ {FILM_TYPES} }}
  OPTIONAL {{ ?film p:P179 ?st . ?st ps:P179 wd:Q{id} . ?st pq:P1545 ?ord }}
  OPTIONAL {{ ?film wdt:P577 ?date }}
  OPTIONAL {{ ?article schema:about ?film ; schema:isPartOf {ENWIKI} }}
}} GROUP BY ?film"#,
        values(&ids)
    );
    let rows = wiki::query(&q, DAY)?;
    let mut out: Vec<(i64, String, f64, String)> = rows
        .iter()
        .filter(|r| !franchise || !shape::cell(r, "a").is_empty())
        .map(|r| {
            let ord: f64 = shape::cell(r, "o").parse().unwrap_or(f64::MAX);
            (shape::qid(shape::cell(r, "film")), shape::cell(r, "d").get(..10).unwrap_or("").to_string(), ord, shape::article_of(shape::cell(r, "a")))
        })
        .collect();
    // by date (a film still to come goes last), the series' own numbers breaking ties
    out.sort_by(|a, b| match (a.1.is_empty(), b.1.is_empty()) {
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => a.1.cmp(&b.1).then(a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal)),
    });
    Ok(out.into_iter().map(|(i, d, _, a)| (i, d, a)).collect())
}

/// Films that share a statement: a studio's (P272), a kind's (P136), about a
/// subject (P921). Wikidata's search, the best known first, then each film's
/// article.
pub fn films_with(prop: &str, id: i64, sort: &str, offset: i64) -> Result<(Vec<Film>, Option<i64>, i64), String> {
    let off = offset.to_string();
    let q = format!("haswbstatement:{prop}=Q{id} {FILM_SEARCH}");
    let mut p: Vec<(&str, &str)> = vec![("list", "search"), ("srsearch", &q), ("srlimit", "40"), ("srprop", ""), ("srsort", sort), ("srinfo", "totalhits")];
    if offset > 0 {
        p.push(("sroffset", &off));
    }
    let s = wiki::wikidata(&p, DAY)?;
    let total = s.at("query").at("searchinfo").i("totalhits").unwrap_or(0);
    let ids: Vec<i64> = s.at("query").list("search").iter().map(|x| shape::qid(x.s("title"))).filter(|i| *i > 0).collect();
    let next = shape::next_offset(&s);
    Ok((films_of_items(&ids)?, next, total))
}

/// Items as films: through their articles where they have them, else by
/// their names on Wikidata (no picture).
pub fn films_of_items(ids: &[i64]) -> Result<Vec<Film>, String> {
    let names = labels(ids);
    let titles: Vec<String> = ids.iter().filter_map(|i| names.get(i)).map(|l| l.wiki.clone()).filter(|t| !t.is_empty()).collect();
    let found = films_titled(&titles, false, WEEK)?;
    let by_id: HashMap<i64, Film> = found.into_iter().map(|f| (f.id, f)).collect();
    Ok(ids
        .iter()
        .filter_map(|i| {
            by_id.get(i).cloned().or_else(|| {
                let l = names.get(i)?;
                (!l.name.is_empty()).then(|| Film { id: *i, title: l.name.clone(), overview: l.description.clone(), ..Default::default() })
            })
        })
        .collect())
}

/// Series of films with a name like this: the series the films by that name
/// belong to. (item, name, its article)
pub fn series_named(q: &str) -> Result<Vec<(i64, String, String)>, String> {
    let (films, _) = search(&format!("{q} hastemplate:\"Infobox film\""), "relevance", 0, 16, "", DAY)?;
    if films.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = films.iter().map(|f| f.id).collect();
    let sq = format!(
        r#"SELECT DISTINCT ?film ?set ?name ?a WHERE {{
  VALUES ?film {{ {} }}
  ?film wdt:P179|wdt:P8345 ?set .
  FILTER NOT EXISTS {{ ?set wdt:P31 wd:Q13406463 }}
  ?set rdfs:label ?name . FILTER(LANG(?name) = "en")
  OPTIONAL {{ ?a schema:about ?set ; schema:isPartOf {ENWIKI} }}
}}"#,
        values(&ids)
    );
    let rows = wiki::query(&sq, DAY)?;
    // in the order of the films that led to them
    let mut out: Vec<(usize, i64, String, String)> = Vec::new();
    for r in &rows {
        let set = shape::qid(shape::cell(r, "set"));
        let at = ids.iter().position(|i| *i == shape::qid(shape::cell(r, "film"))).unwrap_or(usize::MAX);
        let name = shape::cell(r, "name").to_string();
        if set == 0 || name.to_lowercase().starts_with("list of") {
            continue;
        }
        match out.iter_mut().find(|x| x.1 == set) {
            Some(x) => x.0 = x.0.min(at),
            None => out.push((at, set, name, shape::article_of(shape::cell(r, "a")))),
        }
    }
    out.sort_by_key(|x| x.0);
    Ok(out.into_iter().map(|(_, s, n, a)| (s, n, a)).collect())
}

/// The item a TMDB film number is (for Saved entries from before).
pub fn item_for_tmdb(tmdb: i64) -> Option<i64> {
    let v = wiki::wikidata(&[("list", "search"), ("srsearch", &format!("haswbstatement:P4947={tmdb}")), ("srlimit", "1"), ("srprop", "")], MONTH).ok()?;
    v.at("query").list("search").first().map(|x| shape::qid(x.s("title"))).filter(|i| *i > 0)
}

// ── someone ─────────────────────────────────────────────────────────────────

/// A film someone worked on, and how.
#[derive(Clone, Debug)]
pub struct Credit {
    pub film: i64,
    pub job: String,
    pub character: String,
    pub date: String,
    pub fame: i64,
}

/// Their films: each part they had in each.
pub fn filmography(id: i64) -> Result<Vec<Credit>, String> {
    let q = format!(
        r#"SELECT ?film ?prop (SAMPLE(?cn) AS ?char) (SAMPLE(?cs) AS ?charName) (MIN(?date) AS ?d) (SAMPLE(?links) AS ?l) WHERE {{
  VALUES (?p ?ps ?prop) {{ (p:P57 ps:P57 "P57") (p:P58 ps:P58 "P58") (p:P161 ps:P161 "P161") (p:P162 ps:P162 "P162") (p:P86 ps:P86 "P86") (p:P344 ps:P344 "P344") (p:P1040 ps:P1040 "P1040") (p:P1431 ps:P1431 "P1431") (p:P2438 ps:P2438 "P2438") }}
  ?film ?p ?st . ?st ?ps wd:Q{id} .
  ?film wdt:P31 ?type . VALUES ?type {{ {FILM_TYPES} }}
  OPTIONAL {{ ?st pq:P453 ?c . ?c rdfs:label ?cn . FILTER(LANG(?cn) = "en") }}
  OPTIONAL {{ ?st pq:P4633 ?cs }}
  OPTIONAL {{ ?film wdt:P577 ?date }}
  ?film wikibase:sitelinks ?links .
}} GROUP BY ?film ?prop"#
    );
    let rows = wiki::query(&q, WEEK)?;
    Ok(rows
        .iter()
        .map(|r| {
            let ch = shape::cell(r, "char");
            Credit {
                film: shape::qid(shape::cell(r, "film")),
                job: shape::cell(r, "prop").to_string(),
                character: if ch.is_empty() { shape::cell(r, "charName").to_string() } else { ch.to_string() },
                date: shape::cell(r, "d").get(..10).filter(|d| !d.starts_with('-')).unwrap_or("").to_string(),
                fame: shape::cell(r, "l").parse().unwrap_or(0),
            }
        })
        .filter(|c| c.film > 0)
        .collect())
}

/// People by name: articles about people in film.
///
/// Wikipedia doesn't count everybody in film among its film people (Hayao Miyazaki,
/// Hans Zimmer), so an article of that very name comes first.
pub fn people_named(q: &str, offset: i64) -> Result<(Vec<Film>, Option<i64>), String> {
    let of_name = || films_titled(&as_titles(q), false, DAY).map(|all| all.into_iter().find(|p| is_person(&p.overview)));
    let (own, found) = std::thread::scope(|s| {
        let own = s.spawn(|| if offset == 0 { of_name().ok().flatten() } else { None });
        let found = search(&format!("{q} articletopic:biography articletopic:films"), "relevance", offset, 30, "", DAY);
        (own.join().unwrap_or(None), found)
    });
    let (found, next) = match (found, &own) {
        (Err(_), Some(_)) => (Vec::new(), None),
        (found, _) => found?,
    };
    let mut all: Vec<Film> = found.into_iter().filter(|p| !p.wiki.starts_with("List of") && !p.overview.is_empty()).collect();
    if let Some(own) = own {
        all.retain(|p| p.id != own.id);
        all.insert(0, own);
    }
    Ok((all, next))
}

/// A name as an article could be called: as it was written, and with capitals.
pub fn as_titles(q: &str) -> Vec<String> {
    let q = q.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', " ");
    let small = ["of", "the", "and", "a", "an", "in", "on", "to", "for", "from", "at", "by", "with", "de", "la", "von", "van"];
    let capital = |w: &str| w.chars().next().map(|c| c.to_uppercase().chain(w.chars().skip(1)).collect::<String>()).unwrap_or_default();
    let big = q.split(' ').enumerate().map(|(i, w)| if i > 0 && small.contains(&w) { w.to_string() } else { capital(w) }).collect::<Vec<_>>().join(" ");
    let mut out = vec![q, big];
    out.dedup();
    out
}

/// Wikipedia's few words on somebody have the years they lived in: "Japanese animator
/// (born 1941)", "Japanese filmmaker (1910–1998)".
fn is_person(about: &str) -> bool {
    let Some((_, years)) = about.rsplit_once('(') else { return false };
    let years = years.trim_end_matches(')');
    let year = |s: &str| s.trim().len() == 4 && s.trim().bytes().all(|b| b.is_ascii_digit());
    years.starts_with("born ") || years.starts_with("died ") || years.split_once(['–', '-']).is_some_and(|(a, b)| year(a) && year(b))
}

#[cfg(test)]
mod names {
    #[test]
    fn somebody_is_told_from_a_film() {
        assert!(super::is_person("Japanese animator (born 1941)") && super::is_person("Japanese filmmaker (1910–1998)"));
        assert!(!super::is_person("1954 film by Akira Kurosawa") && !super::is_person("Song (live)"));
        assert_eq!(super::as_titles("hayao miyazaki"), ["hayao miyazaki", "Hayao Miyazaki"]);
        assert_eq!(super::as_titles("Lord of the Rings"), ["Lord of the Rings"]);
    }
}

// ── the week's most read ────────────────────────────────────────────────────

/// The films English Wikipedia's readers looked at most in the last week
/// (the days counted so far), with how many times.
pub fn most_read() -> Result<Vec<(Film, i64)>, String> {
    let today = chrono::Utc::now().date_naive();
    let mut views: HashMap<String, i64> = HashMap::new();
    let mut days = 0;
    for back in 1..=9 {
        if days >= 7 {
            break;
        }
        let d = today - chrono::Duration::days(back);
        let url = format!("https://wikimedia.org/api/rest_v1/metrics/pageviews/top/en.wikipedia/all-access/{}", d.format("%Y/%m/%d"));
        // yesterday may not be counted yet: kept briefly while it's missing
        let Ok(v) = wiki::rest(&url, MONTH) else { continue };
        let Some(arts) = v.at("items").as_array().and_then(|i| i.first()).map(|i| i.list("articles").to_vec()) else { continue };
        days += 1;
        for a in arts {
            let t = a.s("article");
            if t == "Main_Page" || t.contains(':') {
                continue;
            }
            *views.entry(t.replace('_', " ")).or_default() += a.i("views").unwrap_or(0);
        }
    }
    if views.is_empty() {
        return Err("Wikipedia's reading figures aren't to be had just now.".into());
    }
    let mut top: Vec<(String, i64)> = views.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1));
    top.truncate(250);
    let titles: Vec<String> = top.iter().map(|t| t.0.clone()).collect();
    let films = films_titled(&titles, true, DAY)?;
    let by: HashMap<String, i64> = top.into_iter().collect();
    let mut out: Vec<(Film, i64)> = films
        .into_iter()
        .filter(|f| {
            let d = f.overview.to_lowercase();
            !f.wiki.starts_with("List of") && !d.contains("series") && !d.contains("franchise") && !d.contains("list of")
        })
        .map(|f| {
            let n = by.get(&f.wiki).copied().unwrap_or(0);
            (f, n)
        })
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    Ok(out)
}

// ── what comes out when ─────────────────────────────────────────────────────

/// The films that come out between two days: anywhere first (`place` None),
/// or in a country (its item). Wikipedia's year categories give the films;
/// the query service, their days. (day, film), the best known first.
pub fn coming(from: NaiveDate, to: NaiveDate, place: Option<i64>) -> Result<Vec<(String, Film)>, String> {
    use chrono::Datelike;
    let today = chrono::Local::now().date_naive();
    let mut years: Vec<i32> = Vec::new();
    // a film first out last year can come out here this year
    let first = if place.is_some() { from.year() - 1 } else { from.year() };
    for y in first..=to.year() {
        years.push(y);
    }
    let mut ids: Vec<i64> = Vec::new();
    let mut cats = year_categories(years).0;
    if to >= today {
        cats.push_str("|Upcoming_films");
    }
    let mut offset = 0;
    let q = format!("incategory:{cats}");
    for _ in 0..16 {
        let off = offset.to_string();
        let mut p: Vec<(&str, &str)> = vec![("generator", "search"), ("gsrsearch", &q), ("gsrnamespace", "0"), ("gsrlimit", "500"), ("prop", "pageprops"), ("ppprop", "wikibase_item")];
        if offset > 0 {
            p.push(("gsroffset", &off));
        }
        let v = wiki::wikipedia(&p, DAY)?;
        for page in v.at("query").list("pages") {
            let id = shape::qid(page.at("pageprops").s("wikibase_item"));
            if id > 0 {
                ids.push(id);
            }
        }
        match shape::next_offset(&v) {
            Some(n) if n < 10_000 => offset = n,
            _ => break,
        }
    }
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let (a, b) = (format!("{from}T00:00:00Z"), format!("{to}T23:59:59Z"));
    let q = match place {
        Some(country) => format!(
            r#"SELECT ?film (MIN(?d) AS ?date) (SAMPLE(?links) AS ?l) (SAMPLE(?article) AS ?a) WHERE {{
  VALUES ?film {{ {} }}
  ?film p:P577 ?st . ?st psv:P577 ?v ; pq:P291 ?place . ?v wikibase:timeValue ?d ; wikibase:timePrecision ?prec .
  FILTER(?prec >= 11 && ?place IN (wd:Q{country}, wd:Q13780930))
  ?st wikibase:rank ?rank . FILTER(?rank != wikibase:DeprecatedRank)
  FILTER(?d >= "{a}"^^xsd:dateTime && ?d <= "{b}"^^xsd:dateTime)
  ?film wikibase:sitelinks ?links .
  ?article schema:about ?film ; schema:isPartOf {ENWIKI} .
}} GROUP BY ?film ORDER BY DESC(?l)"#,
            values(&ids)
        ),
        None => format!(
            r#"SELECT ?film (MIN(?d) AS ?date) (SAMPLE(?links) AS ?l) (SAMPLE(?article) AS ?a) WHERE {{
  VALUES ?film {{ {} }}
  ?film p:P577 ?st . ?st psv:P577 ?v . ?v wikibase:timeValue ?d ; wikibase:timePrecision ?prec .
  FILTER(?prec >= 11)
  ?st wikibase:rank ?rank . FILTER(?rank != wikibase:DeprecatedRank)
  ?film wikibase:sitelinks ?links .
  ?article schema:about ?film ; schema:isPartOf {ENWIKI} .
}} GROUP BY ?film HAVING (MIN(?d) >= "{a}"^^xsd:dateTime && MIN(?d) <= "{b}"^^xsd:dateTime) ORDER BY DESC(?l)"#,
            values(&ids)
        ),
    };
    let rows = wiki::query(&q, if to < today { WEEK } else { HOUR * 12 })?;
    let dated: Vec<(String, String, i64)> = rows
        .iter()
        .map(|r| (shape::cell(r, "date").get(..10).unwrap_or("").to_string(), shape::article_of(shape::cell(r, "a")), shape::cell(r, "l").parse().unwrap_or(0)))
        .filter(|(d, a, _)| !d.is_empty() && !a.is_empty())
        .take(120)
        .collect();
    let titles: Vec<String> = dated.iter().map(|x| x.1.clone()).collect();
    let films = films_titled(&titles, false, DAY)?;
    let by: HashMap<String, Film> = films.into_iter().map(|f| (f.wiki.clone(), f)).collect();
    Ok(dated
        .into_iter()
        .filter_map(|(d, a, fame)| {
            let mut f = by.get(&a).cloned()?;
            f.date = d.clone();
            f.year = d[..4].to_string();
            f.fame = fame;
            Some((d, f))
        })
        .collect())
}

// ── matching ────────────────────────────────────────────────────────────────

/// The film a title and year name (a file's, an Archive item's).
pub fn place(title: &str, year: i32) -> Result<Option<Film>, String> {
    if title.trim().is_empty() {
        return Ok(None);
    }
    let (found, _) = search(&format!("\"{}\" hastemplate:\"Infobox film\"", title.replace('"', "")), "relevance", 0, 10, "", MONTH)?;
    let near = |f: &Film| year == 0 || f.year.parse::<i32>().is_ok_and(|y| (y - year).abs() <= 1);
    let named = |f: &Film| shape::same_title(&f.title, title);
    // the same title and year; then the same title of no known year (asked);
    // then a film of that year by a near title
    if let Some(f) = found.iter().find(|f| named(f) && near(f) && !f.year.is_empty()) {
        return Ok(Some(f.clone()));
    }
    let unknown: Vec<i64> = found.iter().filter(|f| named(f) && f.year.is_empty()).map(|f| f.id).collect();
    if !unknown.is_empty() {
        let facts = facts(&unknown);
        if let Some(f) = found.iter().find(|f| unknown.contains(&f.id) && (year == 0 || facts.get(&f.id).and_then(|x| x.year.parse::<i32>().ok()).is_some_and(|y| (y - year).abs() <= 1))) {
            return Ok(Some(f.clone()));
        }
    }
    if year > 0 {
        return Ok(found.into_iter().find(|f| f.year.parse::<i32>().is_ok_and(|y| y == year)));
    }
    Ok(None)
}

/// Archive items that Wikidata ties to films: item → film.
pub fn films_of_archive(items: &[String]) -> HashMap<String, i64> {
    if items.is_empty() {
        return HashMap::new();
    }
    let vals = items.iter().map(|i| format!("\"{}\"", i.replace(['"', '\\'], ""))).collect::<Vec<_>>().join(" ");
    let q = format!("SELECT ?ia ?film WHERE {{ VALUES ?ia {{ {vals} }} ?film wdt:P724 ?ia . }}");
    let Ok(rows) = wiki::query(&q, WEEK) else { return HashMap::new() };
    rows.iter().map(|r| (shape::cell(r, "ia").to_string(), shape::qid(shape::cell(r, "film")))).filter(|x| x.1 > 0).collect()
}

#[cfg(test)]
mod live {
    // goes to the internet (Wikipedia, Wikidata, the query service), slowly:
    // cargo test --bin tubcal-desktop films::lookup::live -- --ignored --nocapture --test-threads 1
    use super::*;

    fn t<T>(what: &str, f: impl FnOnce() -> T) -> T {
        let at = std::time::Instant::now();
        let r = f();
        println!("── {what}: {:.1}s", at.elapsed().as_secs_f64());
        r
    }

    #[test]
    #[ignore]
    fn a_film_from_end_to_end() {
        let (found, next) = t("films named Psycho", || films_named("Psycho", 0).unwrap());
        for f in found.iter().take(4) {
            println!("  Q{} {} ({}) by {} · {}", f.id, f.title, f.year, f.maker, f.wiki);
        }
        println!("  next {next:?}");
        let e = t("Psycho's record", || record(163038).unwrap());
        let names = t("the names it needs", || labels(&shape::names_needed(&e)));
        let d = shape::details(163038, &e, &names);
        println!("  {} {} {}m by {} · cast {} · crew {} · {:?} · {:?} · trailer {}", d.film.title, d.film.date, d.film.minutes, d.film.maker, d.cast.len(), d.crew.len(), d.certificates, d.scores, d.trailer);
        let a = t("its article", || article(&d.film.wiki).unwrap());
        println!("  {} parts, picture {}", a.parts.len(), a.picture);
        println!("  plot: {:.100}", shape::section(&a.parts, &["Plot"], &["plot"]).unwrap_or("none"));
        let st = t("its stills", || stills(&d.film.wiki, &a.picture));
        println!("  {} stills: {:?}", st.len(), st.first());
        let like = t("like it", || like_it(163038));
        println!("  {:?}", &like[..like.len().min(8)]);
        let fx = t("facts of five", || facts(&[163038, 103474, 47703, 1990792, 165713]));
        for (id, f) in &fx {
            println!("  Q{id}: {} {} {}m {:?} {:?}", f.date, f.year, f.minutes, f.directors, f.genres);
        }
    }

    #[test]
    #[ignore]
    fn sets_people_and_lists() {
        let s = t("Alien's series", || series(1990792).unwrap());
        println!("  {:?}", s);
        let named = t("series named Toy Story", || series_named("Toy Story").unwrap());
        println!("  {:?}", &named[..named.len().min(4)]);
        let (fs, next, total) = t("Studio Ghibli's films", || films_with("P272", 182950, "incoming_links_desc", 0).unwrap());
        println!("  {} of {total}, next {next:?}: {:?}", fs.len(), fs.iter().take(5).map(|f| &f.title).collect::<Vec<_>>());
        let w = t("Hitchcock's films", || filmography(7374).unwrap());
        println!("  {} credits, first {:?}", w.len(), w.first());
        let (p, _) = t("people named Kubrick", || people_named("Kubrick", 0).unwrap());
        println!("  {:?}", p.iter().take(4).map(|x| (&x.title, &x.overview)).collect::<Vec<_>>());
        let pl = t("Detour (1945)", || place("Detour", 1945).unwrap());
        println!("  {:?}", pl.map(|f| (f.id, f.title, f.year)));
        let ia = t("the Archive's Night of the Living Dead", || films_of_archive(&["night_of_the_living_dead".to_string()]));
        println!("  {ia:?}");
        let old = t("TMDB 539 (Psycho)", || item_for_tmdb(539));
        println!("  {old:?}");
    }

    #[test]
    #[ignore]
    fn this_weeks_films() {
        let top = t("the week's most read", || most_read().unwrap());
        for (f, n) in top.iter().take(10) {
            println!("  {n} {} ({}) {}", f.title, f.year, f.overview);
        }
        let today = chrono::Local::now().date_naive();
        let here = t("out in the UK these four weeks", || coming(today - chrono::Duration::days(28), today, Some(145)).unwrap());
        println!("  {}: {:?}", here.len(), here.iter().take(6).map(|(d, f)| (d, &f.title)).collect::<Vec<_>>());
        let any = t("out anywhere these two weeks to come", || coming(today, today + chrono::Duration::days(13), None).unwrap());
        println!("  {}: {:?}", any.len(), any.iter().take(6).map(|(d, f)| (d, &f.title)).collect::<Vec<_>>());
        let (dec, next) = t("the 1970s, best known", || {
            let (cats, asked) = year_categories(1970..=1979);
            search(&format!("incategory:{cats}"), "incoming_links_desc", 0, 40, &asked, DAY).unwrap()
        });
        println!("  {} next {next:?}: {:?}", dec.len(), dec.iter().take(6).map(|f| (&f.title, &f.year)).collect::<Vec<_>>());
        let (h, _) = t("horror of the 1970s", || {
            let (cats, asked) = year_categories(1970..=1979);
            search(&format!("incategory:{cats} \"horror film\""), "incoming_links_desc", 0, 40, &asked, DAY).unwrap()
        });
        println!("  {:?}", h.iter().take(6).map(|f| (&f.title, &f.year)).collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod live_calendar {
    #[test]
    #[ignore]
    fn the_calendar_both_ways() {
        let today = chrono::Local::now().date_naive();
        for (what, from, to, place) in [
            ("US, two weeks to come", today, today + chrono::Duration::days(13), Some(30)),
            ("US, two weeks gone", today - chrono::Duration::days(14), today, Some(30)),
            ("anywhere, two weeks gone", today - chrono::Duration::days(14), today, None),
        ] {
            let got = super::coming(from, to, place).unwrap();
            println!("{what}: {} {:?}", got.len(), got.iter().take(8).map(|(d, f)| (d, &f.title)).collect::<Vec<_>>());
        }
    }
}

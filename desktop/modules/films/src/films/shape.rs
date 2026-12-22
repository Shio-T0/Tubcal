//! Wikipedia's and Wikidata's answers, read into what the pages need. Pure
//! functions only: they're tested here against answers shaped as the two
//! document them.
//!
//! A film is its Wikidata item (the number of its Q id); its words and its
//! poster are English Wikipedia's article on it, when it has one.

use crate::api::Get;
use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use serde_json::Value;
use std::collections::HashMap;

/// A film as any list carries it.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Film {
    /// A Wikidata item (positive) or an IMDb title from movie_api (negative).
    pub id: i64,
    pub title: String,
    /// English Wikipedia's article on it ("" none).
    pub wiki: String,
    pub year: String,
    /// "1960-06-16", when the day is known.
    pub date: String,
    /// Addresses of pictures.
    pub poster: String,
    pub still: String,
    /// Wikipedia's line about it, or more.
    pub overview: String,
    /// Who directed it.
    pub maker: String,
    pub minutes: i64,
    pub genres: Vec<String>,
    /// From a list about you: your rating (1–10, 0 none).
    pub mine: f64,
    /// How well known it is (its Wikipedias, or its readers), for an order.
    pub fame: i64,
}

/// "Q163038" (or an entity's address) → 163038.
pub fn qid(s: &str) -> i64 {
    let s = s.rsplit('/').next().unwrap_or(s);
    s.strip_prefix('Q').and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// An article's title from its address: ".../wiki/Psycho_(1960_film)" → "Psycho (1960 film)".
pub fn article_of(url: &str) -> String {
    let tail = url.rsplit("/wiki/").next().unwrap_or("");
    url::form_urlencoded::parse(format!("x={}", tail.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.replace('_', " "))
        .unwrap_or_default()
}

/// An article's address.
pub fn article_url(title: &str) -> String {
    let t = title.replace(' ', "_");
    let enc: String = url::form_urlencoded::byte_serialize(t.as_bytes()).collect();
    format!("https://en.wikipedia.org/wiki/{}", enc.replace("%2F", "/").replace("%3A", ":").replace("%28", "(").replace("%29", ")").replace("%2C", ","))
}

/// A title without its disambiguation: "Psycho (1960 film)" → "Psycho".
pub fn plain_title(t: &str) -> String {
    let t = t.trim();
    if let Some(open) = t.rfind(" (") {
        let inside = &t[open + 2..];
        if inside.ends_with(')') && (inside.contains("film") || inside.contains("movie")) {
            return t[..open].trim().to_string();
        }
    }
    t.to_string()
}

fn year_word(w: &str) -> Option<i32> {
    let w = w.trim_matches(|c: char| !c.is_ascii_digit());
    (w.len() == 4).then(|| w.parse::<i32>().ok()).flatten().filter(|y| (1870..2100).contains(y))
}

/// The year a page's title, categories or description give it.
pub fn year_of(title: &str, description: &str, categories: &[String]) -> String {
    for c in categories {
        // "Category:1960 films"
        let name = c.trim_start_matches("Category:");
        if let Some(y) = name.strip_suffix(" films").and_then(year_word) {
            return y.to_string();
        }
    }
    if let Some(open) = title.rfind(" (") {
        if let Some(y) = title[open..].split_whitespace().find_map(year_word) {
            return y.to_string();
        }
    }
    description.split_whitespace().next().and_then(year_word).map(|y| y.to_string()).unwrap_or_default()
}

/// Who a description says made it: "1960 film by Billy Wilder" → "Billy Wilder".
pub fn maker_of(description: &str) -> String {
    let d = description.trim();
    let lower = d.to_lowercase();
    if !(lower.contains("film") || lower.contains("movie") || lower.contains("documentary") || lower.contains("opera") || lower.contains("comedy") || lower.contains("drama")) {
        return String::new();
    }
    match lower.rfind(" by ") {
        Some(i) => d[i + 4..].trim().trim_end_matches('.').to_string(),
        None => String::new(),
    }
}

/// A film from a page of Wikipedia's answer (generator=search or titles=,
/// with pageimages, pageprops, description and categories).
pub fn film_from_page(p: &Value) -> Film {
    let title = p.s("title").to_string();
    let description = p.s("description").to_string();
    let categories: Vec<String> = p.list("categories").iter().map(|c| c.s("title").to_string()).collect();
    Film {
        id: qid(p.at("pageprops").s("wikibase_item")),
        title: plain_title(&title),
        year: year_of(&title, &description, &categories),
        maker: maker_of(&description),
        poster: p.at("thumbnail").s("source").to_string(),
        overview: description,
        wiki: title,
        ..Default::default()
    }
}

/// The films of an answer, in its order, leaving out pages that aren't items.
pub fn films_of(v: &Value) -> Vec<Film> {
    let mut pages: Vec<&Value> = v.at("query").list("pages").iter().collect();
    pages.sort_by_key(|p| p.i("index").unwrap_or(i64::MAX));
    pages.into_iter().map(film_from_page).filter(|f| f.id > 0 && !f.title.is_empty()).collect()
}

/// What `continue` says to ask for next (a search's offset), if anything.
pub fn next_offset(v: &Value) -> Option<i64> {
    v.at("continue").i("gsroffset").or_else(|| v.at("continue").i("sroffset"))
}

// ── Wikidata's records ──────────────────────────────────────────────────────

/// The statements of a property worth reading: the preferred ones when there
/// are any, else all but the deprecated.
pub fn statements<'a>(e: &'a Value, p: &str) -> Vec<&'a Value> {
    let all = e.at("claims").list(p);
    let preferred: Vec<&Value> = all.iter().filter(|s| s.s("rank") == "preferred").collect();
    if !preferred.is_empty() {
        return preferred;
    }
    all.iter().filter(|s| s.s("rank") != "deprecated").collect()
}

fn snak_value(snak: &Value) -> &Value {
    snak.at("datavalue").at("value")
}

/// An item a snak names, 0 for none.
fn snak_item(snak: &Value) -> i64 {
    let v = snak_value(snak);
    v.i("numeric-id").unwrap_or_else(|| qid(v.s("id")))
}

fn snak_text(snak: &Value) -> String {
    let v = snak_value(snak);
    match v {
        Value::String(s) => s.clone(),
        _ => v.s("text").to_string(),
    }
}

pub fn items(e: &Value, p: &str) -> Vec<i64> {
    let mut out = Vec::new();
    for s in statements(e, p) {
        let id = snak_item(s.at("mainsnak"));
        if id > 0 && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

pub fn texts(e: &Value, p: &str) -> Vec<String> {
    statements(e, p).iter().map(|s| snak_text(s.at("mainsnak"))).filter(|s| !s.is_empty()).collect()
}

pub fn text(e: &Value, p: &str) -> String {
    texts(e, p).into_iter().next().unwrap_or_default()
}

pub fn qualifier_items(s: &Value, p: &str) -> Vec<i64> {
    s.at("qualifiers").list(p).iter().map(snak_item).filter(|i| *i > 0).collect()
}

pub fn qualifier_text(s: &Value, p: &str) -> String {
    s.at("qualifiers").list(p).iter().map(snak_text).find(|t| !t.is_empty()).unwrap_or_default()
}

/// A time as Wikidata writes it: ("1960-06-16", 11). Precision 11 is a day,
/// 10 a month, 9 a year.
pub fn time_of(snak: &Value) -> Option<(String, i64)> {
    let v = snak_value(snak);
    let t = v.s("time").trim_start_matches('+');
    let precision = v.i("precision").unwrap_or(9);
    let date = t.get(..10)?;
    if date.starts_with('-') {
        return None;
    }
    Some((date.to_string(), precision))
}

/// A day a film came out, and where (country items; none: anywhere).
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub date: String,
    pub precision: i64,
    pub places: Vec<i64>,
}

pub fn releases(e: &Value) -> Vec<Release> {
    let mut out: Vec<Release> = e
        .at("claims")
        .list("P577")
        .iter()
        .filter(|s| s.s("rank") != "deprecated")
        .filter_map(|s| {
            let (date, precision) = time_of(s.at("mainsnak"))?;
            Some(Release { date, precision, places: qualifier_items(s, "P291") })
        })
        .collect();
    out.sort_by(|a, b| a.date.cmp(&b.date));
    out
}

/// The first day it came out anywhere (the year, if no day is known).
pub fn first_release(r: &[Release]) -> Option<&Release> {
    r.iter().filter(|x| x.precision >= 11).min_by(|a, b| a.date.cmp(&b.date)).or_else(|| r.iter().min_by(|a, b| a.date.cmp(&b.date)))
}

/// A quantity: (amount, unit item).
pub fn quantities<'a>(e: &'a Value, p: &str) -> Vec<(f64, i64, &'a Value)> {
    statements(e, p)
        .into_iter()
        .filter_map(|s| {
            let v = snak_value(s.at("mainsnak"));
            let amount: f64 = v.s("amount").trim_start_matches('+').parse().ok()?;
            Some((amount, qid(v.s("unit")), s))
        })
        .collect()
}

pub const HOUR: i64 = 25235;
pub const SECOND: i64 = 11574;

/// How long it runs, in minutes, from its durations (the longest cut that
/// isn't a director's or an extended one is hard to tell: the first).
pub fn minutes_of(e: &Value) -> i64 {
    for (amount, unit, _) in quantities(e, "P2047") {
        let m = match unit {
            HOUR => amount * 60.0,
            SECOND => amount / 60.0,
            _ => amount,
        };
        if m >= 1.0 {
            return m.round() as i64;
        }
    }
    0
}

/// A sum of money with its currency, in words: "$1.2 million".
pub fn money_of(amount: f64, currency: i64) -> String {
    let sign = match currency {
        4917 => "$",
        4916 => "€",
        25224 => "£",
        8146 => "¥",
        80524 => "₹",
        _ => "",
    };
    let n = amount.round() as i64;
    let words = money(n);
    if sign.is_empty() {
        words.trim_start_matches('$').to_string()
    } else {
        words.replacen('$', sign, 1)
    }
}

/// A label for every item named, and its article.
#[derive(Clone, Default, Debug)]
pub struct Label {
    pub name: String,
    pub wiki: String,
    pub description: String,
}

/// Labels from a wbgetentities answer (labels, descriptions, sitelinks).
pub fn labels_of(v: &Value) -> HashMap<i64, Label> {
    let mut out = HashMap::new();
    if let Some(m) = v.get("entities").and_then(Value::as_object) {
        for (k, e) in m {
            let id = qid(k);
            if id == 0 {
                continue;
            }
            out.insert(
                id,
                Label {
                    name: e.at("labels").at("en").s("value").to_string(),
                    wiki: e.at("sitelinks").at("enwiki").s("title").to_string(),
                    description: e.at("descriptions").at("en").s("value").to_string(),
                },
            );
        }
    }
    out
}

/// The items a film's record names that the page shows by name.
pub fn names_needed(e: &Value) -> Vec<i64> {
    const PROPS: [&str; 31] = [
        "P57", "P58", "P161", "P162", "P1431", "P344", "P1040", "P86", "P2554", "P3174", "P2515", "P1877", "P2438", "P136", "P272", "P750", "P495", "P364",
        "P179", "P144", "P921", "P840", "P915", "P1657", "P2629", "P1981", "P3156", "P462", "P155", "P156", "P275",
    ];
    let mut out: Vec<i64> = Vec::new();
    for p in PROPS {
        for s in statements(e, p).into_iter().take(if p == "P161" { 40 } else { 12 }) {
            let id = snak_item(s.at("mainsnak"));
            if id > 0 && !out.contains(&id) {
                out.push(id);
            }
            for q in ["P453", "P447", "P459"] {
                for id in qualifier_items(s, q) {
                    if !out.contains(&id) {
                        out.push(id);
                    }
                }
            }
        }
    }
    for s in statements(e, "P444") {
        for q in ["P447", "P459"] {
            for id in qualifier_items(s, q) {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
    }
    for s in e.at("claims").list("P577") {
        for id in qualifier_items(s, "P291") {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    for s in statements(e, "P166").into_iter().take(12) {
        let id = snak_item(s.at("mainsnak"));
        if id > 0 && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

// ── one film in full ────────────────────────────────────────────────────────

#[derive(Clone, Default, Debug)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub role: String,
    /// Their article, for their face.
    pub wiki: String,
    pub face: String,
}

#[derive(Clone, Default, Debug)]
pub struct Details {
    pub film: Film,
    /// Its title in its own language, when that's another.
    pub original: String,
    pub releases: Vec<Release>,
    /// The names of the places in `releases`.
    pub places: HashMap<i64, String>,
    pub genres: Vec<(i64, String)>,
    pub companies: Vec<(i64, String)>,
    pub distributors: Vec<String>,
    pub countries: Vec<String>,
    pub languages: Vec<String>,
    pub series: Vec<(i64, String)>,
    pub based_on: Vec<(i64, String, String)>,
    pub subjects: Vec<(i64, String)>,
    pub set_in: Vec<String>,
    pub filmed_in: Vec<String>,
    pub follows: Option<(i64, String)>,
    pub followed_by: Option<(i64, String)>,
    pub budget: String,
    pub box_office: String,
    /// The certificate in a country: (country item, certificate).
    pub certificates: Vec<(i64, String)>,
    /// The movie catalogue does not specify a country for its certificate.
    pub catalogue_certificate: String,
    pub streams: Vec<super::movie_api::Stream>,
    /// What critics' sites make of it: (site, score).
    pub scores: Vec<(String, String)>,
    pub awards: Vec<String>,
    pub nominations: usize,
    pub colour: String,
    pub cast: Vec<Person>,
    /// The end credits: a role, and who did it, in the order credits run.
    pub crew: Vec<(String, Vec<Person>)>,
    pub imdb: String,
    pub letterboxd: String,
    pub tmdb: String,
    pub rotten: String,
    pub metacritic: String,
    pub homepage: String,
    pub archive: Vec<String>,
    pub trailer: String,
    /// Why it may be shown freely, in words (`free_words`); empty: Wikidata
    /// doesn't say it may. Set by whoever knows where you are.
    pub free: String,
}

/// Countries' certificate properties: which country each is for.
pub const CERTIFICATES: [(&str, i64); 4] = [("P1657", 30), ("P2629", 145), ("P1981", 183), ("P3156", 408)];

/// A film's record (with the names of the items it names) into its page.
pub fn details(id: i64, e: &Value, names: &HashMap<i64, Label>) -> Details {
    let name = |id: i64| names.get(&id).map(|l| l.name.clone()).filter(|n| !n.is_empty()).unwrap_or_default();
    let named = |p: &str, most: usize| -> Vec<(i64, String)> {
        items(e, p).into_iter().map(|i| (i, name(i))).filter(|(_, n)| !n.is_empty()).take(most).collect()
    };
    let label = e.at("labels").at("en").s("value").to_string();
    let wiki = e.at("sitelinks").at("enwiki").s("title").to_string();
    let rel = releases(e);
    let first = first_release(&rel).cloned();
    let people = |p: &str, most: usize| -> Vec<Person> {
        let mut out: Vec<Person> = Vec::new();
        for s in statements(e, p) {
            let pid = snak_item(s.at("mainsnak"));
            if pid == 0 || out.iter().any(|x| x.id == pid) {
                continue;
            }
            let n = name(pid);
            if n.is_empty() {
                continue;
            }
            let role = qualifier_items(s, "P453").into_iter().map(name).find(|x| !x.is_empty()).unwrap_or_else(|| qualifier_text(s, "P4633"));
            out.push(Person { id: pid, name: n, role, wiki: names.get(&pid).map(|l| l.wiki.clone()).unwrap_or_default(), face: String::new() });
            if out.len() >= most {
                break;
            }
        }
        out
    };
    const CREDITS: [(&str, &[&str]); 11] = [
        ("Directed by", &["P57"]),
        ("Written by", &["P58"]),
        ("After a work by", &["P1877"]),
        ("Produced by", &["P162"]),
        ("Executive producers", &["P1431"]),
        ("Director of photography", &["P344"]),
        ("Edited by", &["P1040"]),
        ("Music by", &["P86"]),
        ("Production design", &["P2554"]),
        ("Art direction", &["P3174"]),
        ("Costume design", &["P2515"]),
    ];
    let mut crew = Vec::new();
    for (role, props) in CREDITS {
        let mut ps: Vec<Person> = Vec::new();
        for p in props {
            for x in people(p, 8) {
                if !ps.iter().any(|y| y.id == x.id) {
                    ps.push(x);
                }
            }
        }
        if !ps.is_empty() {
            crew.push((role.to_string(), ps));
        }
    }
    let narrator = people("P2438", 3);
    if !narrator.is_empty() {
        crew.push(("Narrated by".into(), narrator));
    }
    let directors = names_of(&crew.iter().find(|c| c.0 == "Directed by").map(|c| c.1.clone()).unwrap_or_default());
    let genres = named("P136", 8);
    let minutes = minutes_of(e);
    let title_here = if wiki.is_empty() { label.clone() } else { plain_title(&wiki) };
    let original = statements(e, "P1476")
        .into_iter()
        .map(|s| snak_value(s.at("mainsnak")))
        .filter(|v| v.s("language") != "en")
        .map(|v| v.s("text").to_string())
        .find(|t| !t.is_empty() && !same_title(t, &title_here))
        .unwrap_or_default();
    let budget = quantities(e, "P2130").first().map(|(a, u, _)| money_of(*a, *u)).unwrap_or_default();
    // box office: the biggest figure (the world's, usually, beside a
    // country's or a first weekend's)
    let box_office = quantities(e, "P2142")
        .into_iter()
        .filter(|(_, u, _)| *u == 4917)
        .map(|(a, u, _)| (a, u))
        .fold(None::<(f64, i64)>, |best, x| if best.is_none_or(|b| x.0 > b.0) { Some(x) } else { best })
        .map(|(a, u)| money_of(a, u))
        .or_else(|| quantities(e, "P2142").first().map(|(a, u, _)| money_of(*a, *u)))
        .unwrap_or_default();
    let mut certificates = Vec::new();
    for (p, country) in CERTIFICATES {
        if let Some(c) = items(e, p).into_iter().map(name).find(|n| !n.is_empty()) {
            certificates.push((country, certificate_words(&c)));
        }
    }
    // a score per site (and way of scoring), the latest
    let mut scores: Vec<(String, String, String)> = Vec::new();
    for s in statements(e, "P444") {
        let value = snak_text(s.at("mainsnak"));
        if value.is_empty() {
            continue;
        }
        let by = qualifier_items(s, "P447").into_iter().map(name).find(|n| !n.is_empty()).unwrap_or_default();
        if by.is_empty() {
            continue;
        }
        let how = qualifier_items(s, "P459").into_iter().map(name).find(|n| !n.is_empty()).unwrap_or_default();
        let when = s.at("qualifiers").list("P585").first().and_then(time_of).map(|t| t.0).unwrap_or_default();
        // "Rotten Tomatoes" and "Rotten Tomatoes average of rated reviews": "Rotten Tomatoes, average of rated reviews"
        let how = how.to_lowercase();
        let how = how.strip_prefix(&by.to_lowercase()).unwrap_or(&how).trim().to_string();
        let site = if how.is_empty() { by } else { format!("{by}, {how}") };
        match scores.iter_mut().find(|x| x.0 == site) {
            Some(x) if when >= x.2 => {
                x.1 = value;
                x.2 = when;
            }
            Some(_) => {}
            None => scores.push((site, value, when)),
        }
    }
    let awards: Vec<String> = items(e, "P166").into_iter().map(name).filter(|n| !n.is_empty()).take(10).collect();
    let based_on: Vec<(i64, String, String)> = items(e, "P144")
        .into_iter()
        .filter_map(|i| names.get(&i).filter(|l| !l.name.is_empty()).map(|l| (i, l.name.clone(), l.description.clone())))
        .take(4)
        .collect();
    let one = |p: &str| named(p, 1).into_iter().next();
    Details {
        film: Film {
            id,
            title: title_here,
            wiki,
            year: first.as_ref().map(|r| r.date[..4].to_string()).unwrap_or_default(),
            date: first.as_ref().filter(|r| r.precision >= 11).map(|r| r.date.clone()).unwrap_or_default(),
            maker: directors,
            minutes,
            genres: genres.iter().map(|g| g.1.clone()).collect(),
            ..Default::default()
        },
        original,
        places: rel.iter().flat_map(|r| r.places.iter()).map(|p| (*p, name(*p))).filter(|(_, n)| !n.is_empty()).collect(),
        releases: rel,
        genres,
        companies: named("P272", 6),
        distributors: named("P750", 4).into_iter().map(|x| x.1).collect(),
        countries: named("P495", 6).into_iter().map(|x| x.1).collect(),
        languages: named("P364", 6).into_iter().map(|x| x.1).collect(),
        series: named("P179", 3),
        based_on,
        subjects: named("P921", 16),
        set_in: named("P840", 6).into_iter().map(|x| x.1).collect(),
        filmed_in: named("P915", 6).into_iter().map(|x| x.1).collect(),
        follows: one("P155"),
        followed_by: one("P156"),
        budget,
        box_office,
        certificates,
        scores: scores.into_iter().map(|(a, b, _)| (a, b)).collect(),
        awards,
        nominations: statements(e, "P1411").len(),
        colour: named("P462", 2).into_iter().map(|x| x.1).collect::<Vec<_>>().join(", "),
        cast: people("P161", 40),
        crew,
        imdb: text(e, "P345"),
        letterboxd: text(e, "P6127"),
        tmdb: text(e, "P4947"),
        rotten: text(e, "P1258"),
        metacritic: text(e, "P1712"),
        homepage: text(e, "P856"),
        archive: texts(e, "P724"),
        trailer: texts(e, "P1651").into_iter().find(|k| k.len() == 11 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or_default(),
        free: String::new(),
        catalogue_certificate: String::new(),
        streams: Vec::new(),
    }
}

/// "MPA rating PG-13" → "PG-13"; "BBFC 15" → "15".
fn certificate_words(label: &str) -> String {
    let l = label.trim();
    for lead in ["Motion Picture Association film rating ", "MPA rating ", "MPAA rating ", "BBFC ", "FSK ", "Australian Classification "] {
        if let Some(rest) = l.strip_prefix(lead) {
            return rest.trim().to_string();
        }
    }
    l.split_whitespace().last().unwrap_or(l).trim_matches(|c| c == '(' || c == ')').to_string()
}

/// Copyright status "public domain", and the country the Internet Archive
/// is in.
const PUBLIC_DOMAIN: i64 = 19652;
const UNITED_STATES: i64 = 30;

/// Whether Wikidata says a film may be shown freely where you are, and why,
/// in words. It's in the public domain (copyright status, with no country
/// named or with `country`, else the United States, among them), under a
/// Creative Commons licence (`names` holds the licences' names), or out more
/// than 95 years (the United States' term). What an upload on the Internet
/// Archive says of itself isn't enough: anyone can mark anything public domain.
pub fn free_words(e: &Value, names: &HashMap<i64, Label>, country: i64, this_year: i32) -> Option<String> {
    let here = if country > 0 { country } else { UNITED_STATES };
    let public = statements(e, "P6216").iter().any(|s| {
        snak_item(s.at("mainsnak")) == PUBLIC_DOMAIN && {
            let where_ = qualifier_items(s, "P1001");
            where_.is_empty() || where_.contains(&here)
        }
    });
    if public {
        return Some("In the public domain".into());
    }
    let open = items(e, "P275").iter().filter_map(|l| names.get(l)).any(|l| {
        let n = l.name.to_ascii_lowercase();
        n.contains("creative commons") || n.contains("cc0")
    });
    if open {
        return Some("Free under a Creative Commons licence".into());
    }
    let year: i32 = first_release(&releases(e)).and_then(|r| r.date.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0);
    if year > 1880 && year <= this_year - 96 {
        return Some(format!("In the public domain: released in {year}"));
    }
    None
}

/// Names in the order a text mentions them by their whole names, counting
/// first from where it says who stars ("stars", "starring"), then before
/// that; those it doesn't mention keep their order after them. An article's
/// opening names a film's stars in billing order, which Wikidata doesn't keep.
pub fn by_mention<T>(items: &mut [T], text: &str, name: impl Fn(&T) -> &str) {
    let from = text.find(" star").unwrap_or(0);
    let at = |n: &str| -> usize {
        if n.is_empty() {
            return usize::MAX;
        }
        match text[from..].find(n) {
            Some(i) => i,
            None => text.find(n).map(|i| text.len() + i).unwrap_or(usize::MAX),
        }
    };
    items.sort_by_key(|x| at(name(x)));
}

/// "A", "A and B", "A, B and C".
pub fn names(n: &[String]) -> String {
    match n.len() {
        0 => String::new(),
        1 => n[0].clone(),
        _ => format!("{} and {}", n[..n.len() - 1].join(", "), n[n.len() - 1]),
    }
}

pub fn names_of(people: &[Person]) -> String {
    names(&people.iter().map(|p| p.name.clone()).collect::<Vec<_>>())
}

// ── an article ──────────────────────────────────────────────────────────────

/// An article's plain text (extracts, explaintext, exsectionformat=wiki) in
/// its parts: ("", the lead), ("Plot", …), ("Reception", …). A part's own
/// subheadings stay in it as lines of their own.
pub fn sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![(String::new(), String::new())];
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("== ") && t.ends_with(" ==") && !t.starts_with("===") {
            out.push((t.trim_matches('=').trim().to_string(), String::new()));
            continue;
        }
        let body = &mut out.last_mut().unwrap().1;
        if t.starts_with("===") && t.ends_with('=') {
            let h = t.trim_matches('=').trim();
            if !h.is_empty() {
                let kept = body.trim_end().len();
                body.truncate(kept);
                if !body.is_empty() {
                    body.push_str("\n\n");
                }
                body.push_str(h);
                body.push_str("\n\n");
            }
            continue;
        }
        if t.is_empty() {
            if !body.ends_with("\n\n") && !body.is_empty() {
                body.push_str("\n\n");
            }
            continue;
        }
        if !body.is_empty() && !body.ends_with('\n') {
            body.push_str("\n\n");
        }
        body.push_str(t);
    }
    out.into_iter().map(|(h, b)| (h, b.trim().to_string())).filter(|(h, b)| !b.is_empty() || h.is_empty()).collect()
}

/// The part of an article whose heading is one of `names` (or holds one of `words`).
pub fn section<'a>(parts: &'a [(String, String)], names: &[&str], words: &[&str]) -> Option<&'a str> {
    parts
        .iter()
        .find(|(h, _)| names.iter().any(|n| h.eq_ignore_ascii_case(n)))
        .or_else(|| parts.iter().find(|(h, _)| !h.is_empty() && words.iter().any(|w| h.to_lowercase().contains(w))))
        .map(|(_, b)| b.as_str())
        .filter(|b| !b.is_empty())
}

/// The pictures in an article worth showing as stills: photographs, wider
/// than tall, not its poster. (address, width, height)
pub fn stills_of(v: &Value, poster: &str) -> Vec<(String, i64, i64)> {
    let poster_file = file_of(poster);
    let mut out = Vec::new();
    let mut pages: Vec<&Value> = v.at("query").list("pages").iter().collect();
    pages.sort_by_key(|p| p.s("title").to_string());
    for p in pages {
        let Some(info) = p.list("imageinfo").first() else { continue };
        let mime = info.s("mime");
        if mime != "image/jpeg" && mime != "image/png" && mime != "image/webp" {
            continue;
        }
        let (w, h) = (info.i("width").unwrap_or(0), info.i("height").unwrap_or(0));
        if w < 320 || h < 180 || w * 10 < h * 12 {
            continue;
        }
        let name = p.s("title").trim_start_matches("File:").to_lowercase();
        if name.contains("logo") || name.contains("poster") || name.contains("signature") || name.contains("icon") || name.contains("map") || name.contains("chart") {
            continue;
        }
        let url = if info.s("thumburl").is_empty() { info.s("url") } else { info.s("thumburl") };
        if url.is_empty() || (!poster_file.is_empty() && file_of(url) == poster_file) {
            continue;
        }
        out.push((url.to_string(), w, h));
    }
    out
}

/// A Commons file's name from its address (thumbnail or original).
fn file_of(url: &str) -> String {
    let parts: Vec<&str> = url.split('/').collect();
    if let Some(i) = parts.iter().position(|p| *p == "thumb") {
        return parts.get(i + 3).map(|s| s.to_lowercase()).unwrap_or_default();
    }
    parts.last().map(|s| s.to_lowercase()).unwrap_or_default()
}

// ── the query service's rows ────────────────────────────────────────────────

/// A value of a row: `row.name.value`.
pub fn cell<'a>(row: &'a Value, name: &str) -> &'a str {
    row.at(name).s("value")
}

/// A film's few facts, from a query over many (see `lookup::facts`).
#[derive(Clone, Default, Debug, serde::Serialize, serde::Deserialize)]
pub struct Facts {
    pub date: String,
    pub year: String,
    pub minutes: i64,
    pub directors: Vec<String>,
    pub genres: Vec<String>,
    pub wiki: String,
    pub fame: i64,
}

pub fn facts_rows(rows: &[Value]) -> Vec<(i64, Facts)> {
    rows.iter()
        .filter_map(|r| {
            let id = qid(cell(r, "film"));
            if id == 0 {
                return None;
            }
            // "d": the first day it came out, known to the day; "y": any date
            let d = cell(r, "d");
            let y = if d.is_empty() { cell(r, "y") } else { d };
            let split = |s: &str| -> Vec<String> {
                let mut v: Vec<String> = s.split('|').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect();
                v.dedup();
                v
            };
            Some((
                id,
                Facts {
                    date: d.get(..10).unwrap_or("").to_string(),
                    year: y.get(..4).filter(|y| !y.starts_with('-')).unwrap_or("").to_string(),
                    minutes: cell(r, "m").parse::<f64>().map(|m| (m / 60.0).round() as i64).unwrap_or(0),
                    directors: split(cell(r, "dirs")),
                    genres: split(cell(r, "genres")),
                    wiki: article_of(cell(r, "a")),
                    fame: cell(r, "l").parse().unwrap_or(0),
                },
            ))
        })
        .collect()
}

/// A film's kinds, shorter: "science fiction film" → "Science fiction".
pub fn genre_word(g: &str) -> String {
    let g = g.trim().trim_end_matches(" film").trim_end_matches(" films").trim_end_matches(" movie");
    let mut c = g.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

// ── words ───────────────────────────────────────────────────────────────────

/// "1h 56m", "48m".
pub fn runtime(minutes: i64) -> String {
    if minutes <= 0 {
        return String::new();
    }
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// When a film of `minutes` started at `now` ends: "22:41", or "00:12 tomorrow".
pub fn ends_at(minutes: f64, now: i64) -> String {
    if minutes <= 0.0 {
        return String::new();
    }
    let start = chrono::Local.timestamp_opt(now, 0).single();
    let end = chrono::Local.timestamp_opt(now + (minutes * 60.0).round() as i64, 0).single();
    match (start, end) {
        (Some(s), Some(e)) => {
            let hm = format!("{:02}:{:02}", e.hour(), e.minute());
            if e.date_naive() != s.date_naive() { format!("{hm} tomorrow") } else { hm }
        }
        _ => String::new(),
    }
}

/// "12 January", or "12 January 2027" when it isn't this year.
pub fn day(date: &str, this_year: i32) -> String {
    let Ok(d) = NaiveDate::parse_from_str(date.get(..10).unwrap_or(""), "%Y-%m-%d") else { return String::new() };
    if d.year() == this_year { d.format("%-d %B").to_string() } else { d.format("%-d %B %Y").to_string() }
}

/// "$1.2 million", "$412 million", "$1.1 billion".
pub fn money(n: i64) -> String {
    if n <= 0 {
        return String::new();
    }
    let f = n as f64;
    if f >= 1e9 {
        format!("${:.1} billion", f / 1e9)
    } else if f >= 1e6 {
        let m = f / 1e6;
        if m >= 100.0 { format!("${m:.0} million") } else { format!("${m:.1} million") }
    } else {
        format!("${}", crate::fmt::grouped(n))
    }
}

/// A rating out of ten as stars of five, halves allowed: "★★★½".
pub fn stars(r: f64) -> String {
    if r <= 0.0 {
        return String::new();
    }
    let halves = r.round() as i64;
    let mut s = "★".repeat((halves / 2) as usize);
    if halves % 2 == 1 {
        s.push('½');
    }
    s
}

/// The kinds of film to look through, as Wikipedia's articles name them in
/// their first lines: (key, label, the words).
pub const GENRES: [(&str, &str, &str); 18] = [
    ("action", "Action", "action film"),
    ("adventure", "Adventure", "adventure film"),
    ("animation", "Animation", "animated film"),
    ("comedy", "Comedy", "comedy film"),
    ("crime", "Crime", "crime film"),
    ("documentary", "Documentary", "documentary film"),
    ("drama", "Drama", "drama film"),
    ("family", "Family", "family film"),
    ("fantasy", "Fantasy", "fantasy film"),
    ("history", "History", "historical film"),
    ("horror", "Horror", "horror film"),
    ("musical", "Musical", "musical film"),
    ("mystery", "Mystery", "mystery film"),
    ("romance", "Romance", "romance film"),
    ("scifi", "Science fiction", "science fiction film"),
    ("thriller", "Thriller", "thriller film"),
    ("war", "War", "war film"),
    ("western", "Western", "Western film"),
];

// ── your film files ─────────────────────────────────────────────────────────

/// What a file's name says it is: ("The Apartment", 1960) from
/// "The.Apartment.1960.1080p.BluRay.x264-GRP.mkv" or "The Apartment (1960).mkv".
pub fn name_of_file(name: &str) -> (String, i32) {
    let stem = match name.rfind('.') {
        Some(i) if name.len() - i <= 5 => &name[..i],
        _ => name,
    };
    let spaced: String = stem.chars().map(|c| if c == '.' || c == '_' { ' ' } else { c }).collect();
    let words: Vec<&str> = spaced.split_whitespace().collect();
    // the year is the last 19xx/20xx word that isn't the first (a film can be
    // called "1917" or "2001: A Space Odyssey")
    let year_at = words.iter().enumerate().rev().find(|(i, w)| {
        let w = w.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
        *i > 0 && w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()) && matches!(&w[..2], "19" | "20")
    });
    let (title_words, year) = match year_at {
        Some((i, w)) => (&words[..i], w.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']')).parse().unwrap_or(0)),
        None => {
            // no year: stop at the first word that's about the file, not the film
            let stop = words.iter().position(|w| is_file_word(w)).unwrap_or(words.len());
            (&words[..stop.max(1).min(words.len())], 0)
        }
    };
    let title = title_words.join(" ").trim_matches(|c: char| c == '-' || c == '(' || c == '[' || c.is_whitespace()).to_string();
    (title, year)
}

fn is_file_word(w: &str) -> bool {
    let l = w.to_ascii_lowercase();
    let l = l.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
    matches!(
        l,
        "1080p" | "720p" | "2160p" | "480p" | "4k" | "uhd" | "bluray" | "blu-ray" | "brrip" | "bdrip" | "webrip" | "web-dl" | "web" | "dvdrip" | "hdrip"
            | "x264" | "x265" | "h264" | "h265" | "hevc" | "remux" | "proper" | "repack" | "extended" | "unrated" | "hdr" | "10bit"
    )
}

pub fn is_film_file(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [".mkv", ".mp4", ".m4v", ".avi", ".mov", ".webm", ".ogv", ".wmv", ".mpg", ".mpeg", ".ts"].iter().any(|e| l.ends_with(e))
}

/// Titles compared without case, articles or punctuation.
pub fn same_title(a: &str, b: &str) -> bool {
    let n = |s: &str| -> String {
        let s: String = s.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        let words: Vec<&str> = s.split_whitespace().filter(|w| !matches!(*w, "the" | "a" | "an" | "and")).collect();
        words.join(" ")
    };
    let (x, y) = (n(a), n(b));
    !x.is_empty() && x == y
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn files_say_their_film() {
        assert_eq!(name_of_file("The.Apartment.1960.1080p.BluRay.x264-GRP.mkv"), ("The Apartment".into(), 1960));
        assert_eq!(name_of_file("The Apartment (1960).mkv"), ("The Apartment".into(), 1960));
        assert_eq!(name_of_file("1917.2019.2160p.mkv"), ("1917".into(), 2019));
        assert_eq!(name_of_file("2001 A Space Odyssey (1968) [1080p].mp4"), ("2001 A Space Odyssey".into(), 1968));
        assert_eq!(name_of_file("Nosferatu.mkv"), ("Nosferatu".into(), 0));
        assert_eq!(name_of_file("Metropolis 1080p WEB.mkv"), ("Metropolis".into(), 0));
        assert!(is_film_file("A.mkv") && !is_film_file("A.srt"));
    }

    #[test]
    fn titles_compare_loosely() {
        assert!(same_title("The General", "General"));
        assert!(same_title("Night of the Living Dead", "night of the living dead!"));
        assert!(!same_title("Detour", "The Detour Ahead"));
    }

    #[test]
    fn words_for_numbers() {
        assert_eq!(runtime(116), "1h 56m");
        assert_eq!(runtime(48), "48m");
        assert_eq!(runtime(120), "2h");
        assert_eq!(money(1_200_000), "$1.2 million");
        assert_eq!(money(412_000_000), "$412 million");
        assert_eq!(money_of(3_000_000.0, 25224), "£3.0 million");
        assert_eq!(money_of(2_500_000.0, 1), "2.5 million");
        assert_eq!(stars(7.0), "★★★½");
        assert_eq!(stars(10.0), "★★★★★");
    }

    #[test]
    fn titles_and_years_from_wikipedia() {
        assert_eq!(plain_title("Psycho (1960 film)"), "Psycho");
        assert_eq!(plain_title("Alien (film)"), "Alien");
        assert_eq!(plain_title("Dune: Part Two"), "Dune: Part Two");
        assert_eq!(plain_title("Batman (1989 American film)"), "Batman");
        assert_eq!(plain_title("Paris, Texas (film)"), "Paris, Texas");
        assert_eq!(plain_title("Fargo (TV series)"), "Fargo (TV series)");
        assert_eq!(year_of("Psycho (1960 film)", "", &[]), "1960");
        assert_eq!(year_of("Vertigo", "1958 film by Alfred Hitchcock", &[]), "1958");
        assert_eq!(year_of("Heat", "Film by Michael Mann", &["Category:1995 films".into()]), "1995");
        assert_eq!(year_of("Arrival", "Film by Denis Villeneuve", &[]), "");
        assert_eq!(maker_of("1960 film by Billy Wilder"), "Billy Wilder");
        assert_eq!(maker_of("1958 film directed by Alfred Hitchcock"), "Alfred Hitchcock");
        assert_eq!(maker_of("American space opera by David Lynch"), "David Lynch");
        assert_eq!(maker_of("American actor (1925–2001)"), "");
        assert_eq!(qid("http://www.wikidata.org/entity/Q163038"), 163038);
        assert_eq!(qid("Q1"), 1);
        assert_eq!(qid("P31"), 0);
        assert_eq!(article_of("https://en.wikipedia.org/wiki/Psycho_(1960_film)"), "Psycho (1960 film)");
        assert_eq!(article_of("https://en.wikipedia.org/wiki/Am%C3%A9lie"), "Amélie");
        assert_eq!(article_url("Psycho (1960 film)"), "https://en.wikipedia.org/wiki/Psycho_(1960_film)");
    }

    #[test]
    fn a_search_answer_into_films() {
        let v = json!({ "query": { "pages": [
            { "pageid": 2, "title": "Psycho II (film)", "index": 2, "pageprops": { "wikibase_item": "Q1" }, "description": "1983 film by Richard Franklin" },
            { "pageid": 1, "title": "Psycho (1960 film)", "index": 1, "pageprops": { "wikibase_item": "Q163038" },
              "thumbnail": { "source": "https://upload.wikimedia.org/p.jpg" }, "description": "1960 film by Alfred Hitchcock" },
            { "pageid": 3, "title": "Psycho (disambiguation)", "index": 3 }
        ]}, "continue": { "gsroffset": 20, "continue": "gsroffset||" } });
        let f = films_of(&v);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].id, 163038);
        assert_eq!(f[0].title, "Psycho");
        assert_eq!(f[0].wiki, "Psycho (1960 film)");
        assert_eq!(f[0].maker, "Alfred Hitchcock");
        assert_eq!(f[1].year, "1983");
        assert_eq!(next_offset(&v), Some(20));
    }

    fn item(p: &str, q: i64) -> Value {
        json!({ "rank": "normal", "mainsnak": { "property": p, "datavalue": { "value": { "numeric-id": q, "id": format!("Q{q}") } } } })
    }

    #[test]
    fn a_film_in_full() {
        let mut cast = item("P161", 10);
        cast["qualifiers"] = json!({ "P453": [{ "datavalue": { "value": { "numeric-id": 20 } } }] });
        let e = json!({
            "labels": { "en": { "value": "The Apartment" } },
            "sitelinks": { "enwiki": { "title": "The Apartment" } },
            "claims": {
                "P57": [item("P57", 1)],
                "P58": [item("P58", 1), item("P58", 2)],
                "P161": [cast, item("P161", 11)],
                "P136": [item("P136", 30)],
                "P577": [
                    { "rank": "normal", "mainsnak": { "datavalue": { "value": { "time": "+1960-06-15T00:00:00Z", "precision": 11 } } },
                      "qualifiers": { "P291": [{ "datavalue": { "value": { "numeric-id": 30 } } }] } },
                    { "rank": "normal", "mainsnak": { "datavalue": { "value": { "time": "+1960-00-00T00:00:00Z", "precision": 9 } } } }
                ],
                "P2047": [{ "rank": "normal", "mainsnak": { "datavalue": { "value": { "amount": "+125", "unit": "http://www.wikidata.org/entity/Q7727" } } } }],
                "P2142": [
                    { "rank": "normal", "mainsnak": { "datavalue": { "value": { "amount": "+18600000", "unit": "http://www.wikidata.org/entity/Q4917" } } } },
                    { "rank": "normal", "mainsnak": { "datavalue": { "value": { "amount": "+25000000", "unit": "http://www.wikidata.org/entity/Q4917" } } } }
                ],
                "P1657": [item("P1657", 40)],
                "P444": [
                    { "rank": "normal", "mainsnak": { "datavalue": { "value": "90%" } },
                      "qualifiers": { "P447": [{ "datavalue": { "value": { "numeric-id": 105584 } } }], "P585": [{ "datavalue": { "value": { "time": "+2020-01-01T00:00:00Z", "precision": 11 } } }] } },
                    { "rank": "normal", "mainsnak": { "datavalue": { "value": "93%" } },
                      "qualifiers": { "P447": [{ "datavalue": { "value": { "numeric-id": 105584 } } }], "P585": [{ "datavalue": { "value": { "time": "+2023-01-01T00:00:00Z", "precision": 11 } } }] } }
                ],
                "P1651": [{ "rank": "normal", "mainsnak": { "datavalue": { "value": "dQw4w9WgXcQ" } } }],
                "P345": [{ "rank": "normal", "mainsnak": { "datavalue": { "value": "tt0053604" } } }],
                "P1476": [{ "rank": "normal", "mainsnak": { "datavalue": { "value": { "text": "The Apartment", "language": "en" } } } }]
            }
        });
        let mut names = HashMap::new();
        for (id, n) in [(1, "Billy Wilder"), (2, "I. A. L. Diamond"), (10, "Jack Lemmon"), (11, "Shirley MacLaine"), (20, "C. C. Baxter"), (30, "comedy film"), (40, "MPA rating PG"), (105584, "Rotten Tomatoes")] {
            names.insert(id, Label { name: n.into(), ..Default::default() });
        }
        let d = details(284, &e, &names);
        assert_eq!(d.film.title, "The Apartment");
        assert_eq!(d.film.year, "1960");
        assert_eq!(d.film.date, "1960-06-15");
        assert_eq!(d.film.minutes, 125);
        assert_eq!(d.film.maker, "Billy Wilder");
        assert_eq!(d.original, "");
        assert_eq!(d.crew[1].0, "Written by");
        assert_eq!(names_of(&d.crew[1].1), "Billy Wilder and I. A. L. Diamond");
        assert_eq!(d.cast[0].role, "C. C. Baxter");
        assert_eq!(d.cast[1].role, "");
        assert_eq!(d.box_office, "$25.0 million");
        assert_eq!(d.certificates, vec![(30, "PG".to_string())]);
        assert_eq!(d.scores, vec![("Rotten Tomatoes".to_string(), "93%".to_string())]);
        assert_eq!(d.trailer, "dQw4w9WgXcQ");
        assert_eq!(d.releases.iter().find(|r| r.precision == 11).unwrap().places, vec![30]);
        assert_eq!(genre_word(&d.genres[0].1), "Comedy");
        let need = names_needed(&e);
        assert!(need.contains(&20) && need.contains(&105584) && need.contains(&40));
    }

    #[test]
    fn free_only_when_wikidata_says_so() {
        let names: HashMap<i64, Label> = [(7, Label { name: "Creative Commons Attribution-ShareAlike 3.0 Unported".into(), ..Default::default() }), (8, Label { name: "proprietary license".into(), ..Default::default() })].into_iter().collect();
        let released = |y: i32| json!({ "rank": "normal", "mainsnak": { "datavalue": { "value": { "time": format!("+{y}-05-25T00:00:00Z"), "precision": 11 } } } });
        // an upload marked public domain proves nothing: Wikidata says nothing here
        let alien = json!({ "claims": { "P577": [released(1979)] } });
        assert_eq!(free_words(&alien, &names, 30, 2026), None);
        // public domain, with no country named
        let detour = json!({ "claims": { "P577": [released(1945)], "P6216": [item("P6216", 19652)] } });
        assert_eq!(free_words(&detour, &names, 30, 2026).as_deref(), Some("In the public domain"));
        // public domain only somewhere else
        let mut elsewhere = item("P6216", 19652);
        elsewhere["qualifiers"] = json!({ "P1001": [{ "datavalue": { "value": { "numeric-id": 145 } } }] });
        let film = json!({ "claims": { "P577": [released(1950)], "P6216": [elsewhere] } });
        assert_eq!(free_words(&film, &names, 30, 2026), None);
        assert_eq!(free_words(&film, &names, 145, 2026).as_deref(), Some("In the public domain"));
        // a Creative Commons licence among others
        let sita = json!({ "claims": { "P577": [released(2008)], "P275": [item("P275", 8), item("P275", 7)] } });
        assert_eq!(free_words(&sita, &names, 30, 2026).as_deref(), Some("Free under a Creative Commons licence"));
        // old enough, by Wikidata's date
        let old = json!({ "claims": { "P577": [released(1930)] } });
        assert_eq!(free_words(&old, &names, 30, 2026).as_deref(), Some("In the public domain: released in 1930"));
        let not_yet = json!({ "claims": { "P577": [released(1931)] } });
        assert_eq!(free_words(&not_yet, &names, 30, 2026), None);
    }

    #[test]
    fn stars_in_the_order_the_article_names_them() {
        let mut cast = vec!["Alfred Hitchcock", "Pat Hitchcock", "John Gavin", "Martin Balsam", "Janet Leigh", "Simon Oakland", "Anthony Perkins"];
        by_mention(&mut cast, "Psycho is a film directed by Alfred Hitchcock. The film stars Anthony Perkins, Janet Leigh, Vera Miles, John Gavin, and Martin Balsam. Perkins plays Norman.", |x| x);
        assert_eq!(cast, vec!["Anthony Perkins", "Janet Leigh", "John Gavin", "Martin Balsam", "Alfred Hitchcock", "Pat Hitchcock", "Simon Oakland"]);
    }

    #[test]
    fn an_article_in_parts() {
        let text = "Psycho is a 1960 film.\nIt stars Anthony Perkins.\n\n== Plot ==\nMarion steals money.\n\n=== Ending ===\nNorman is caught.\n\n== Cast ==\n\n== Reception ==\nCritics were mixed.";
        let s = sections(text);
        assert_eq!(s[0].0, "");
        assert_eq!(s[0].1, "Psycho is a 1960 film.\n\nIt stars Anthony Perkins.");
        assert_eq!(section(&s, &["Plot"], &[]), Some("Marion steals money.\n\nEnding\n\nNorman is caught."));
        assert_eq!(section(&s, &[], &["recept"]), Some("Critics were mixed."));
        assert!(section(&s, &["Cast"], &[]).is_none());
    }

    #[test]
    fn rows_of_the_query_service() {
        let rows = vec![json!({
            "film": { "value": "http://www.wikidata.org/entity/Q163038" },
            "d": { "value": "1960-06-16T00:00:00Z" }, "y": { "value": "1960-01-01T00:00:00Z" },
            "m": { "value": "6540" }, "dirs": { "value": "Alfred Hitchcock" }, "genres": { "value": "horror film|thriller film" },
            "a": { "value": "https://en.wikipedia.org/wiki/Psycho_(1960_film)" }, "l": { "value": "77" }
        })];
        let f = facts_rows(&rows);
        assert_eq!(f[0].0, 163038);
        assert_eq!(f[0].1.minutes, 109);
        assert_eq!(f[0].1.date, "1960-06-16");
        assert_eq!(f[0].1.genres.len(), 2);
        assert_eq!(f[0].1.wiki, "Psycho (1960 film)");
    }

    #[test]
    fn ends_at_says_tomorrow_past_midnight() {
        let today = chrono::Local::now().date_naive().and_hms_opt(23, 30, 0).unwrap();
        let t = chrono::Local.from_local_datetime(&today).single().unwrap().timestamp();
        assert_eq!(ends_at(60.0, t), "00:30 tomorrow");
        let early = chrono::Local::now().date_naive().and_hms_opt(20, 0, 0).unwrap();
        let t = chrono::Local.from_local_datetime(&early).single().unwrap().timestamp();
        assert_eq!(ends_at(116.0, t), "21:56");
    }
}

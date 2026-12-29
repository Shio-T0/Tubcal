//! Small things worked out without asking anyone: what Wikidata's record of a film
//! says about showing it freely, words for lengths and days, and what a file's
//! name says it is.

use crate::api::Get;
use chrono::{TimeZone, Timelike};
use serde_json::Value;
use std::collections::HashMap;

// ── Wikidata's records ──────────────────────────────────────────────────────

/// "Q163038" (or an entity's address) → 163038.
pub fn qid(s: &str) -> i64 {
    let s = s.rsplit('/').next().unwrap_or(s);
    s.strip_prefix('Q').and_then(|n| n.parse().ok()).unwrap_or(0)
}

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

pub fn qualifier_items(s: &Value, p: &str) -> Vec<i64> {
    s.at("qualifiers").list(p).iter().map(snak_item).filter(|i| *i > 0).collect()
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

/// The names of the items in an answer.
pub fn labels_of(v: &Value) -> HashMap<i64, String> {
    v.at("entities").as_object().into_iter().flatten().map(|(k, e)| (qid(k), e.at("labels").at("en").s("value").to_string())).filter(|(id, _)| *id > 0).collect()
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
pub fn free_words(e: &Value, names: &HashMap<i64, String>, country: i64, this_year: i32) -> Option<String> {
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
        let n = l.to_ascii_lowercase();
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

/// A value of a row: `row.name.value`.
pub fn cell<'a>(row: &'a Value, name: &str) -> &'a str {
    row.at(name).s("value")
}

// ── words ───────────────────────────────────────────────────────────────────

/// "A", "A and B", "A, B and C".
pub fn names(n: &[String]) -> String {
    match n.len() {
        0 => String::new(),
        1 => n[0].clone(),
        _ => format!("{} and {}", n[..n.len() - 1].join(", "), n[n.len() - 1]),
    }
}

/// "1 h 56 min", "48 min".
pub fn runtime(minutes: i64) -> String {
    if minutes > 0 { crate::fmt::span(minutes as f64 * 60.0) } else { String::new() }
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

/// "S01E02" or "1x02" in a file's name: ("Twin Peaks", 1, 2) from
/// "Twin.Peaks.S01E02.1080p.mkv". None: it isn't an episode.
pub fn episode_of_file(name: &str) -> Option<(String, i64, i64)> {
    let stem = name.rsplit_once('.').filter(|x| x.1.len() <= 4).map_or(name, |x| x.0);
    let spaced: String = stem.chars().map(|c| if matches!(c, '.' | '_') { ' ' } else { c }).collect();
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let number = |s: &str| (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<i64>().ok()).flatten();
    let (at, season, episode) = words.iter().enumerate().find_map(|(i, w)| {
        let w = w.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '-')).to_ascii_lowercase();
        let (s, e) = match w.strip_prefix('s').and_then(|w| w.split_once('e')) {
            Some((s, e)) => (s.to_string(), e.to_string()),
            None => w.split_once('x').map(|(s, e)| (s.to_string(), e.to_string()))?,
        };
        // "S01E02E03" and "S01E02-E03" hold two: the first says where it starts
        let e = e.split(['e', '-']).next().unwrap_or_default().to_string();
        Some((i, number(&s)?, number(&e)?)).filter(|(_, s, e)| *s < 100 && *e < 2000)
    })?;
    let title = words[..at].join(" ").trim_matches(|c: char| matches!(c, '-' | '(' | '[') || c.is_whitespace()).to_string();
    // "Twin Peaks (1990) S01E02": the year isn't part of the name
    let title = match name_of_file(&format!("{title}.mkv")) {
        (t, y) if y > 0 && !t.is_empty() => t,
        _ => title,
    };
    Some((title, season, episode))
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

    fn item(p: &str, q: i64) -> Value {
        json!({ "rank": "normal", "mainsnak": { "property": p, "datavalue": { "value": { "numeric-id": q, "id": format!("Q{q}") } } } })
    }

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
    fn files_say_their_episode() {
        assert_eq!(episode_of_file("Twin.Peaks.S01E02.1080p.BluRay.mkv"), Some(("Twin Peaks".into(), 1, 2)));
        assert_eq!(episode_of_file("Twin Peaks (1990) - s02e10 - Dispute.mkv"), Some(("Twin Peaks".into(), 2, 10)));
        assert_eq!(episode_of_file("Planet Earth 1x03.mp4"), Some(("Planet Earth".into(), 1, 3)));
        assert_eq!(episode_of_file("Show.S01E02E03.mkv"), Some(("Show".into(), 1, 2)));
        assert_eq!(episode_of_file("S01E04.mkv"), Some((String::new(), 1, 4)));
        assert_eq!(episode_of_file("The Apartment (1960) 1920x1080.mkv"), None);
        assert_eq!(episode_of_file("Se7en.1995.mkv"), None);
    }

    #[test]
    fn titles_compare_loosely() {
        assert!(same_title("The General", "General"));
        assert!(same_title("Night of the Living Dead", "night of the living dead!"));
        assert!(!same_title("Detour", "The Detour Ahead"));
    }

    #[test]
    fn words_for_numbers() {
        assert_eq!(runtime(116), "1 h 56 min");
        assert_eq!(runtime(48), "48 min");
        assert_eq!(runtime(120), "2 h");
    }

    #[test]
    fn free_only_when_wikidata_says_so() {
        let names: HashMap<i64, String> = [(7, "Creative Commons Attribution-ShareAlike 3.0 Unported".into()), (8, "proprietary license".into())].into_iter().collect();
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
    fn ends_at_says_tomorrow_past_midnight() {
        let today = chrono::Local::now().date_naive().and_hms_opt(23, 30, 0).unwrap();
        let t = chrono::Local.from_local_datetime(&today).single().unwrap().timestamp();
        assert_eq!(ends_at(60.0, t), "00:30 tomorrow");
        let early = chrono::Local::now().date_naive().and_hms_opt(20, 0, 0).unwrap();
        let t = chrono::Local.from_local_datetime(&early).single().unwrap().timestamp();
        assert_eq!(ends_at(116.0, t), "21:56");
    }
}

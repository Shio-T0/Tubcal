//! Films that may be shown freely, and the Internet Archive's copies of them.
//!
//! Wikidata says whether a film is free where you are: its record is found by the
//! film's IMDb number. The Archive is asked only for those that are, and what an
//! upload says of itself counts for nothing on its own (`ia`, `shape::free_words`).

use super::kept::{DAY, MONTH, WEEK, cached};
use super::meta::{self, Kind, Title};
use super::shape::{self, cell, qid};
use super::{addons, ia, wiki};
use crate::api::Get;
use serde_json::{Value, json};
use std::collections::HashMap;

fn this_year() -> i32 {
    use chrono::Datelike;
    chrono::Local::now().year()
}

/// IMDb's numbers, fit to be put in a question.
fn quoted(imdb: &[String]) -> String {
    imdb.iter().filter_map(|i| meta::imdb(i)).map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(" ")
}

/// Films' numbers at Wikidata by IMDb's: "tt0047478" → 163038.
fn items_of(imdb: &[String]) -> Result<HashMap<String, i64>, String> {
    let mut out = HashMap::new();
    for some in imdb.chunks(100) {
        let values = quoted(some);
        if values.is_empty() {
            continue;
        }
        let rows = wiki::query(&format!("SELECT ?i ?f WHERE {{ VALUES ?i {{ {values} }} ?f wdt:P345 ?i . }}"), MONTH)?;
        out.extend(rows.iter().map(|r| (cell(r, "i").to_string(), qid(cell(r, "f")))).filter(|x| x.1 > 0));
    }
    Ok(out)
}

/// IMDb's numbers by Wikidata's, for what an older version kept: "Q163038" → "tt0047478".
pub fn numbers(items: &[String]) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for some in items.chunks(100) {
        let values = some.iter().map(|q| qid(q)).filter(|n| *n > 0).map(|n| format!("wd:Q{n}")).collect::<Vec<_>>().join(" ");
        if values.is_empty() {
            continue;
        }
        let rows = wiki::query(&format!("SELECT ?i ?f WHERE {{ VALUES ?f {{ {values} }} ?f wdt:P345 ?i . }}"), MONTH)?;
        out.extend(rows.iter().map(|r| (format!("Q{}", qid(cell(r, "f"))), cell(r, "i").to_string())).filter(|x| meta::imdb(&x.1).is_some()));
    }
    Ok(out)
}

/// A film saved long ago under TMDB's number.
pub fn of_tmdb(n: i64) -> Option<String> {
    let rows = wiki::query(&format!("SELECT ?i WHERE {{ ?f wdt:P4947 \"{n}\" ; wdt:P345 ?i . }}"), MONTH).ok()?;
    rows.iter().map(|r| cell(r, "i")).find_map(meta::imdb).map(String::from)
}

/// Wikidata's records of films, by number.
fn records(ids: &[i64]) -> Result<HashMap<i64, Value>, String> {
    let mut out = HashMap::new();
    for some in ids.chunks(50) {
        let list = some.iter().map(|i| format!("Q{i}")).collect::<Vec<_>>().join("|");
        let v = wiki::wikidata(&[("action", "wbgetentities"), ("ids", &list), ("props", "claims")], WEEK)?;
        out.extend(v.at("entities").as_object().into_iter().flatten().map(|(k, e)| (qid(k), e.clone())));
    }
    Ok(out)
}

fn licences(records: &HashMap<i64, Value>) -> HashMap<i64, String> {
    let mut ids: Vec<i64> = records.values().flat_map(|e| shape::items(e, "P275")).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return HashMap::new();
    }
    let list = ids.iter().take(50).map(|i| format!("Q{i}")).collect::<Vec<_>>().join("|");
    wiki::wikidata(&[("action", "wbgetentities"), ("ids", &list), ("props", "labels"), ("languages", "en")], MONTH).map(|v| shape::labels_of(&v)).unwrap_or_default()
}

/// Which of these may be shown freely, and why.
fn free_to_show(records: &HashMap<i64, Value>, country: i64) -> HashMap<i64, String> {
    let names = licences(records);
    records.iter().filter_map(|(id, e)| Some((*id, shape::free_words(e, &names, country, this_year())?))).collect()
}

/// A film's free copy, and why it may be shown.
#[derive(Clone, Debug, Default)]
pub struct Copy {
    pub item: ia::Item,
    pub why: String,
}

/// The Internet Archive's copy of a film, if it's free where you are and has one.
/// `country`: Wikidata's number for where you are.
pub fn copy(t: &Title, country: i64) -> Option<Copy> {
    if t.kind != Kind::Movie {
        return None;
    }
    let imdb = t.imdb()?.to_string();
    let id = *items_of(std::slice::from_ref(&imdb)).ok()?.get(&imdb)?;
    let records = records(&[id]).ok()?;
    let why = free_to_show(&records, country).remove(&id)?;
    let year = t.year.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let named = shape::texts(records.get(&id)?, "P724");
    let found = cached(&format!("ia:found:{imdb}"), MONTH, || {
        // the copy Wikidata names, when it says so of itself too
        for iid in &named {
            if let Ok(item) = item(iid)
                && !item.rungs.is_empty()
                && ia::free(&item.licence, year, this_year())
            {
                return Ok(json!({ "id": item.id }));
            }
        }
        Ok(ia::find(&t.name, year, t.minutes as f64, this_year())?.map_or(Value::Null, |d| json!({ "id": d.id })))
    })
    .ok()?;
    let item = item(found.s("id")).ok().filter(|i| !i.rungs.is_empty())?;
    Some(Copy { item, why })
}

/// An item's files (what the Archive says of them is kept a week).
fn item(id: &str) -> Result<ia::Item, String> {
    if id.is_empty() {
        return Err("The Internet Archive has no copy.".into());
    }
    let v = cached(&format!("ia:meta:{id}"), WEEK, || ia::meta(id))?;
    Ok(ia::read_item(id, &v))
}

/// Films that are free where you are and that the Archive has, the most watched
/// there first.
pub fn shelf(country: i64) -> Result<Vec<Title>, String> {
    let keys = cached(&format!("free:shelf:{country}"), 3 * DAY, || {
        let docs: Vec<ia::Doc> = ia::popular(1)?
            .into_iter()
            // a short isn't the film-length one wanted here
            .filter(|d| ia::free(&d.licence, d.year, this_year()) && !(d.minutes > 0.0 && d.minutes < 40.0))
            .collect();
        // an item's name can hold anything
        let values: Vec<String> = docs.iter().map(|d| d.id.as_str()).filter(|i| i.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))).map(|i| format!("\"{i}\"")).collect();
        let rows = wiki::query(&format!("SELECT ?a ?i ?f WHERE {{ VALUES ?a {{ {} }} ?f wdt:P724 ?a ; wdt:P345 ?i . }}", values.join(" ")), WEEK)?;
        let tied: HashMap<&str, (&str, i64)> = rows.iter().filter(|r| meta::imdb(cell(r, "i")).is_some()).map(|r| (cell(r, "a"), (cell(r, "i"), qid(cell(r, "f"))))).collect();
        let ids: Vec<i64> = tied.values().map(|x| x.1).collect();
        let free = free_to_show(&records(&ids)?, country);
        let mut keys: Vec<String> = Vec::new();
        for (imdb, _) in docs.iter().filter_map(|d| tied.get(d.id.as_str())).filter(|x| free.contains_key(&x.1)) {
            let key = meta::key(Kind::Movie, imdb);
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys.truncate(18);
        Ok(json!(keys))
    })?;
    let keys: Vec<String> = keys.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    Ok(addons::titles_of(&keys).into_iter().filter(|t| !t.poster.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_imdb_numbers_reach_the_question() {
        assert_eq!(quoted(&["tt0047478".into(), "tt00\" } DROP".into(), "Q5".into(), "tt0000001".into()]), "\"tt0047478\" \"tt0000001\"");
    }

    #[test]
    #[ignore = "asks Wikidata, the Internet Archive and Cinemeta"]
    fn live() {
        let night = addons::title("movie:tt0063350").unwrap();
        let c = copy(&night, 30).expect("Night of the Living Dead is in the public domain");
        println!("{} | {} | {:?} | {:?}", c.why, c.item.id, c.item.rungs.iter().map(|r| r.height).collect::<Vec<_>>(), c.item.subs);
        assert!(copy(&addons::title("movie:tt0078748").unwrap(), 30).is_none(), "Alien isn't");
        let shelf = shelf(30).unwrap();
        println!("{:?}", shelf.iter().map(|t| (&t.name, &t.year)).collect::<Vec<_>>());
        assert!(shelf.len() > 5);
        assert_eq!(numbers(&["Q13417189".into()]).unwrap().len(), 1);
    }
}

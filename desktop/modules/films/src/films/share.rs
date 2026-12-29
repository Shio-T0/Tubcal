//! What the phone and the computer keep in step: your lists, your ratings, what
//! you've watched and where you stopped. A title's key is the same everywhere
//! (`meta::key`), and each record brings the few words the other side needs to show
//! it at once. Your add-ons aren't among them: a link can hold a sign-in.
use super::store::{self, Brief, Data, Mark, Place};
use super::{meta, streams};
use serde_json::{Map, Value, json};

type Records = Map<String, Value>;

pub const SHARES: [&str; 5] = ["films.watchlist", "films.favourites", "films.ratings", "films.watched", "films.places"];

/// Every record of a kind, by the title's key or by what plays.
pub fn shares(kind: &str) -> Records {
    store::read(|d| records(d, kind))
}

/// Records from the other side; null is one that's gone.
pub fn take(kind: &str, changes: &Records) {
    store::change(|d| changes.iter().for_each(|(name, v)| put(d, kind, name, v)));
}

fn records(d: &Data, kind: &str) -> Records {
    let about = |plays: &str| json!(d.briefs.get(store::title_of(plays)));
    let list = |l: &[Mark]| -> Records { l.iter().map(|m| (m.key.clone(), json!({ "at": m.at, "value": m.value, "film": about(&m.key) }))).collect() };
    match kind {
        "films.watchlist" => list(&d.watchlist),
        "films.favourites" => list(&d.favourites),
        "films.ratings" => list(&d.ratings),
        "films.watched" => d.watched.iter().filter(|(_, t)| !t.is_empty()).map(|(k, t)| (k.clone(), json!({ "times": t, "film": about(k) }))).collect(),
        // whole seconds: a place isn't another one for a hair's breadth
        "films.places" => d.places.iter().map(|(k, p)| (k.clone(), json!({ "pos": p.pos.round(), "dur": p.dur.round(), "at": p.at, "label": p.label, "film": about(k) }))).collect(),
        _ => Records::new(),
    }
}

/// What a record is named by, or None: a title for the lists, what plays for the
/// rest. A device on an older version names films by number.
fn named(kind: &str, name: &str) -> Option<String> {
    if let Ok(n) = name.parse::<i64>() {
        return store::key_of_number(n);
    }
    let plays = matches!(kind, "films.watched" | "films.places");
    let good = if plays { streams::asked_by(name).is_some() } else { meta::parts(name).is_some() };
    good.then(|| name.to_string())
}

fn put(d: &mut Data, kind: &str, name: &str, v: &Value) {
    let Some(key) = named(kind, name) else { return };
    if let Ok(b) = serde_json::from_value::<Brief>(v["film"].clone())
        && !b.title.is_empty()
    {
        d.know(store::title_of(&key), b);
    }
    let num = |k: &str| v[k].as_f64().filter(|x| x.is_finite()).unwrap_or(0.0);
    let at = v["at"].as_i64().unwrap_or(0);
    let list = match kind {
        "films.watchlist" => &mut d.watchlist,
        "films.favourites" => &mut d.favourites,
        "films.ratings" => &mut d.ratings,
        "films.watched" => {
            let mut times: Vec<i64> = v["times"].as_array().into_iter().flatten().filter_map(Value::as_i64).filter(|t| *t > 0).take(1000).collect();
            times.sort_unstable();
            times.dedup();
            if times.is_empty() { d.watched.remove(&key) } else { d.watched.insert(key, times) };
            return;
        }
        "films.places" => {
            let p = Place { pos: num("pos"), dur: num("dur"), at, label: meta::clean(v["label"].as_str().unwrap_or_default(), 200) };
            if v.is_null() || p.dur <= 0.0 { d.places.remove(&key) } else { d.places.insert(key, p) };
            return;
        }
        _ => return,
    };
    list.retain(|m| m.key != key);
    if !v.is_null() {
        // the newest first
        let i = list.iter().position(|x| x.at <= at).unwrap_or(list.len());
        list.insert(i, Mark { key, at, value: num("value").clamp(0.0, 10.0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_that_comes_back_is_the_same() {
        let mut d = Data::default();
        let film = "movie:tt0000077";
        d.know(film, Brief { title: "A film".into(), year: "1950".into(), ..Default::default() });
        d.watchlist.push(Mark { key: film.into(), at: 500, value: 0.0 });
        d.ratings.push(Mark { key: film.into(), at: 510, value: 8.0 });
        d.watched.insert(film.into(), vec![520]);
        d.places.insert("series:tt0000078 tt0000078:1:2".into(), Place { pos: 61.4, dur: 100.0, at: 530, label: "S1 E2".into() });
        for kind in SHARES {
            let before = records(&d, kind);
            assert_eq!(before.is_empty(), kind == "films.favourites", "{kind}");
            before.keys().for_each(|k| put(&mut d, kind, k, &Value::Null));
            assert!(records(&d, kind).is_empty(), "{kind}");
            before.iter().for_each(|(k, v)| put(&mut d, kind, k, v));
            assert_eq!(records(&d, kind), before, "{kind}");
        }
        for (k, v) in [("0", json!({})), ("not a key", json!({})), ("series:tt1 tt1:1:1", json!({})), ("movie:tt0000079", json!({ "at": 505, "value": 99.0, "film": { "title": 5 } })), ("-80", json!({ "at": 1 }))] {
            put(&mut d, "films.watchlist", k, &v);
        }
        assert_eq!(d.watchlist.iter().map(|m| (m.key.as_str(), m.value)).collect::<Vec<_>>(), [("movie:tt0000079", 10.0), (film, 0.0), ("movie:tt0000080", 0.0)]);
    }
}

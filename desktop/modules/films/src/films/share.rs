//! What the phone and the computer keep in step: your lists, your ratings, the diary
//! and where you stopped. A film's number is the same everywhere (`shape::Film`), and
//! each record brings the few words the other side needs to show the film at once.
use super::store::{self, Brief, Data, Mark, Place};
use serde_json::{Map, Value, json};

type Records = Map<String, Value>;

pub const SHARES: [&str; 5] = ["films.watchlist", "films.favourites", "films.ratings", "films.watched", "films.places"];

/// Every record of a kind, by the film's number.
pub fn shares(kind: &str) -> Records {
    store::read(|d| records(d, kind))
}

/// Records from the other side; null is one that's gone.
pub fn take(kind: &str, changes: &Records) {
    store::change(|d| changes.iter().for_each(|(name, v)| put(d, kind, name, v)));
}

fn records(d: &Data, kind: &str) -> Records {
    let film = |id: i64| json!(d.briefs.get(&id));
    let list = |l: &[Mark]| -> Records { l.iter().map(|m| (m.id.to_string(), json!({ "at": m.at, "value": m.value, "film": film(m.id) }))).collect() };
    match kind {
        "films.watchlist" => list(&d.watchlist),
        "films.favourites" => list(&d.favourites),
        "films.ratings" => list(&d.ratings),
        "films.watched" => d.watched.iter().filter(|(_, t)| !t.is_empty()).map(|(id, t)| (id.to_string(), json!({ "times": t, "film": film(*id) }))).collect(),
        // whole seconds: a place isn't another one for a hair's breadth
        "films.places" => d.places.iter().map(|(id, p)| (id.to_string(), json!({ "pos": p.pos.round(), "dur": p.dur.round(), "at": p.at, "film": film(*id) }))).collect(),
        _ => Records::new(),
    }
}

fn put(d: &mut Data, kind: &str, name: &str, v: &Value) {
    let Some(id) = name.parse::<i64>().ok().filter(|id| *id != 0) else { return };
    if let Ok(b) = serde_json::from_value::<Brief>(v["film"].clone())
        && !b.title.is_empty()
    {
        d.know(id, b);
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
            if times.is_empty() { d.watched.remove(&id) } else { d.watched.insert(id, times) };
            return;
        }
        "films.places" => {
            let p = Place { pos: num("pos"), dur: num("dur"), at };
            if v.is_null() || p.dur <= 0.0 { d.places.remove(&id) } else { d.places.insert(id, p) };
            return;
        }
        _ => return,
    };
    list.retain(|m| m.id != id);
    if !v.is_null() {
        // the newest first
        let i = list.iter().position(|x| x.at <= at).unwrap_or(list.len());
        list.insert(i, Mark { id, at, value: num("value").clamp(0.0, 10.0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_that_comes_back_is_the_same() {
        let mut d = Data::default();
        d.know(77, Brief { title: "A film".into(), year: "1950".into(), ..Default::default() });
        d.watchlist.push(Mark { id: 77, at: 500, value: 0.0 });
        d.ratings.push(Mark { id: 77, at: 510, value: 8.0 });
        d.watched.insert(77, vec![520]);
        d.places.insert(78, Place { pos: 61.4, dur: 100.0, at: 530 });
        for kind in SHARES {
            let before = records(&d, kind);
            assert_eq!(before.is_empty(), kind == "films.favourites", "{kind}");
            before.keys().for_each(|k| put(&mut d, kind, k, &Value::Null));
            assert!(records(&d, kind).is_empty(), "{kind}");
            before.iter().for_each(|(k, v)| put(&mut d, kind, k, v));
            assert_eq!(records(&d, kind), before, "{kind}");
        }
        for (k, v) in [("0", json!({})), ("not a number", json!({})), ("79", json!({ "at": 505, "value": 99.0, "film": { "title": 5 } }))] {
            put(&mut d, "films.watchlist", k, &v);
        }
        assert_eq!(d.watchlist.iter().map(|m| (m.id, m.value)).collect::<Vec<_>>(), [(79, 10.0), (77, 0.0)]);
    }
}

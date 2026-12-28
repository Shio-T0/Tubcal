//! What the room has to say to a phone (or, on the phone, to the computer): the
//! books on your desk, and where you are in each. A record is whole, so whichever
//! side wrote last has it right.

use super::model::Kind;
use super::{source, store};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub fn books(s: &store::Store) -> Map<String, Value> {
    s.books
        .iter()
        .map(|k| {
            (
                k.key.clone(),
                json!({ "title": k.title, "native": k.native, "author": k.author, "cover": k.cover, "kind": k.kind, "lang": k.lang, "adult": k.adult, "added": k.added, "anilist": k.anilist }),
            )
        })
        .collect()
}

pub fn places(s: &store::Store) -> Map<String, Value> {
    s.books
        .iter()
        .filter(|k| k.place.is_some() || !k.read.is_empty())
        .map(|k| {
            let mut read: Vec<&String> = k.read.iter().collect();
            read.sort();
            (k.key.clone(), json!({ "place": k.place, "read": read }))
        })
        .collect()
}

pub fn take_books(s: &mut store::Store, new: &Map<String, Value>) {
    for (key, v) in new.iter().filter(|(key, _)| source::split(key).is_some()) {
        if v.is_null() {
            s.books.retain(|k| k.key != *key);
            continue;
        }
        let word = |n: &str| v[n].as_str().unwrap_or("").to_string();
        let i = s.books.iter().position(|k| k.key == *key).unwrap_or_else(|| {
            s.books.push(store::Kept {
                key: key.clone(),
                ..Default::default()
            });
            s.books.len() - 1
        });
        let k = &mut s.books[i];
        (k.title, k.native, k.author, k.lang) = (word("title"), word("native"), word("author"), word("lang"));
        k.cover = Some(word("cover")).filter(|c| c.starts_with("https://")).unwrap_or_default();
        k.kind = serde_json::from_value::<Kind>(v["kind"].clone()).unwrap_or_default();
        k.adult = v["adult"].as_bool().unwrap_or(false);
        k.added = v["added"].as_i64().unwrap_or(0);
        match v["anilist"].as_i64().unwrap_or(0) {
            id if id > 0 => s.link(id, key),
            id => k.anilist = id,
        }
    }
}

/// Places in books that are here: the books come first.
pub fn take_places(s: &mut store::Store, new: &Map<String, Value>) {
    for (key, v) in new {
        let Some(k) = s.get_mut(key) else { continue };
        k.place = serde_json::from_value(v["place"].clone()).unwrap_or(None);
        k.read = serde_json::from_value::<HashSet<String>>(v["read"].clone()).unwrap_or_default();
        if let Some(p) = &k.place {
            k.opened = k.opened.max(p.at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_goes_over_with_its_place_and_leaves_again() {
        let mut here = store::Store::default();
        here.books.push(store::Kept {
            key: "rr:21220".into(),
            title: "Mother of Learning".into(),
            kind: Kind::WebNovel,
            cover: "https://www.royalroadcdn.com/a.jpg".into(),
            added: 5,
            place: Some(store::Place {
                chapter: "3".into(),
                number: 3.0,
                fraction: 0.5,
                at: 9,
                ..Default::default()
            }),
            read: ["1".to_string(), "2".to_string()].into(),
            ..Default::default()
        });
        here.link(77, "rr:21220");
        let mut there = store::Store::default();
        take_places(&mut there, &places(&here));
        assert!(there.books.is_empty(), "a place without its book waits");
        take_books(&mut there, &books(&here));
        take_places(&mut there, &places(&here));
        assert_eq!((books(&there), places(&there)), (books(&here), places(&here)));
        assert_eq!(there.book_for(77).as_deref(), Some("rr:21220"));
        assert_eq!(there.get("rr:21220").unwrap().opened, 9);
        let mut odd = Map::new();
        odd.insert("nowhere:1".into(), json!({ "title": "x" }));
        odd.insert("rr:21220".into(), Value::Null);
        take_books(&mut there, &odd);
        assert!(there.books.is_empty());
    }
}

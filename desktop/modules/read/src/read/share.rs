//! What the room has to say to a phone (or, on the phone, to the computer): the
//! books on your desk, and where you are in each. A record is whole, so whichever
//! side wrote last has it right. A title goes by its AniList id and a chapter by its number,
//! so each device reads it from the sources it has itself; books of your own files stay on
//! this one.

use super::model::Kind;
use super::store::{self, media_of};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub fn books(s: &store::Store) -> Map<String, Value> {
    s.books
        .iter()
        .filter(|k| media_of(&k.key) > 0)
        .map(|k| {
            (
                k.key.clone(),
                json!({ "title": k.title, "native": k.native, "author": k.author, "cover": k.cover, "kind": k.kind, "adult": k.adult, "added": k.added }),
            )
        })
        .collect()
}

pub fn places(s: &store::Store) -> Map<String, Value> {
    s.books
        .iter()
        .filter(|k| (k.place.is_some() || !k.read.is_empty()) && media_of(&k.key) > 0)
        .map(|k| {
            let mut read: Vec<&String> = k.read.iter().collect();
            read.sort();
            (k.key.clone(), json!({ "place": k.place, "read": read }))
        })
        .collect()
}

pub fn take_books(s: &mut store::Store, new: &Map<String, Value>) {
    for (key, v) in new.iter().filter(|(key, _)| media_of(key) > 0) {
        if v.is_null() {
            s.books.retain(|k| k.key != *key);
            continue;
        }
        // the other device's words, and what it had them from is a site or a source
        let word = |n: &str| super::sumidoku::clean(v[n].as_str().unwrap_or(""), 300);
        let i = s.books.iter().position(|k| k.key == *key).unwrap_or_else(|| {
            s.books.push(store::Kept {
                key: key.clone(),
                ..Default::default()
            });
            s.books.len() - 1
        });
        let k = &mut s.books[i];
        (k.title, k.native, k.author) = (word("title"), word("native"), word("author"));
        k.cover = v["cover"].as_str().filter(|c| c.starts_with("https://") && c.len() < 2000).unwrap_or("").to_string();
        k.kind = serde_json::from_value::<Kind>(v["kind"].clone()).unwrap_or_default();
        k.adult = v["adult"].as_bool().unwrap_or(false);
        k.added = v["added"].as_i64().unwrap_or(0);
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
            key: "anilist:30013".into(),
            title: "One Piece".into(),
            kind: Kind::Manga,
            cover: "https://s4.anilist.co/a.jpg".into(),
            added: 5,
            place: Some(store::Place {
                chapter: "c3".into(),
                number: 3.0,
                fraction: 0.5,
                at: 9,
                ..Default::default()
            }),
            read: ["c1".to_string(), "c2".to_string()].into(),
            ..Default::default()
        });
        here.books.push(store::Kept { key: "sumi:0a1b2c3d-7".into(), title: "My own scans".into(), read: ["c1".to_string()].into(), ..Default::default() });
        let mut there = store::Store::default();
        take_places(&mut there, &places(&here));
        assert!(there.books.is_empty(), "a place without its book waits");
        take_books(&mut there, &books(&here));
        take_places(&mut there, &places(&here));
        assert_eq!((books(&there), places(&there)), (books(&here), places(&here)));
        assert_eq!(there.books.len(), 1, "a book of one's own files stays where they are");
        assert_eq!(there.get("anilist:30013").unwrap().opened, 9);
        let mut odd = Map::new();
        odd.insert("rr:21220".into(), json!({ "title": "x" }));
        odd.insert("anilist:30013".into(), Value::Null);
        take_books(&mut there, &odd);
        assert!(there.books.is_empty());
    }

    /// What the other device had from a source is a stranger's here too.
    #[test]
    fn the_words_of_another_device_are_cleaned() {
        let mut here = store::Store::default();
        for (cover, kept) in [("https://a.example/c.jpg", true), ("http://a.example/c.jpg", false), ("file:///etc/passwd", false), ("sumi:cover:0a1b2c3d-7", false)] {
            let mut new = Map::new();
            new.insert("anilist:1".into(), json!({ "title": format!("One\u{202e}\u{1b}[2J{}", "x".repeat(5000)), "cover": cover }));
            take_books(&mut here, &new);
            let k = here.get("anilist:1").unwrap();
            assert!(k.title.starts_with("One") && !k.title.contains(['\u{202e}', '\u{1b}']) && k.title.chars().count() <= 301, "{:?}", k.title);
            assert_eq!(k.cover, if kept { cover } else { "" });
        }
    }
}

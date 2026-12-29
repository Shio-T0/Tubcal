//! Read on Android: the desktop room's sites, chapters and desk, and the calls
//! Kotlin makes to them (rooms/read). AniList is a library of its own here
//! (native/anilist): Kotlin asks it and brings what it says.
#![allow(dead_code)]

use tubcal_core::*;

/// Nothing in this library asks AniList itself.
mod api {
    use serde_json::Value;

    pub struct Api;

    pub fn api() -> Api {
        Api
    }

    impl Api {
        pub fn get(&self, _: &str) -> Result<Value, String> {
            Err("AniList is asked elsewhere.".into())
        }
        pub fn post(&self, _: &str, _: &Value) -> Result<Value, String> {
            Err("AniList is asked elsewhere.".into())
        }
    }

    pub fn query(_: &[(&str, &str)]) -> String {
        String::new()
    }
}

#[path = "../../../../desktop/modules/read/src/read"]
mod read {
    pub mod anilist;
    pub mod ao3;
    pub mod gather;
    pub mod kakuyomu;
    pub mod kept_pages;
    pub mod mangaplus;
    pub mod model;
    pub mod narou;
    pub mod net;
    pub mod proto;
    pub mod royalroad;
    pub mod share;
    pub mod source;
    pub mod store;
    pub mod text;
    pub mod webtoon;
}

use bridge::{Answer, n, s, yes};
use read::anilist::Media;
use read::gather::*;
use read::model::{Book, Card, Chapter, Content, Kind};
use read::{anilist, kept_pages, net, share, source, store};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

phone!("tubcal/read/Lib", open, call);

fn open() -> Result<(), String> {
    // your desk is there in a private session too: it only isn't written
    store::reload();
    net::prune();
    kept_pages::prune();
    Ok(())
}

// ── the books that are open ─────────────────────────────────────────────────

static OPEN: Mutex<Vec<Arc<Book>>> = Mutex::new(Vec::new());

fn remember(b: Book) -> Arc<Book> {
    let b = Arc::new(b);
    let mut open = OPEN.lock().unwrap();
    open.retain(|x| x.key != b.key);
    open.push(b.clone());
    if open.len() > 4 {
        open.remove(0);
    }
    b
}

fn the_book(key: &str) -> Result<Arc<Book>, String> {
    if let Some(b) = OPEN.lock().unwrap().iter().find(|b| b.key == key) {
        return Ok(b.clone());
    }
    source::book(key, 6 * 3600).map(remember)
}

fn list(a: &Value, k: &str) -> Vec<String> {
    a[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

// ── as Kotlin has them ──────────────────────────────────────────────────────

fn base(key: &str, title: &str, native: &str, author: &str, cover: &str, kind: Kind) -> Value {
    let (seal, site) = source::split(key).map(|(s, _)| (s.seal, s.name)).unwrap_or(("AL", "AniList"));
    json!({
        "key": key, "title": title, "native": if native == title { "" } else { native }, "author": author, "cover": cover,
        "kind": kind.key(), "word": kind.word(), "seal": seal, "site": site,
    })
}

fn kept_row(k: &store::Kept) -> Value {
    let mut b = base(&k.key, &k.title, &k.native, &k.author, &k.cover, k.kind);
    let progress = if k.chapters > 0 { (k.read.len() as f32 / k.chapters as f32).min(1.0) } else { 0.0 };
    b["note"] = json!(place_note(k));
    b["progress"] = json!(progress);
    b["fresh"] = json!(k.fresh);
    b["adult"] = json!(k.adult);
    b["kept"] = json!(true);
    b["done"] = json!(k.done);
    b["at"] = json!(k.place.as_ref().map(|p| p.at).unwrap_or(0));
    b["added"] = json!(k.added);
    // straight back to where you stopped, unless that chapter is finished
    b["chapter"] = json!(k.place.as_ref().filter(|p| !k.read.contains(&p.chapter)).map(|p| p.chapter.as_str()).unwrap_or(""));
    b
}

fn card_row(c: &Card) -> Value {
    let kept = store::read(|s| s.get(&c.key).cloned());
    let mut b = match &kept {
        Some(k) => kept_row(k),
        None => base(&c.key, &c.title, &c.native, &c.author, &c.cover, c.kind),
    };
    if s(&b, "cover").is_empty() {
        b["cover"] = json!(c.cover);
    }
    b["line"] = json!(c.line);
    b["summary"] = json!(c.summary.chars().take(400).collect::<String>());
    b["adult"] = json!(c.adult);
    b
}

fn media_row(m: &Media) -> Value {
    let key = book_key_for(m);
    let mut b = base(&key, &m.title, &m.native(), &m.author_line(), &m.cover(), m.kind());
    b["media"] = json!(m.id);
    if let Some(e) = &m.entry {
        let total = m.chapters.unwrap_or(0);
        let note = match (e.progress, total) {
            (0, _) => String::new(),
            (p, 0) => fmt::plural_of(p as usize, "chapter read", "chapters read"),
            (p, t) => format!("Chapter {p} of {t}"),
        };
        b["status"] = json!(anilist::status_word(&e.status));
        b["note"] = json!(note);
        b["progress"] = json!(if total > 0 { (e.progress as f32 / total as f32).min(1.0) } else { 0.0 });
        b["at"] = json!(e.updated_at);
    }
    b["line"] = json!(m.genres.iter().take(3).cloned().collect::<Vec<_>>().join(" · "));
    b["summary"] = json!(clean_description(m.description.as_deref().unwrap_or("")).chars().take(400).collect::<String>());
    b["adult"] = json!(m.adult);
    if let Some(k) = store::read(|s| s.get(&key).cloned()) {
        b["kept"] = json!(true);
        b["fresh"] = json!(k.fresh);
    }
    b
}

fn media_of(v: &Value) -> Result<Media, String> {
    serde_json::from_value(v.clone()).map_err(|_| "AniList's answer couldn't be read.".to_string())
}

/// A story in one piece: its only chapter has the book's own name, which is said once.
fn sole(b: &Book, title: &str) -> bool {
    b.chapters.len() == 1 && (title.trim() == b.title.trim() || title.is_empty() && b.status == "Complete")
}

/// The way in: your place, the chapter after it, or the first.
fn start(b: &Book, kept: Option<&store::Kept>) -> Value {
    let Some((c, again)) = start_point(b, kept) else { return Value::Null };
    if sole(b, &c.title) {
        let label = if again { "Read it again" } else if kept.is_some_and(|k| k.place.is_some()) { "Continue" } else { "Start reading" };
        let note = kept.filter(|k| k.place.is_some() && !again).map(place_note).unwrap_or_default();
        return json!({ "id": c.id, "label": label, "note": note });
    }
    let name = chapter_name(b.kind, c.number, &c.title);
    let brief = if c.number > 0.0 { chapter_name(b.kind, c.number, "") } else { short(&name, 20) };
    let (label, note) = match (kept.and_then(|k| k.place.as_ref()), again) {
        (_, true) => ("Read it again".to_string(), String::new()),
        (Some(p), _) if p.chapter == c.id => (format!("Continue: {brief}"), kept.map(place_note).unwrap_or_default()),
        (Some(_), _) => (format!("Next: {brief}"), if brief == name { String::new() } else { name }),
        (None, _) => ("Start reading".to_string(), name),
    };
    json!({ "id": c.id, "label": label, "note": note })
}

fn book_page(b: &Book, before: i64) -> Value {
    let kept = store::read(|s| s.get(&b.key).cloned());
    let mut v = base(&b.key, &b.title, &b.native, &b.author, &b.cover, b.kind);
    let locked = locked_words(b);
    let mut stats: Vec<String> = Vec::new();
    if !b.stats.is_empty() {
        stats.push(b.stats.clone());
    }
    if let Some(latest) = b.open_chapters().map(|c| c.at).max().filter(|t| *t > 0) {
        stats.push(format!("latest {}", fmt::ago(latest)));
    }
    let here = kept.as_ref().and_then(|k| k.place.as_ref()).map(|p| p.chapter.clone()).unwrap_or_default();
    let chapters: Vec<Value> = b
        .chapters
        .iter()
        .map(|c| {
            let read = kept.as_ref().is_some_and(|k| k.read.contains(&c.id));
            json!({
                "id": c.id, "title": if c.title.is_empty() { chapter_name(b.kind, c.number, "") } else { c.title.clone() }, "number": number_text(c.number),
                "at": c.at, "part": c.part, "read": read, "locked": c.locked, "fresh": before > 0 && c.at > before && !read && !c.locked,
            })
        })
        .collect();
    v["summary"] = json!(story_part(&b.summary));
    v["state"] = json!(b.status);
    v["stats"] = json!(stats.join(" · "));
    v["tags"] = json!(b.tags.iter().take(16).collect::<Vec<_>>());
    // MANGA Plus's own words say what the locked note does
    v["about"] = json!(if b.key.starts_with("mplus:") && !locked.is_empty() { "" } else { b.note.as_str() });
    v["locked"] = json!(locked);
    v["url"] = json!(b.url);
    v["lang"] = json!(b.lang);
    v["adult"] = json!(b.adult);
    v["open"] = json!(b.open_chapters().count());
    v["kept"] = json!(kept.is_some());
    v["media"] = json!(store::read(|s| s.media_for(&b.key)));
    v["here"] = json!(here);
    v["start"] = start(b, kept.as_ref());
    v["chapters"] = json!(chapters);
    v
}

/// A title on AniList that isn't matched to a site's book.
fn title_page(m: &Media) -> Value {
    let mut v = media_row(m);
    let status = match m.status.as_deref() {
        Some("FINISHED") => "Complete",
        Some("RELEASING") => "Ongoing",
        Some("HIATUS") => "On hiatus",
        Some("NOT_YET_RELEASED") => "Not released yet",
        _ => "",
    };
    let mut stats = Vec::new();
    if let Some(n) = m.chapters {
        stats.push(fmt::plural_of(n as usize, "chapter", "chapters"));
    }
    if let Some(n) = m.volumes {
        stats.push(fmt::plural_of(n as usize, "volume", "volumes"));
    }
    if let Some(y) = m.year {
        stats.push(format!("from {y}"));
    }
    if let Some(n) = m.score.filter(|s| *s > 0) {
        stats.push(format!("{n}% on AniList"));
    }
    v["key"] = json!(format!("anilist:{}", m.id));
    v["seal"] = json!("AL");
    v["site"] = json!("AniList");
    v["summary"] = json!(clean_description(m.description.as_deref().unwrap_or("")));
    v["state"] = json!(status);
    v["stats"] = json!(stats.join(" · "));
    v["tags"] = json!(m.genres);
    v["about"] = json!(sold(m));
    v["url"] = json!(format!("https://anilist.co/manga/{}", m.id));
    v
}

/// The chapter's name, and the ones either side.
fn head(b: &Book, id: &str) -> Value {
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let at = open.iter().position(|c| c.id == id);
    let (i, this) = b.chapter(id).map(|(i, c)| (i, c.clone())).unwrap_or_default();
    let next = at.and_then(|i| open.get(i + 1));
    let prev = at.and_then(|i| i.checked_sub(1)).and_then(|i| open.get(i));
    let skipped = next.map(|n| b.chapters[i + 1..].iter().take_while(|c| c.id != n.id).filter(|c| c.locked).count()).unwrap_or(0);
    let side = |c: Option<&&Chapter>| c.map(|c| json!({ "id": c.id, "name": chapter_name(b.kind, c.number, &c.title) }));
    let note = if skipped > 0 { format!("{} in between aren't free to read here.", fmt::plural_of(skipped, "chapter", "chapters")) } else { String::new() };
    let one = sole(b, &this.title);
    let name = if one { b.title.clone() } else { chapter_name(b.kind, this.number, &this.title) };
    let of = at.filter(|_| !one).map(|i| format!("{} of {}", i + 1, open.len())).unwrap_or_default();
    json!({
        "book": if one { &b.author } else { &b.title }, "cover": b.cover, "author": b.author, "kind": b.kind.key(), "lang": b.lang, "number": this.number,
        "name": name, "of": of,
        "url": if this.url.is_empty() { b.url.clone() } else { this.url }, "next": side(next), "prev": side(prev), "skipped": note,
        "complete": b.status == "Complete",
    })
}

/// Books from their sites again: each site on a thread of its own, one book after another.
fn look(keys: Vec<String>, ttl: i64) -> usize {
    let mut by_site: HashMap<String, Vec<String>> = HashMap::new();
    for k in keys {
        by_site.entry(k.split(':').next().unwrap_or("").to_string()).or_default().push(k);
    }
    let res: Vec<(String, Result<Book, String>)> = std::thread::scope(|t| {
        let each: Vec<_> = by_site.into_values().map(|keys| t.spawn(move || keys.into_iter().map(|k| (k.clone(), source::book(&k, ttl))).collect::<Vec<_>>())).collect();
        each.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    take(res)
}

fn call(what: &str, a: Value) -> Answer {
    let key = s(&a, "key");
    match what {
        // what a private session read is forgotten with it
        "private" => {
            if !yes(&a, "on") {
                store::reload();
            }
            Ok(Value::Null)
        }
        "desk" => Ok(json!(store::read(|s| s.books.iter().map(kept_row).collect::<Vec<_>>()))),
        "sources" => Ok(json!(
            source::SOURCES
                .iter()
                .map(|x| {
                    let lists: Vec<Value> = x.lists.iter().map(|(k, name)| json!({ "id": k, "name": name })).collect();
                    json!({ "id": x.id, "name": x.name, "seal": x.seal, "about": x.about, "lists": lists })
                })
                .collect::<Vec<_>>()
        )),
        "browse" => Ok(json!(source::browse(s(&a, "site"), s(&a, "list"))?.iter().map(card_row).collect::<Vec<_>>())),
        "search" => Ok(json!(source::search(s(&a, "site"), s(&a, "q"))?.iter().map(card_row).collect::<Vec<_>>())),
        // an address of one of the sites: its book
        "key_of" => Ok(json!(source::key_of_url(s(&a, "url")))),

        // ── a book ──
        "known" => Ok(store::read(|s| s.get(key).map(kept_row)).unwrap_or(Value::Null)),
        "book" => {
            let before = store::read(|s| s.get(key).map(|k| k.opened).unwrap_or(0));
            let b = remember(source::book(key, if yes(&a, "force") { 60 } else { 30 * 60 })?);
            store::change(|s| {
                if let Some(k) = s.get_mut(&b.key) {
                    k.refresh(&b);
                    k.opened = fmt::now();
                    k.fresh = 0;
                }
            });
            // `seen` is when the page was first opened: what's new stays marked while it's up
            let seen = n(&a, "seen");
            let seen = if seen > 0 { seen } else { before };
            let mut v = book_page(&b, seen);
            v["seen"] = json!(seen);
            Ok(v)
        }
        // the same page after a mark or a chapter, without asking the site
        "page" => {
            let mut v = book_page(&*the_book(key)?, n(&a, "seen"));
            v["seen"] = json!(n(&a, "seen"));
            Ok(v)
        }
        "keep" => {
            if yes(&a, "on") {
                let b = the_book(key)?;
                store::change(|s| s.keep(&b).opened = fmt::now());
                return Ok(Value::Null);
            }
            let was = store::read(|s| s.get(key).cloned());
            store::change(|s| s.books.retain(|k| k.key != key));
            Ok(json!(was))
        }
        "put_back" => {
            let k: store::Kept = serde_json::from_value(a["kept"].clone()).map_err(|_| "The change couldn't be undone.")?;
            store::change(|s| {
                if s.get(&k.key).is_none() {
                    s.books.push(k);
                }
            });
            Ok(Value::Null)
        }
        // chapters read, or not; the ones that changed
        "mark" => {
            let b = the_book(key)?;
            let (ids, on) = (list(&a, "ids"), yes(&a, "on"));
            Ok(json!(store::change(|s| {
                let k = s.keep(&b);
                let changed: Vec<String> = ids.into_iter().filter(|id| if on { k.read.insert(id.clone()) } else { k.read.remove(id) }).collect();
                k.refresh(&b);
                changed
            })))
        }

        // ── AniList, as Kotlin brings it ──
        "lists" => {
            let lists: Vec<anilist::List> = serde_json::from_value(a["lists"].clone()).map_err(|_| "AniList's list couldn't be read.")?;
            // AniList's own links to a site match a title to its book
            let links: Vec<(i64, String)> = lists.iter().flat_map(|l| l.entries.iter()).filter_map(|m| m.book_key().map(|k| (m.id, k))).collect();
            if store::read(|s| links.iter().any(|(id, key)| s.book_for(*id).is_none() && s.media_for(key) == 0)) {
                store::change(|s| {
                    for (id, key) in &links {
                        if s.book_for(*id).is_none() && s.media_for(key) == 0 {
                            s.link(*id, key);
                        }
                    }
                });
            }
            let out: Vec<Value> = lists.iter().map(|l| json!({ "status": l.status, "books": l.entries.iter().map(media_row).collect::<Vec<_>>() })).collect();
            Ok(json!(out))
        }
        "title" => Ok(title_page(&media_of(&a["media"])?)),
        // where it can be read, by its names
        "elsewhere" => {
            let m = media_of(&a["media"])?;
            let off = list(&a, "off");
            let mut asked = asks(&m);
            asked.retain(|(site, _)| !off.iter().any(|x| x == site));
            Ok(json!(elsewhere(&m, asked).iter().map(card_row).collect::<Vec<_>>()))
        }
        // the title a book is, among what AniList found (0: none of them)
        "match" => {
            let b = the_book(key)?;
            let found: Vec<Media> = serde_json::from_value(a["found"].clone()).map_err(|_| "AniList's answer couldn't be read.")?;
            let m = anilist::best_match(&b.title, &b.native, b.kind, &found);
            store::change(|s| match &m {
                Some(m) => s.link(m.id, key),
                None => {
                    if let Some(k) = s.get_mut(key) {
                        k.anilist = -1;
                    }
                }
            });
            Ok(json!(m.map(|m| m.id).unwrap_or(0)))
        }
        "link" => {
            store::change(|s| s.link(n(&a, "media"), key));
            Ok(Value::Null)
        }
        "book_for" => Ok(json!(store::read(|s| s.book_for(n(&a, "media"))))),

        // ── reading ──
        "head" => Ok(head(&*the_book(key)?, s(&a, "chapter"))),
        "chapter" => {
            let (b, id) = (the_book(key)?, s(&a, "chapter"));
            let c = source::chapter(&b, id)?;
            let place = store::change(|s| {
                let k = s.keep(&b);
                k.opened = fmt::now();
                k.fresh = 0;
                k.place.clone()
            });
            // a finished chapter opened again starts at its start
            let place = place.filter(|p| p.chapter == id).filter(|p| p.fraction < 0.98 && !(p.pages > 1 && p.page + 1 >= p.pages));
            let minutes = (c.words() as f64 / 250.0).round() as i64;
            let mode = match &c {
                Content::Pages { .. } if b.kind == Kind::Webtoon => "strip",
                Content::Pages { .. } => "pages",
                Content::Text { .. } => "text",
            };
            let mut v = serde_json::to_value(&c).map_err(|_| "This chapter couldn't be read.")?;
            // held wide, pages go two by two
            if let Content::Pages { pages } = &c {
                v["spreads"] = json!(group_pages(pages, true).into_iter().map(|(a, b)| [Some(a), b].into_iter().flatten().collect::<Vec<_>>()).collect::<Vec<_>>());
            }
            v["mode"] = json!(mode);
            v["minutes"] = json!(minutes);
            v["place"] = json!(place);
            Ok(v)
        }
        // the next chapter, fetched while this one is read: its first pictures
        "ahead" => Ok(json!(match source::chapter(&*the_book(key)?, s(&a, "chapter"))? {
            Content::Pages { pages } => pages.into_iter().take(3).map(|p| p.url).collect::<Vec<_>>(),
            Content::Text { .. } => Vec::new(),
        })),
        // a page's picture as a file, or the address again when any reader of pictures can have it
        "picture" => {
            let url = s(&a, "url");
            if !net::is_picture_host(url) {
                return Ok(json!(url));
            }
            let path = kept_pages::path(url);
            if !path.exists() {
                let bytes = net::picture(url)?;
                local::write_private(&path, &bytes, false).map_err(|_| "This phone is out of storage for the picture.")?;
            }
            Ok(json!(path))
        }
        // where you are in a chapter
        "place" => {
            let (b, id) = (the_book(key)?, s(&a, "chapter"));
            let c = b.chapter(id).map(|(_, c)| c.clone()).unwrap_or_default();
            let place = store::Place { chapter: id.into(), title: c.title, number: c.number, page: n(&a, "page") as i32, pages: n(&a, "pages") as i32, fraction: a["fraction"].as_f64().unwrap_or(0.0) as f32, at: fmt::now() };
            store::change(|s| s.keep(&b).place = Some(place));
            Ok(Value::Null)
        }
        // the end of a chapter: it's read, and this is what AniList can hear
        "finished" => {
            let (b, id) = (the_book(key)?, s(&a, "chapter"));
            let c = b.chapter(id).map(|(_, c)| c.clone()).ok_or("This chapter is no longer listed.")?;
            let media = store::change(|s| {
                let k = s.keep(&b);
                k.read.insert(id.to_string());
                k.refresh(&b);
                s.media_for(key)
            });
            Ok(json!({ "media": media, "number": c.number.floor() as i64, "name": chapter_name(b.kind, c.number, "") }))
        }

        // ── new chapters ──
        "look" => {
            let (every, off, force) = (n(&a, "every"), list(&a, "off"), yes(&a, "force"));
            let now = fmt::now();
            let keys: Vec<String> = store::read(|s| {
                let on = |k: &&store::Kept| !off.iter().any(|x| k.key.starts_with(&format!("{x}:")));
                s.books.iter().filter(|k| !k.done).filter(on).filter(|k| force || (every > 0 && now - k.looked >= every)).map(|k| k.key.clone()).collect()
            });
            if keys.is_empty() {
                return Ok(json!({ "new": 0, "books": [] }));
            }
            let had: HashMap<String, usize> = store::read(|s| s.books.iter().map(|k| (k.key.clone(), k.fresh)).collect());
            let new = look(keys, if force { 120 } else { (every - 120).max(120) });
            let books: Vec<Value> = store::read(|s| s.books.iter().filter(|k| k.fresh > had.get(&k.key).copied().unwrap_or(0)).map(kept_row).collect());
            Ok(json!({ "new": new, "books": books }))
        }

        // ── in step with the computer ──
        "shares" => Ok(store::read(|s| json!({ "books": share::books(s), "places": share::places(s) }))),
        "take" => {
            let none = Map::new();
            store::change(|s| {
                share::take_books(s, a["books"].as_object().unwrap_or(&none));
                share::take_places(s, a["places"].as_object().unwrap_or(&none));
            });
            Ok(Value::Null)
        }
        _ => Err(format!("Read doesn't know \"{what}\".")),
    }
}

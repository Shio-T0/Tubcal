//! Read on Android: the desktop room's titles, sources and desk, and the calls Kotlin
//! makes to them (rooms/read). AniList is a library of its own here (native/anilist):
//! Kotlin asks it and brings what it says.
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
            Err("AniList couldn't be reached.".into())
        }
        pub fn post(&self, _: &str, _: &Value) -> Result<Value, String> {
            Err("AniList couldn't be reached.".into())
        }
    }

    pub fn query(_: &[(&str, &str)]) -> String {
        String::new()
    }
}

#[path = "../../../../desktop/modules/read/src/read"]
mod read {
    pub mod anilist;
    pub mod built_in;
    pub mod cache;
    pub mod gather;
    pub mod kept_pages;
    pub mod model;
    pub mod seek;
    pub mod share;
    pub mod shops;
    pub mod store;
    pub mod sumidoku;
    pub mod text;
    pub mod title;
    pub mod works;
}

use bridge::{Answer, n, s, yes};
use read::anilist::Media;
use read::gather::*;
use read::model::{Book, Card, Chapter, Content, Kind};
use read::{anilist, cache, kept_pages, seek, share, shops, store, sumidoku, title, works};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

phone!("tubcal/read/Lib", open, call);

fn open() -> Result<(), String> {
    // your desk is there in a private session too: it only isn't written
    store::reload();
    cache::prune();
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
    works::book(key, 6 * cache::HOUR).map(remember)
}

fn list(a: &Value, k: &str) -> Vec<String> {
    a[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

// ── as Kotlin has them ──────────────────────────────────────────────────────

fn base(c: &Card) -> Value {
    json!({
        "key": c.key, "title": c.title, "native": if c.native == c.title { "" } else { &c.native }, "author": c.author, "cover": c.cover,
        "kind": c.kind.key(), "line": c.line, "adult": c.adult, "own": store::media_of(&c.key) == 0,
    })
}

fn kept_row(k: &store::Kept) -> Value {
    let mut b = base(&Card { key: k.key.clone(), title: k.title.clone(), native: k.native.clone(), author: k.author.clone(), cover: k.cover.clone(), kind: k.kind, line: String::new(), adult: k.adult });
    let progress = if k.chapters > 0 { (k.read.len() as f32 / k.chapters as f32).min(1.0) } else { 0.0 };
    b["note"] = json!(place_note(k));
    b["progress"] = json!(progress);
    b["fresh"] = json!(k.fresh);
    b["kept"] = json!(true);
    b["done"] = json!(k.done);
    b["at"] = json!(k.place.as_ref().map(|p| p.at).unwrap_or(0));
    b["added"] = json!(k.added);
    // straight back to where you stopped, unless that chapter is finished
    b["chapter"] = json!(k.place.as_ref().filter(|p| !k.read.contains(&p.chapter)).map(|p| p.chapter.as_str()).unwrap_or(""));
    b
}

fn card_row(c: &Card) -> Value {
    match store::read(|s| s.get(&c.key).map(kept_row)) {
        Some(mut b) => {
            b["line"] = json!(c.line);
            b
        }
        None => base(c),
    }
}

fn media_row(m: &Media) -> Value {
    let mut b = card_row(&Card { line: title::line(m), ..m.card() });
    b["media"] = json!(m.id);
    b["score"] = json!(m.score.unwrap_or(0));
    if let Some(e) = &m.entry {
        let total = m.chapters.unwrap_or(0);
        b["status"] = json!(anilist::status_word(&e.status));
        b["entry"] = json!({ "progress": e.progress, "total": total });
        // the list has its own word for how far you are
        b["note"] = json!(match (e.progress, total) {
            (0, _) => String::new(),
            (p, 0) => fmt::plural_of(p as usize, "chapter read", "chapters read"),
            (p, t) => format!("Chapter {p} of {t}"),
        });
        b["progress"] = json!(if total > 0 { (e.progress as f32 / total as f32).min(1.0) } else { 0.0 });
        b["at"] = json!(e.updated_at);
    }
    b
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
        (at, _) if at.is_some() || kept.is_some_and(|k| !k.read.is_empty()) => (format!("Next: {brief}"), if brief == name { String::new() } else { name }),
        _ => ("Start reading".to_string(), name),
    };
    json!({ "id": c.id, "label": label, "note": note })
}

fn book_page(b: &Book, before: i64) -> Value {
    let kept = store::read(|s| s.get(&b.key).cloned());
    let mut v = base(&Card { key: b.key.clone(), title: b.title.clone(), native: b.native.clone(), author: b.author.clone(), cover: b.cover.clone(), kind: b.kind, line: String::new(), adult: b.adult });
    let here = kept.as_ref().and_then(|k| k.place.as_ref()).map(|p| p.chapter.clone()).unwrap_or_default();
    let chapters: Vec<Value> = b
        .chapters
        .iter()
        .map(|c| {
            let read = kept.as_ref().is_some_and(|k| k.read.contains(&c.id));
            json!({
                "id": c.id, "title": if c.title.is_empty() { chapter_name(b.kind, c.number, "") } else { c.title.clone() }, "number": number_text(c.number),
                "at": c.at, "part": c.part, "read": read, "locked": c.locked, "fresh": before > 0 && c.at > before && !read && !c.locked, "here": b.downloaded.contains(&c.id),
            })
        })
        .collect();
    let latest = b.open_chapters().map(|c| c.at).max().filter(|t| *t > 0);
    v["from"] = json!(b.from);
    v["source"] = json!(b.source);
    v["summary"] = json!(story_part(&b.summary));
    v["state"] = json!(b.status);
    v["tags"] = json!(b.tags.iter().take(16).collect::<Vec<_>>());
    v["locked"] = json!(locked_words(b));
    v["latest"] = json!(latest.map(|t| format!("Latest {}", fmt::ago(t))).unwrap_or_default());
    v["url"] = json!(b.url);
    v["open"] = json!(b.open_chapters().count());
    v["kept"] = json!(kept.is_some());
    v["downloads"] = download_offers(b, kept.as_ref()).into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
    v["media"] = json!(works::media_for(&b.key));
    v["here"] = json!(here);
    v["start"] = start(b, kept.as_ref());
    v["chapters"] = json!(chapters);
    v["seen"] = json!(before);
    v
}

fn offer_row(o: &seek::Offer) -> Value {
    let mut line = vec![if o.chapters == 0 { "No chapters".to_string() } else { chapters_of(o.chapters) }];
    if o.latest > 0.0 && o.latest.floor() as usize != o.chapters {
        line.push(format!("up to {}", number_text(o.latest)));
    }
    if o.lang != sumidoku::my_language() && !o.lang.is_empty() {
        line.push(shops::language(&o.lang));
    }
    json!({ "from": o.from, "title": o.title, "author": o.author, "cover": o.cover, "source": o.source, "chapters": o.chapters, "line": line.join(" · ") })
}

fn opened(o: works::Opened, seen: i64) -> Value {
    let book = o.book.map(|b| {
        let before = store::read(|s| s.get(&b.key).map(|k| k.opened).unwrap_or(0));
        let b = remember(b);
        if store::read(|s| s.get(&b.key).is_some()) {
            store::change(|s| s.keep(&b).visit());
        }
        // `seen` is when the page was first opened: what's new stays marked while it's up
        book_page(&b, if seen > 0 { seen } else { before })
    });
    json!({ "state": o.state, "book": book, "offers": o.offers.iter().map(offer_row).collect::<Vec<_>>(), "asked": o.asked, "silent": o.silent, "said": o.said, "old": o.old })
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
    let note = if skipped > 0 { format!("{} in between {} locked.", chapters_of(skipped), if skipped == 1 { "is" } else { "are" }) } else { String::new() };
    let one = sole(b, &this.title);
    let name = if one { b.title.clone() } else { chapter_name(b.kind, this.number, &this.title) };
    let of = at.filter(|_| !one).map(|i| format!("{} of {}", i + 1, open.len())).unwrap_or_default();
    json!({
        "book": if one { &b.author } else { &b.title }, "cover": b.cover, "author": b.author, "kind": b.kind.key(), "lang": b.lang, "number": this.number,
        "name": name, "of": of,
        "url": if this.url.is_empty() { b.url.clone() } else { this.url }, "next": side(next), "prev": side(prev), "skipped": note,
        "complete": b.status == "Complete", "ltr": b.ltr,
    })
}

fn done(res: Result<(), String>) -> Answer {
    res.map(|()| Value::Null)
}

fn call(what: &str, a: Value) -> Answer {
    let key = s(&a, "key");
    match what {
        // the phone's language, for sources that have several
        "speak" => {
            sumidoku::speak(s(&a, "lang"));
            Ok(Value::Null)
        }
        // what a private session read is forgotten with it
        "private" => {
            if !yes(&a, "on") {
                store::reload();
                cache::forget();
            }
            Ok(Value::Null)
        }
        "desk" => Ok(json!(store::read(|s| s.books.iter().map(kept_row).collect::<Vec<_>>()))),

        // ── the sources ──
        "sources" => Ok(json!(sumidoku::sources()?)),
        "stock" => Ok(json!({ "here": shops::installed()?, "lists": shops::lists()? })),
        "stock_offers" => Ok(json!(shops::offers(s(&a, "q"), s(&a, "lang"))?)),
        "stock_languages" => Ok(shops::languages_offered()?.iter().map(|l| json!({ "code": l.code, "name": l.name })).collect()),
        "stock_list_add" => done(shops::add_list(s(&a, "address"))),
        "stock_list_drop" => done(shops::drop_list(n(&a, "id"))),
        "stock_lists_read" => done(shops::read_lists()),
        "stock_install" => done(shops::install(n(&a, "list"), key).map(|_| ())),
        "stock_update" => done(shops::update(n(&a, "id"))),
        "stock_remove" => done(shops::remove(n(&a, "id"))),
        "stock_switch" => done(shops::switch(n(&a, "id"), yes(&a, "on"))),
        "stock_files" => Ok(json!(shops::own_folder()?.to_string_lossy())),
        // the book they are, put on the desk: who picks files wants to read them
        "stock_files_changed" => {
            let b = works::book(&shops::own_folder_changed(s(&a, "name"))?, 0)?;
            store::change(|s| s.keep(&b).visit());
            Ok(json!(b.key))
        }
        "stock_files_titles" => Ok(json!(shops::own_titles()?.into_iter().map(|(name, size)| json!({ "name": name, "size": size })).collect::<Vec<_>>())),
        "stock_files_drop" => done(shops::own_drop(s(&a, "name"))),
        // one that a title is read from is that title
        "files" => Ok(json!({
            "books": sumidoku::own_files()?.into_iter().map(|c| card_row(&Card { key: works::title_for(&c.key), ..c })).collect::<Vec<_>>(),
            "scanning": shops::scanning(),
        })),
        "files_scan" => done(shops::scan_all()),
        // one source's settings
        "knobs" => Ok(json!(shops::settings(n(&a, "id"))?)),
        "knob_set" => done(shops::set(n(&a, "id"), key, s(&a, "value"))),
        "knob_press" => done(shops::press(n(&a, "id"), key)),
        "knob_sign_in" => done(shops::sign_in(n(&a, "id"), key, s(&a, "name"), s(&a, "secret"))),
        "knob_page" => Ok(json!(shops::sign_in_page(n(&a, "id"), key)?)),
        "knob_page_done" => done(shops::signed_in_at(n(&a, "id"), key, s(&a, "words"))),
        "knob_cookies" => done(shops::sign_in_with(n(&a, "id"), key, s(&a, "words"))),
        "knob_sign_out" => done(shops::sign_out(n(&a, "id"), key)),

        // ── downloads ──
        "downloads" => Ok(json!(
            sumidoku::downloads()?
                .iter()
                .map(|l| {
                    let mut v = json!(l);
                    let key = works::title_for(&l.from);
                    if let Some(k) = store::read(|s| s.get(&key).cloned()) {
                        v["title"] = json!(k.title);
                        v["cover"] = json!(k.cover);
                    }
                    v["key"] = json!(key);
                    v
                })
                .collect::<Vec<_>>()
        )),
        "download" => {
            let (b, what) = (the_book(key)?, s(&a, "what"));
            if what == "delete" {
                let gone: Vec<String> = b.downloaded.iter().cloned().collect();
                sumidoku::undownload(&b, &gone)?;
                return Ok(json!("Deleted"));
            }
            let kept = store::read(|s| s.get(key).cloned());
            let mut ids = list(&a, "ids");
            if ids.is_empty() {
                ids = downloads_wanted(&b, kept.as_ref(), what);
            }
            let n = sumidoku::download(&b, &ids)?;
            store::change(|s| s.keep(&b).visit());
            Ok(json!(queued_words(n)))
        }
        "undownload" => {
            sumidoku::undownload(&*the_book(key)?, &list(&a, "ids"))?;
            Ok(Value::Null)
        }
        "download_again" => done(sumidoku::download_again(s(&a, "from"))),
        "undownload_all" => done(sumidoku::undownload_all(s(&a, "from"))),

        // ── AniList, as Kotlin brings it ──
        // what to ask it for a wall or a search
        "wall" => Ok(json!(anilist::wall_query(s(&a, "wall"), s(&a, "q"), s(&a, "genre"), n(&a, "page"), fmt::year_now()).into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>())),
        "walls" => Ok(json!({ "walls": anilist::WALLS.map(|(id, name)| json!({ "id": id, "name": name })), "genres": anilist::GENRES })),
        "titles" => {
            let all = anilist::shaped::<Vec<Media>>(a["items"].clone())?;
            works::glimpse(&all);
            Ok(json!(all.iter().map(media_row).collect::<Vec<_>>()))
        }
        "lists" => {
            let lists: Vec<anilist::List> = anilist::shaped(a["lists"].clone())?;
            let manga = |l: &anilist::List| l.entries.iter().filter(|m| m.kind() != Kind::Novel).cloned().collect::<Vec<_>>();
            Ok(json!(
                lists
                    .iter()
                    .map(|l| {
                        let all = manga(l);
                        works::glimpse(&all);
                        json!({ "status": l.status, "books": all.iter().map(media_row).collect::<Vec<_>>() })
                    })
                    .collect::<Vec<_>>()
            ))
        }
        // all of a title's page that isn't its chapters
        "sheet" => {
            let m = anilist::shaped::<Media>(a["media"].clone())?;
            works::meet(&m);
            let t = title::sheet(&m);
            let mut v = json!(t);
            // its own title as it stands on a book's spine, sign under sign
            v["signs"] = json!(if t.upright { t.native.chars().map(|c| title::upright(c).to_string()).collect::<Vec<_>>() } else { Vec::new() });
            Ok(v)
        }
        // the title a book of your own files is, among what AniList found (0: none of them)
        "match" => {
            let b = the_book(key)?;
            let id = anilist::best_match(&b.title, &b.native, Kind::Manga, &anilist::shaped::<Vec<Media>>(a["found"].clone())?).map(|m| m.id).unwrap_or(-1);
            works::matched(key, id);
            Ok(json!(id.max(0)))
        }
        // books from the sites Read had before: their titles are asked for one by one
        "moving" => Ok(works::moving().map(|k| json!({ "key": k.key, "title": k.title, "native": k.native, "novel": k.kind == Kind::Novel })).unwrap_or(Value::Null)),
        // the ones that are known but have no cover yet: "sheet" gives them one
        "undressed" => Ok(json!(works::undressed())),
        "moved" => {
            let k = works::moving().filter(|k| k.key == key).ok_or("That one is done.")?;
            works::moved(key, anilist::best_match(&k.title, &k.native, k.kind, &anilist::shaped::<Vec<Media>>(a["found"].clone())?).as_ref());
            Ok(Value::Null)
        }

        // ── a book ──
        // what's known of it here, to show before anybody is asked
        "known" => {
            let facts = works::known(store::media_of(key));
            let whole = facts.as_ref().is_some_and(|f| f.whole);
            Ok(match store::read(|s| s.get(key).map(kept_row)).or_else(|| facts.map(|f| base(&f.card))) {
                // enough to look for it in the sources, before AniList answers
                Some(mut b) => {
                    b["whole"] = json!(whole);
                    b
                }
                None => Value::Null,
            })
        }
        // what the sources that were slower than the others have said since
        "late" => Ok(seek::known(store::media_of(key)).map_or(Value::Null, |s| json!({ "offers": s.offers.iter().map(offer_row).collect::<Vec<_>>(), "silent": s.silent }))),
        "book" => {
            let settled = sumidoku::settle(key)?;
            Ok(opened(works::open(&settled, if yes(&a, "force") { 60 } else { 30 * 60 }, yes(&a, "again"))?, n(&a, "seen")))
        }
        // the same page after a mark or a chapter, without asking its source
        "page" => {
            let b = the_book(key)?;
            // a download changes what's here
            let b = if yes(&a, "fresh") { works::book(key, i64::MAX - 1).map(remember)? } else { b };
            Ok(book_page(&b, n(&a, "seen")))
        }
        // what the sources have by another name, and the one you chose
        "by_name" => {
            let (offers, silent) = seek::by_name(s(&a, "q"), &sumidoku::sources()?);
            Ok(json!({ "offers": offers.iter().map(|o| json!({ "from": o.from, "title": o.title, "author": o.author, "cover": o.cover, "source": o.source, "chapters": 0, "line": "" })).collect::<Vec<_>>(), "silent": silent }))
        }
        "choose" => {
            seek::choose(store::media_of(key), s(&a, "from"))?;
            Ok(opened(works::open(key, 30 * 60, false)?, n(&a, "seen")))
        }
        "keep" => {
            if yes(&a, "on") {
                match the_book(key) {
                    Ok(b) => store::change(|s| s.keep(&b).visit()),
                    // a title no source has can wait on your desk
                    Err(e) => {
                        let f = works::known(store::media_of(key)).ok_or(e)?;
                        store::change(|s| s.put(&f.card));
                    }
                }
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

        // ── reading ──
        "head" => Ok(head(&*the_book(key)?, s(&a, "chapter"))),
        "chapter" => {
            let (b, id) = (the_book(key)?, s(&a, "chapter"));
            let c = works::chapter(&b, id)?;
            let place = store::change(|s| {
                let k = s.keep(&b);
                k.visit();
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
        "ahead" => Ok(json!(match works::chapter(&*the_book(key)?, s(&a, "chapter"))? {
            Content::Pages { pages } => pages.into_iter().take(3).map(|p| p.url).collect::<Vec<_>>(),
            Content::Text { .. } => Vec::new(),
        })),
        // a page's picture as a file, or the address again when any reader of pictures can have it
        "picture" => {
            let url = s(&a, "url");
            if !sumidoku::is_picture(url) {
                return Ok(json!(url));
            }
            let path = kept_pages::path(url);
            if !path.exists() {
                let bytes = sumidoku::picture(url)?;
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
            store::change(|s| {
                let k = s.keep(&b);
                k.read.insert(id.to_string());
                k.refresh(&b);
            });
            Ok(json!({ "media": works::media_for(key), "number": c.number.floor() as i64, "name": chapter_name(b.kind, c.number, "") }))
        }

        // ── new chapters ──
        "look" => {
            let (every, force) = (n(&a, "every"), yes(&a, "force"));
            let keys = works::due(every, force);
            if keys.is_empty() {
                return Ok(json!({ "new": 0, "books": [] }));
            }
            let had: HashMap<String, usize> = store::read(|s| s.books.iter().map(|k| (k.key.clone(), k.fresh)).collect());
            let new = works::look(keys, if force { 120 } else { (every - 120).max(120) });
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

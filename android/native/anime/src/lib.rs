//! The Anime room on Android: the desktop room's episodes and streams, its reading
//! of what people write on AniList, and the calls Kotlin makes to them (rooms/anime).
//! AniList itself is in its own library (native/anilist), which Read uses too.
#![allow(dead_code)]

use tubcal_core::*;

/// Where the desktop's files look for the JSON helpers.
mod api {
    pub use tubcal_core::backend::kit::*;
}

#[path = "../../../../desktop/modules/anime/src/backend/mod.rs"]
mod episodes;

#[path = "../../../../desktop/modules/anime/src/anime"]
mod anime {
    pub mod bio;
    pub mod html;
    pub mod markup;
    pub mod md;
    pub mod shape;
    pub mod wanted;
}

use anime::{bio, html, markup, md, shape, wanted};
use api::{Get, Query, Service};
use bridge::{Answer, n, s, yes};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tubcal_core::backend::Backend;

phone!("tubcal/anime/Lib", open, call);

static APP: OnceLock<Backend> = OnceLock::new();
/// The titles Kotlin gave, for the episodes' own look at them.
static TITLES: Mutex<Option<HashMap<i64, Value>>> = Mutex::new(None);

struct Given;

impl Service for Given {
    fn answer(&self, _app: &Backend, method: &str, parts: &[&str], _q: &Query, _b: &Value) -> Option<api::Result<Value>> {
        match (method, parts) {
            ("GET", ["anime", "media", id]) => {
                let id: i64 = id.parse().ok()?;
                let m = TITLES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|t| t.get(&id).cloned());
                Some(m.ok_or_else(|| anyhow::anyhow!("Title unavailable.")))
            }
            _ => None,
        }
    }
}

/// What somebody wants from AniList in their own words: what Browse should ask for
/// (`args`, as its route has it), or a name.
fn plan(a: &Value) -> Value {
    let names = |k: &str| a[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
    let known = wanted::Vocabulary { genres: names("genres"), tags: names("tags") };
    let words = s(a, "words");
    let w = match wanted::plan(words, &known, chrono::Local::now()) {
        wanted::Plan::Titles(w) => w,
        wanted::Plan::Name(n, _) => return json!({ "name": n }),
        _ => return json!({ "name": words }),
    };
    let (from, to) = w.years.unwrap_or_default();
    let number = |n: i64| if n > 0 { n.to_string() } else { String::new() };
    let all = [
        ("genres", w.genres.join(",")),
        ("tags", w.tags.join(",")),
        ("formats", w.formats.join(",")),
        ("statuses", w.statuses.join(",")),
        ("season", w.season.clone()),
        ("year_from", number(if from <= 1900 { 0 } else { from as i64 })),
        ("year_to", number(to as i64)),
        ("episodes_min", number(w.episodes_min)),
        ("episodes_max", number(w.episodes_max)),
        ("country", w.country),
        ("list", if w.on_list == "0" { "out" } else { "" }.into()),
        ("sort", w.sort),
    ];
    let args: Vec<String> = all.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={v}")).collect();
    json!({ "args": args.join("&"), "season": w.season, "year": from })
}

fn open() -> Result<(), String> {
    let b = Backend::open(&local::state_dir(), local::private())?;
    b.add("", Arc::new(Given))?;
    let _ = APP.set(b);
    episodes::open(APP.get().expect("just set"))
}

fn app() -> &'static Backend {
    APP.get().expect("opened first")
}

fn know(m: &Value) -> i64 {
    let id = m.i("id").unwrap_or(0);
    TITLES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, m.clone());
    id
}

/// A title's episodes: AniList's own words and stills, and what the source has.
fn listing(m: &Value, source: &[Value]) -> Value {
    shape::episode_list(m, source).iter().map(|e| json!({ "number": e.number, "key": e.key, "title": e.title, "still": e.still })).collect()
}

fn post(x: &Value, shown: bool) -> Value {
    let p = html::post_with(s(x, "html"), shown, n(x, "limit").max(0) as usize, s(x, "tint"));
    json!({ "md": p.markdown, "pictures": p.pictures, "widths": p.widths, "spoilers": p.spoilers, "cut": p.cut })
}

fn block(b: &bio::Block) -> Value {
    use bio::Block::*;
    match b {
        Text { md, center, marker } => json!({ "k": "Text", "md": md, "center": center, "marker": marker }),
        Head { md, level, center } => json!({ "k": "Head", "md": md, "level": level, "center": center }),
        Code { text, center } => json!({ "k": "Code", "text": text, "center": center }),
        Picture { url, width, share, center } => json!({ "k": "Picture", "url": url, "width": width, "share": share, "center": center }),
        Card { id, marker } => json!({ "k": "Card", "id": id, "marker": marker }),
        Video { id, center } => json!({ "k": "Video", "id": id, "center": center }),
        Rule => json!({ "k": "Rule" }),
        Secret { n, fold, center } => json!({ "k": "Secret", "n": n, "fold": fold, "center": center }),
    }
}

fn call(what: &str, a: Value) -> Answer {
    match what {
        // what AniList knows of them; at once
        "listing" => Ok(listing(&a["media"], &[])),
        // and where they come from: slow the first time
        "episodes" => {
            let id = know(&a["media"]);
            app().put("/settings", &json!({ "anime_sub_pref": s(&a, "audio") }))?;
            let found = app().get(&format!("/anime/episodes/{id}"))?;
            Ok(listing(&a["media"], found.list("episodes")))
        }
        "forget" => app().post("/refresh?scope=anime", &json!({})),
        "key" => Ok(json!(shape::key_with_audio(s(&a, "key"), s(&a, "audio")))),
        "stream" => {
            know(&a["media"]);
            app().get(&format!("/anime/stream/{}", api::seg(s(&a, "key"))))
        }

        "plain" => Ok(json!(shape::plain(s(&a, "text")))),
        "saved" => Ok(shape::title_item(&a["media"])),
        "plan" => Ok(plan(&a)),
        // a page of posts at once, each cut to its own limit
        "posts" => Ok(a["posts"].as_array().map(|l| l.iter().map(|x| post(x, yes(x, "shown"))).collect()).unwrap_or_default()),
        // a draft, as it will look
        "draft" => Ok(post(&json!({ "html": markup::to_html(s(&a, "text")), "tint": s(&a, "tint") }), true)),
        // a character's or a person's words
        "words" => {
            let b = md::bio(s(&a, "text"), yes(&a, "shown"));
            Ok(json!({ "md": b.markdown, "spoilers": b.spoilers, "empty": b.empty }))
        }
        // somebody's own page
        "bio" => {
            let shown = bio::Shown { all: yes(&a, "all"), some: a["some"].as_array().map(|l| l.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect()).unwrap_or_default() };
            let parts = bio::parts(s(&a, "text"), &shown, s(&a, "tint"));
            let rows: Vec<Value> = parts
                .iter()
                .map(|p| {
                    json!({
                        "quote": p.quote,
                        "float": p.float.as_ref().map(|f| json!({ "url": f.url, "width": f.width, "right": f.right })),
                        "blocks": p.blocks.iter().map(block).collect::<Vec<_>>(),
                    })
                })
                .collect();
            let checks: Vec<Value> = if yes(&a, "check") { bio::checks(s(&a, "text")).iter().map(|c| json!({ "words": c.words, "start": c.start, "end": c.end })).collect() } else { Vec::new() };
            Ok(json!({ "parts": rows, "cards": bio::card_ids(&parts), "checks": checks }))
        }
        _ => Err(format!("Anime has no call named {what}.")),
    }
}

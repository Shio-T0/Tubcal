//! Playing a film, and what playing it leaves behind: your place in it, and a
//! line in the diary once you're past 80% of it. All of it stays on this
//! computer (a private session keeps nothing; the player doesn't call in).

use super::{ia, library, shape, store, wiki};
use crate::api::Get;
use crate::{fmt, toast};
use serde_json::{Value, json};

/// Past this share of it, it counts as watched.
pub const WATCHED_AT: f64 = 0.8;
/// Past this, your place is let go: you finished it.
const FINISHED_AT: f64 = 0.95;

/// Where to start: where you stopped, unless that was the very start or the end.
pub fn start_at(id: i64) -> f64 {
    match store::place(id) {
        Some(p) if p.dur > 0.0 && p.pos > 30.0 && p.pos / p.dur < FINISHED_AT => (p.pos - 2.0).max(0.0),
        _ => 0.0,
    }
}

/// The item the player plays: the film as Saved keeps it, with the way to
/// play it in `extra`.
pub fn item_for(f: &shape::Film, minutes: i64, source: Source) -> Value {
    let mut item = super::saved_item(f);
    let extra = item["extra"].as_object_mut().unwrap();
    extra.insert("length_seconds".into(), json!(minutes * 60));
    match source {
        Source::Archive(it) => {
            let rungs: Vec<Value> = it
                .rungs
                .iter()
                .map(|r| json!({ "height": r.height, "url": r.url, "bandwidth": if r.seconds > 0.0 { (r.size as f64 * 8.0 / r.seconds) as i64 } else { 0 } }))
                .collect();
            extra.insert("play_url".into(), json!(it.rungs.first().map(|r| r.url.clone()).unwrap_or_default()));
            extra.insert("rungs".into(), Value::Array(rungs));
            extra.insert("subs".into(), Value::Array(it.subs.iter().map(|s| json!({ "url": s.url, "label": s.label, "lang": s.lang, "machine": s.machine })).collect()));
            extra.insert("from".into(), json!("archive"));
            extra.insert("archive_id".into(), json!(it.id));
            if let Some(r) = it.rungs.first() {
                if r.seconds > 0.0 {
                    extra.insert("length_seconds".into(), json!(r.seconds));
                }
            }
        }
        Source::File(path) => {
            let subs: Vec<Value> = library::subtitles_beside(&path).into_iter().map(|(p, name)| json!({ "url": p, "label": name, "lang": lang_of(&name) })).collect();
            extra.insert("play_url".into(), json!(path));
            extra.insert("subs".into(), Value::Array(subs));
            extra.insert("from".into(), json!("file"));
        }
    }
    item
}

/// "Film.en.srt" → "en".
fn lang_of(name: &str) -> String {
    let parts: Vec<&str> = name.rsplitn(3, '.').collect();
    match parts.as_slice() {
        [_, l, _] if l.len() == 2 || l.len() == 3 => l.to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub enum Source {
    /// An Internet Archive item: its sizes go to the player, which picks
    /// one as Settings → Films says.
    Archive(ia::Item),
    /// A file of yours.
    File(String),
}

/// Play a film from a source, where you left off.
pub fn play(f: &shape::Film, minutes: i64, source: Source) {
    let start = start_at(f.id);
    crate::player::play(item_for(f, minutes, source), Some(start));
    if start > 0.0 {
        toast::say(&format!("From {}, where you stopped", fmt::length(start)));
    }
}

/// Keep the chosen address in the player only. Saved and the diary need
/// the same film identity whichever language or quality was chosen.
pub fn play_stream(f: &shape::Film, minutes: i64, stream: tubcal_core::backend::MovieStream) {
    if stream.is_p2p() && store::p2p_disabled() {
        toast::say("P2P is disabled in Film settings.");
        return;
    }
    let mut item = super::saved_item(f);
    item["extra"]["length_seconds"] = json!(minutes * 60);
    item["extra"]["from"] = json!("movie_api");
    crate::player::play_movie(item, start_at(f.id), stream);
}

/// What the player tells the room about its films.
pub struct Watch;

impl crate::player::Watcher for Watch {
    fn is_mine(&self, item: &Value) -> bool {
        item.at("extra").s("kind") == "film"
    }
    fn progress(&self, item: &Value, pos: f64, dur: f64) -> bool {
        progress(item, pos, dur);
        true
    }
    fn open_place(&self, place: &str) -> bool {
        let mine = place.starts_with("film:");
        if mine {
            super::go_to(place);
        }
        mine
    }
}

/// The player's progress (every few seconds, on pause, at the end).
pub fn progress(item: &Value, pos: f64, dur: f64) {
    if crate::local::private() {
        return;
    }
    let Some(id) = item.at("extra").i("film_id").filter(|i| *i != 0) else { return };
    if dur <= 0.0 {
        return;
    }
    let share = pos / dur;
    let now = fmt::now();
    store::change(|d| {
        if share >= FINISHED_AT {
            d.places.remove(&id);
        } else if pos > 30.0 {
            d.places.insert(id, store::Place { pos, dur, at: now });
        }
    });
    // what it is, for the diary and the side list, even when Wikipedia is away later
    let b = store::brief(id).unwrap_or_default();
    if b.title.is_empty() {
        store::remember(
            id,
            store::Brief {
                title: item.s("title").to_string(),
                year: item.at("extra").s("year").to_string(),
                wiki: item.at("extra").s("wiki").to_string(),
                poster: item.s("thumbnail").to_string(),
                runtime: (dur / 60.0).round() as i64,
                ..Default::default()
            },
        );
    }
    let mut newly = false;
    if share >= WATCHED_AT && !store::watched_since(id, now - 6 * 3600) {
        newly = store::mark_watched(id, now);
    }
    if newly {
        let title = item.s("title").to_string();
        toast::say(&format!("{title} is in your diary"));
        let off = store::read(|d| d.off_watchlist);
        if off && super::listed(id) {
            super::toggle_watchlist(id, Some(false));
        }
    }
    super::marks_changed();
    super::title::marks_changed(id);
}

/// An Internet Archive item's files (the metadata kept a week).
pub fn archive_item(id: &str) -> Result<ia::Item, String> {
    let v = wiki::cached(&format!("ia:meta:{id}"), wiki::WEEK, || ia::meta(id))?;
    Ok(ia::read_item(id, &v))
}

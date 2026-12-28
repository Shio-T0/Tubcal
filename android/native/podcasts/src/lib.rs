//! Podcasts on Android: the desktop room's shelf (feeds, episodes, your places,
//! marks and kept files), and the calls Kotlin makes to it (rooms/podcasts).
#![allow(dead_code)]

use tubcal_core::*;

#[path = "../../../../desktop/modules/podcasts/src/backend/mod.rs"]
mod backend;

use backend::{Choice, Episode, Found, FoundEpisode, GENRES, Mark, Shelf, Show, Wanted};
use bridge::{Answer, n, s, yes};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

phone!("tubcal/podcasts/Lib", open, call);

static SHELF: OnceLock<Shelf> = OnceLock::new();
/// Downloads that were asked to stop.
static STOPPED: Mutex<Option<HashSet<i64>>> = Mutex::new(None);

/// What a show says of itself, which often comes as a page's code, in plain words.
fn words(html: &str) -> String {
    let all = backend::plain(html);
    let mut out = String::new();
    for l in all.lines().map(str::trim) {
        if l.is_empty() && (out.is_empty() || out.ends_with("\n\n")) {
            continue;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim_end().to_string()
}

fn open() -> Result<(), String> {
    let b = tubcal_core::backend::Backend::open(&local::state_dir(), local::private())?;
    // the shelf's tidying asks what's saved; on the phone that's kept elsewhere (Shelf.kt)
    let shelf = Shelf::add(&b)?;
    let _ = shelf.podcasts_sweep();
    let _ = SHELF.set(shelf);
    Ok(())
}

fn api() -> &'static Shelf {
    SHELF.get().expect("opened first")
}

fn f(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn ids(v: &Value) -> Vec<i64> {
    v["ids"].as_array().map(|l| l.iter().filter_map(Value::as_i64).collect()).unwrap_or_default()
}

fn art(url: &str) -> String {
    url.strip_prefix("http://").map(|u| format!("https://{u}")).unwrap_or_else(|| url.to_string())
}

fn show(x: &Show) -> Value {
    json!({
        "id": x.id, "feed": x.feed_url, "title": x.title, "author": x.author, "about": words(&x.about), "image": art(&x.image), "site": x.site, "serial": x.serial,
        "explicit": x.explicit, "followed": x.followed, "checked": x.checked_at, "error": x.error, "speed": x.speed, "trim": x.trim_silence, "even": x.even_voice,
        "skip_start": x.skip_start, "skip_end": x.skip_end, "keep_newest": x.keep_newest, "oldest_first": x.oldest_first, "episodes": x.episodes,
        "unheard": x.unheard, "fresh": x.fresh, "latest": x.latest_at,
    })
}

fn label(e: &Episode) -> String {
    match (e.kind.as_str(), e.season, e.number) {
        ("trailer", ..) => "Trailer".into(),
        ("bonus", ..) => "Bonus".into(),
        (_, 0, 0) => String::new(),
        (_, 0, n) => format!("Episode {n}"),
        (_, s, 0) => format!("Season {s}"),
        (_, s, n) => format!("Season {s}, episode {n}"),
    }
}

fn episode(e: &Episode) -> Value {
    json!({
        "id": e.id, "show_id": e.podcast_id, "show": e.show, "title": e.title, "link": e.link, "image": art(&e.image), "gist": e.gist, "at": e.published_at,
        "duration": e.duration, "label": label(e), "number": e.number, "position": e.position, "played": e.played_at, "heard": e.heard, "fresh": e.fresh, "queued": e.queued,
        "kept": e.kept, "bytes": e.bytes, "transcript": e.transcript, "marks": e.marks,
    })
}

fn episodes(l: &[Episode]) -> Value {
    l.iter().map(episode).collect()
}

fn mark(m: &Mark) -> Value {
    json!({ "id": m.id, "episode": m.episode_id, "at": m.at, "note": m.note, "said": m.said, "made": m.made_at, "title": m.episode, "show": m.show, "image": art(&m.image) })
}

fn found(x: &Found) -> Value {
    json!({ "feed": x.feed_url, "title": x.title, "author": x.author, "image": art(&x.image), "genre": x.genre, "episodes": x.episodes, "latest": x.latest_at, "explicit": x.explicit })
}

fn found_episode(x: &FoundEpisode) -> Value {
    json!({ "feed": x.feed_url, "guid": x.guid, "title": x.title, "show": x.show, "image": art(&x.image), "about": words(&x.about), "at": x.published_at, "duration": x.duration })
}

/// Look at the feeds nobody has looked at for `seconds`, a few at a time.
fn look(seconds: i64) -> Answer {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let due = api().podcasts_due(seconds)?;
    let next = AtomicUsize::new(0);
    let (new, bad) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
    std::thread::scope(|t| {
        for _ in 0..due.len().min(6) {
            t.spawn(|| {
                while let Some(id) = due.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match api().podcast_look(*id) {
                        Ok(l) => new.lock().unwrap().extend(l),
                        Err(_) => _ = bad.fetch_add(1, Ordering::Relaxed),
                    }
                }
            });
        }
    });
    let new = new.into_inner().unwrap();
    let list: Vec<Episode> = new.iter().filter_map(|id| api().episode(*id).ok()).collect();
    Ok(json!({ "looked": due.len(), "new": episodes(&list), "bad": bad.into_inner() }))
}

fn choice(key: &str, v: &Value) -> Result<Choice, String> {
    Ok(match key {
        "speed" => Choice::Speed(v.as_f64()),
        "trim" => Choice::TrimSilence(v.as_bool()),
        "even" => Choice::EvenVoice(v.as_bool()),
        "skip_start" => Choice::SkipStart(v.as_f64().unwrap_or(0.0)),
        "skip_end" => Choice::SkipEnd(v.as_f64().unwrap_or(0.0)),
        "keep_newest" => Choice::KeepNewest(v.as_i64().unwrap_or(0)),
        "oldest_first" => Choice::OldestFirst(v.as_bool().unwrap_or(false)),
        _ => return Err(format!("A show has no choice called {key}.")),
    })
}

fn stopped(id: i64) -> bool {
    STOPPED.lock().unwrap().as_ref().is_some_and(|l| l.contains(&id))
}

/// Fetch an episode's file; says how far it is as it goes.
fn keep(id: i64, by_show: bool) -> Answer {
    if let Some(l) = STOPPED.lock().unwrap().as_mut() {
        l.remove(&id);
    }
    let mut told = Instant::now() - Duration::from_secs(1);
    let done = api().episode_keep(id, by_show, |have, whole| {
        if told.elapsed() > Duration::from_millis(300) {
            told = Instant::now();
            bridge::tell(json!({ "what": "keeping", "id": id, "have": have, "whole": whole }));
        }
        !stopped(id)
    });
    match done {
        Err(_) if stopped(id) => Ok(json!({ "stopped": true })),
        Err(e) => Err(e),
        Ok(()) => Ok(json!({})),
    }
}

fn call(what: &str, a: Value) -> Answer {
    let id = n(&a, "id");
    let p = api();
    match what {
        "private" => p.set_private(yes(&a, "on")),

        // ── shows ──
        "shows" => return Ok(p.podcasts()?.iter().map(show).collect()),
        "show" => return p.podcast(id).map(|x| show(&x)),
        "open" => return p.podcast_open(s(&a, "url"), yes(&a, "typed")).map(|id| json!(id)),
        "follow" => p.podcast_follow(id, yes(&a, "on"))?,
        "choose" => p.podcast_choose(id, &choice(s(&a, "key"), &a["value"])?)?,
        "look" => return look(n(&a, "seconds")),
        "look_at" => return p.podcast_look(id).map(|l| json!(l.len())),
        "tidy" => _ = p.podcasts_tidy()?,

        // ── episodes ──
        "lists" => {
            return Ok(json!({
                "fresh": episodes(&p.episodes_new()?), "started": episodes(&p.episodes_started()?),
                "queue": episodes(&p.podcast_queue()?), "kept": episodes(&p.episodes_kept()?),
            }));
        }
        "episode" => return p.episode(id).map(|e| episode(&e)),
        "episodes" => return Ok(ids(&a).iter().filter_map(|i| p.episode(*i).ok()).map(|e| episode(&e)).collect()),
        "notes" => {
            let (html, base) = p.episode_notes(id)?;
            let mut l = blocks::from_html(&html, &base);
            for b in &mut l {
                if let blocks::Block::Text { md, .. } | blocks::Block::Quote { md, .. } = b {
                    *md = rich::times(md);
                }
            }
            return Ok(json!(l));
        }
        "of_show" => {
            let w = Wanted { words: s(&a, "words").into(), unheard: yes(&a, "unheard"), oldest_first: yes(&a, "oldest") };
            let (l, whole) = p.podcast_episodes(id, &w, n(&a, "from").max(0) as usize, n(&a, "count").max(0) as usize)?;
            return Ok(json!({ "items": episodes(&l), "whole": whole }));
        }
        "by_guid" => {
            let show = p.podcast_open(s(&a, "feed"), false)?;
            return Ok(json!({ "show": show, "id": p.episode_by_guid(show, s(&a, "guid"))? }));
        }
        "ref" => {
            let (feed, guid) = p.episode_ref(id)?;
            return Ok(json!({ "feed": feed, "guid": guid }));
        }
        "after" => return p.episode_after(id).map(|x| json!(x)),
        "progress" => p.episode_progress(id, f(&a, "position"), f(&a, "duration"))?,
        "finished" => p.episode_finished(id)?,
        "heard" => p.episodes_heard(&ids(&a), yes(&a, "on"))?,
        "fresh" => p.episodes_fresh(&ids(&a), yes(&a, "on"))?,
        "forget" => _ = p.podcasts_forget()?,
        "queue" => p.podcast_queue_set(&ids(&a))?,
        "chapters" => return Ok(p.episode_chapters(id)?.iter().map(|c| json!({ "at": c.start, "title": c.title, "link": c.link })).collect()),
        "lines" => return Ok(p.episode_transcript(id)?.iter().map(|l| json!({ "at": l.start, "end": l.end, "who": l.who, "text": l.text })).collect()),
        "audio" => return p.episode_audio(id).map(|x| json!(x)),
        "trouble" => return Ok(json!(p.episode_trouble(id))),

        // ── marks ──
        "marks" => return Ok(p.podcast_marks((id > 0).then_some(id))?.iter().map(mark).collect()),
        "mark" => return p.podcast_mark(id, f(&a, "at"), s(&a, "said")).map(|x| json!(x)),
        "mark_note" => p.podcast_mark_note(id, s(&a, "note"))?,
        "mark_said" => p.podcast_mark_said(id, s(&a, "said"))?,
        "unmark" => p.podcast_unmark(id)?,
        "remark" => p.podcast_remark(&Mark { id, episode_id: n(&a, "episode"), at: f(&a, "at"), note: s(&a, "note").into(), said: s(&a, "said").into(), made_at: n(&a, "made"), ..Default::default() })?,

        // ── on this phone ──
        "keep" => return keep(id, yes(&a, "by_show")),
        "stop" => _ = STOPPED.lock().unwrap().get_or_insert_default().insert(id),
        "unkeep" => p.episode_unkeep(id)?,
        "keeping" => {
            let (fetch, drop) = p.podcasts_keeping()?;
            return Ok(json!({ "fetch": fetch, "drop": drop }));
        }

        // ── finding ──
        "search" => return Ok(p.directory_search(s(&a, "words"), s(&a, "country"))?.iter().map(found).collect()),
        "search_episodes" => return Ok(p.directory_episodes(s(&a, "words"), s(&a, "country"))?.iter().map(found_episode).collect()),
        "top" => return Ok(p.directory_top(s(&a, "country"), n(&a, "genre"))?.iter().map(found).collect()),
        "genres" => return Ok(GENRES.iter().map(|(id, name)| json!([id, name])).collect()),
        "regions" => return Ok(regions::regions().iter().map(|(c, n)| json!([c, n])).collect()),
        "opml" => return p.podcasts_opml().map(|x| json!(x)),
        "opml_feeds" => return Ok(json!(backend::opml_feeds(s(&a, "text")))),

        // ── in step with the computer ──
        "shares" => return p.shares(s(&a, "kind")).map(Value::Object),
        "take" => p.take(s(&a, "kind"), a["changes"].as_object().unwrap_or(&Map::new()))?,
        _ => return Err(format!("Podcasts doesn't know \"{what}\".")),
    }
    Ok(Value::Null)
}

//! Films shared between computers, on the phone: the desktop module's own transfer
//! (desktop/modules/p2p). The Films library says what to fetch, and Kotlin brings it
//! here. What comes over is kept in the app's cache while it plays and goes after.
#![allow(dead_code)]
use tubcal_core::*;

#[path = "../../../../desktop/modules/p2p/src/storage.rs"]
mod storage;
#[path = "../../../../desktop/modules/p2p/src/torrent.rs"]
mod torrent;

use backend::Backend;
use backend::movie::{PeerSource, Peers, Transfer};
use bridge::{Answer, s};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

static BACKEND: OnceLock<Backend> = OnceLock::new();
static FILMS: OnceLock<torrent::Films> = OnceLock::new();
/// What's coming over: one film at a time.
static NOW: Mutex<Option<Film>> = Mutex::new(None);

struct Film {
    peer: Value,
    hold: Arc<dyn Transfer>,
    /// Empty until it plays.
    at: String,
}

phone!("tubcal/p2p/Lib", open, call);

fn open() -> Result<(), String> {
    // a film's folder goes with it, unless Android ended the app first
    for f in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with("tubcal-film-") {
            let _ = std::fs::remove_dir_all(f.path());
        }
    }
    let _ = BACKEND.set(Backend::open(&local::state_dir(), local::private()).map_err(|e| e.to_string())?);
    let _ = FILMS.set(torrent::Films::default());
    Ok(())
}

fn now() -> std::sync::MutexGuard<'static, Option<Film>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

fn put(to: Option<Film>) {
    let was = std::mem::replace(&mut *now(), to);
    if let Some(f) = was {
        f.hold.close();
    }
}

fn call(what: &str, a: Value) -> Answer {
    match what {
        // an address on this phone where the film plays while it arrives
        "open" => {
            let (b, films) = (BACKEND.get().ok_or("P2P hasn't opened.")?, FILMS.get().ok_or("P2P hasn't opened.")?);
            let p = &a["peer"];
            // the player asks again when its connection broke: what's here already stays
            if let Some(f) = now().as_ref().filter(|f| f.peer == *p && !f.at.is_empty()) {
                return Ok(json!(f.at));
            }
            let source = match s(p, "id") {
                "" => PeerSource::Described(s(p, "at").to_string()),
                id => PeerSource::Content(films.content_id(id).ok_or("That isn't a valid film ID.")?, p["file"].as_u64().map(|i| i as usize)),
            };
            let (hold, start) = films.open(b, source);
            // kept before it starts, so that leaving the page stops it even now
            put(Some(Film { peer: p.clone(), hold: hold.clone(), at: String::new() }));
            let at = start()?;
            if let Some(f) = now().as_mut().filter(|f| Arc::ptr_eq(&f.hold, &hold)) {
                f.at = at.clone();
            }
            Ok(json!(at))
        }
        // the subtitles that came with it, as files: they arrive after its first pieces
        "subtitles" => {
            let hold = now().as_ref().map(|f| f.hold.clone());
            Ok(json!(hold.map(|h| bridge::captions(h.captions(), s(&a, "lang"))).unwrap_or_default()))
        }
        "close" => {
            put(None);
            Ok(Value::Null)
        }
        _ => Err(format!("P2P doesn't know {what}.")),
    }
}

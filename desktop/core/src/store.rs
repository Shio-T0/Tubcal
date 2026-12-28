//! What the app knows right now, on the interface thread: every item it has
//! shown (by id, so a click can play or save the whole thing), how far you got
//! in each, what you've saved, whom you follow, the backend's settings.
//!
//! Lists of videos on screen are made here (`videos`), so when something about
//! a video changes (you saved it, watched more of it) every list showing it is
//! brought up to date (`refresh`).

use crate::api::Get;
use crate::fmt;
use crate::images::{self, Size};
use crate::{Channel, Video};
use serde_json::Value;
use slint::{Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

pub const COMPLETE: f64 = 0.95;

thread_local! {
    static ITEMS: RefCell<HashMap<String, Value>> = RefCell::new(HashMap::new());
    static PROGRESS: RefCell<HashMap<String, (f64, f64)>> = RefCell::new(HashMap::new());
    static SAVED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static SUBS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static SETTINGS: RefCell<Value> = const { RefCell::new(Value::Null) };
    static MODELS: RefCell<Vec<Weak<VecModel<Video>>>> = const { RefCell::new(Vec::new()) };
}

// ── items ────────────────────────────────────────────────────────────────────

pub fn remember(item: &Value) {
    let id = item.s("id");
    if !id.is_empty() {
        ITEMS.with(|m| m.borrow_mut().insert(id.to_string(), item.clone()));
    }
}

pub fn item(id: &str) -> Option<Value> {
    ITEMS.with(|m| m.borrow().get(id).cloned())
}

pub fn video_id(item: &Value) -> String {
    let v = item.at("extra").s("video_id");
    if !v.is_empty() {
        return v.to_string();
    }
    item.s("id").strip_prefix("yt:").unwrap_or("").to_string()
}

// ── progress ─────────────────────────────────────────────────────────────────

pub fn set_all_progress(map: &Value) {
    PROGRESS.with(|p| {
        let mut p = p.borrow_mut();
        p.clear();
        if let Some(obj) = map.as_object() {
            for (k, v) in obj {
                p.insert(k.clone(), (v.f("position").unwrap_or(0.0), v.f("duration").unwrap_or(0.0)));
            }
        }
    });
}

pub fn progress(id: &str) -> Option<(f64, f64)> {
    PROGRESS.with(|p| p.borrow().get(id).copied())
}

pub fn set_progress(id: &str, pos: f64, dur: f64) {
    PROGRESS.with(|p| p.borrow_mut().insert(id.to_string(), (pos, dur)));
}

pub fn ratio(id: &str) -> f64 {
    match progress(id) {
        Some((p, d)) if d > 0.0 => (p / d).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

pub fn watched(id: &str) -> bool {
    ratio(id) >= COMPLETE
}

/// Where to pick up: 2 s before where you stopped, unless you'd finished.
pub fn resume_at(id: &str) -> f64 {
    match progress(id) {
        Some((p, d)) if d > 0.0 && p / d < COMPLETE && p >= 5.0 => (p - 2.0).max(0.0),
        _ => 0.0,
    }
}

// ── saved ────────────────────────────────────────────────────────────────────

pub fn set_saved_ids(ids: impl IntoIterator<Item = String>) {
    SAVED.with(|s| {
        let mut s = s.borrow_mut();
        s.clear();
        s.extend(ids);
    });
}

pub fn saved_ids() -> Vec<String> {
    SAVED.with(|s| s.borrow().iter().cloned().collect())
}

pub fn is_saved(id: &str) -> bool {
    SAVED.with(|s| s.borrow().contains(id))
}

pub fn mark_saved(id: &str, on: bool) {
    SAVED.with(|s| {
        if on {
            s.borrow_mut().insert(id.to_string());
        } else {
            s.borrow_mut().remove(id);
        }
    });
}

// ── whom you follow ──────────────────────────────────────────────────────────

pub fn set_subs(rows: Vec<Value>) {
    SUBS.with(|s| *s.borrow_mut() = rows);
}

pub fn subs() -> Vec<Value> {
    SUBS.with(|s| s.borrow().clone())
}

/// The subscription row for a YouTube channel, if you follow it.
pub fn sub_for(channel_id: &str) -> Option<Value> {
    SUBS.with(|s| s.borrow().iter().find(|r| r.s("source_id") == channel_id).cloned())
}

// ── settings ─────────────────────────────────────────────────────────────────

pub fn set_settings(v: Value) {
    SETTINGS.with(|s| *s.borrow_mut() = v);
}

pub fn settings() -> Value {
    SETTINGS.with(|s| s.borrow().clone())
}

pub fn setting_f(key: &str, default: f64) -> f64 {
    SETTINGS.with(|s| s.borrow().f(key).unwrap_or(default))
}

pub fn setting_b(key: &str) -> bool {
    SETTINGS.with(|s| s.borrow().b(key))
}

// ── what a video looks like on screen ───────────────────────────────────────

/// A smaller still where YouTube has one: `mqdefault` is 320×180 with no bars.
pub fn tile_thumb(url: &str) -> String {
    if url.contains("ytimg.com/vi/") && url.ends_with("/hqdefault.jpg") {
        return url.replace("/hqdefault.jpg", "/mqdefault.jpg");
    }
    url.to_string()
}

pub fn is_fresh(item: &Value) -> bool {
    let published = item.i("published_at").unwrap_or(0);
    let extra = item.at("extra");
    if published <= 0 || !extra.s("live_status").is_empty() || published > fmt::now() {
        return false;
    }
    // "new" is about the channels you follow; anything else is just a video
    if sub_for(extra.s("channel_id")).is_none() {
        return false;
    }
    let since = crate::local::seen_since(extra.s("channel_id"));
    published > since && progress(item.s("id")).is_none()
}

/// A feed item as a `Video` for the interface. `meta` is the page's own second
/// line; empty means "when it came out".
pub fn video(item: &Value, meta: Option<String>) -> Video {
    remember(item);
    let id = item.s("id").to_string();
    let extra = item.at("extra");
    let live = match extra.s("live_status") {
        "is_live" => 1,
        "is_upcoming" => 2,
        _ => 0,
    };
    let live_label = match live {
        1 => "Live".to_string(),
        2 => match extra.i("scheduled_at") {
            Some(t) if t > 0 => fmt::until(t),
            _ => "Soon".to_string(),
        },
        _ => String::new(),
    };
    let thumb_url = tile_thumb(item.s("thumbnail"));
    let channel = if item.s("source").is_empty() { item.s("author") } else { item.s("source") };
    let length = extra.f("length_seconds").or_else(|| progress(&id).map(|p| p.1).filter(|d| *d > 1.0));
    // the channel's face, when it's one you follow
    let face_url = sub_for(extra.s("channel_id")).map(|s| s.s("thumbnail").to_string()).unwrap_or_default();
    Video {
        face: if face_url.is_empty() { Image::default() } else { images::get(&face_url, Size::Face) },
        face_url: face_url.into(),
        title: item.s("title").into(),
        channel: channel.into(),
        channel_id: extra.s("channel_id").into(),
        thumb: images::get(&thumb_url, Size::Thumb),
        thumb_url: thumb_url.into(),
        when: fmt::ago(item.i("published_at").unwrap_or(0)).into(),
        length: length.map(fmt::length).unwrap_or_default().into(),
        views: extra.i("view_count").filter(|n| *n > 0).map(|n| format!("{} views", fmt::count(n))).unwrap_or_default().into(),
        meta: meta.unwrap_or_else(|| fmt::ago(item.i("published_at").unwrap_or(0))).into(),
        progress: ratio(&id) as f32,
        watched: watched(&id),
        fresh: is_fresh(item),
        live,
        live_label: live_label.into(),
        saved: is_saved(&id),
        number: 0,
        id: id.into(),
    }
}

fn set_thumb(v: &mut Video, url: &str, img: &Image) -> bool {
    let mut hit = false;
    if v.thumb_url == url {
        v.thumb = img.clone();
        hit = true;
    }
    if v.face_url == url {
        v.face = img.clone();
        hit = true;
    }
    hit
}

/// A list of videos on screen: pictures fill in as they come, and its flags stay
/// current.
pub fn videos(rows: Vec<Video>) -> ModelRc<Video> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_thumb);
    MODELS.with(|ms| {
        let mut ms = ms.borrow_mut();
        ms.retain(|w| w.strong_count() > 0);
        ms.push(Rc::downgrade(&m));
    });
    ModelRc::from(m)
}

/// Bring every list's saved / watched / new flags up to date.
pub fn refresh() {
    let models: Vec<Rc<VecModel<Video>>> = MODELS.with(|ms| {
        let mut ms = ms.borrow_mut();
        ms.retain(|w| w.strong_count() > 0);
        ms.iter().filter_map(Weak::upgrade).collect()
    });
    for m in models {
        for i in 0..m.row_count() {
            let Some(mut v) = m.row_data(i) else { continue };
            let id = v.id.to_string();
            let saved = is_saved(&id);
            let progress = ratio(&id) as f32;
            let watched = watched(&id);
            let fresh = item(&id).map(|it| is_fresh(&it)).unwrap_or(false);
            if v.saved != saved || (v.progress - progress).abs() > 0.004 || v.watched != watched || v.fresh != fresh {
                v.saved = saved;
                v.progress = progress;
                v.watched = watched;
                v.fresh = fresh;
                m.set_row_data(i, v);
            }
        }
    }
}

fn set_avatar(c: &mut Channel, url: &str, img: &Image) -> bool {
    if c.avatar_url == url {
        c.avatar = img.clone();
        true
    } else {
        false
    }
}

pub fn channels(rows: Vec<Channel>) -> ModelRc<Channel> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_avatar);
    ModelRc::from(m)
}

pub fn channel(id: &str, name: &str, avatar: &str, fresh: i32, note: String) -> Channel {
    Channel {
        id: id.into(),
        name: name.into(),
        avatar: images::get(avatar, Size::Face),
        avatar_url: avatar.into(),
        fresh,
        note: note.into(),
        when: SharedString::new(),
    }
}

pub fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

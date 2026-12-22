//! Your shows and episodes: where you stopped, what's new, what's up next,
//! what's on this computer, the moments you marked; and what you can do to an
//! episode wherever it's listed.

use super::{art, g, page, prefs, set_pref, size_text, sound, ss, sync};
use crate::api::api;
use crate::images::{self, Size};
use crate::{PodEpisode, PodMark, PodShow, Sound, actions, fmt, local, nav, pool, store, toast, ui};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tubcal_backend::podcasts::{Episode, Mark, Show};

/// Of what's new, this many are listed.
const NEW_MAX: usize = 80;
const FETCHES: usize = 2;

struct Keeping {
    share: f32,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct Data {
    shows: Vec<Show>,
    fresh: Vec<Episode>,
    started: Vec<Episode>,
    queue: Vec<Episode>,
    kept: Vec<Episode>,
    marks: Vec<Mark>,
    find: String,
    editing: i64,
    /// Places heard since the lists were read: (seconds, length, when).
    places: HashMap<i64, (f64, f64, i64)>,
    keeping: HashMap<i64, Keeping>,
    line: VecDeque<(i64, bool)>,
    fetching: usize,
    checking: bool,
    looked: Option<Instant>,
}

pub(super) struct Models {
    pub shows: Rc<VecModel<PodShow>>,
    pub started: Rc<VecModel<PodEpisode>>,
    pub fresh: Rc<VecModel<PodEpisode>>,
    pub queue: Rc<VecModel<PodEpisode>>,
    pub kept: Rc<VecModel<PodEpisode>>,
    pub episodes: Rc<VecModel<PodEpisode>>,
    pub marks: Rc<VecModel<PodMark>>,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data::default());
    static M: Models = Models {
        shows: watched(|r: &mut PodShow, url, img| fill(&r.picture_url, &mut r.picture, url, img)),
        started: episodes_model(),
        fresh: episodes_model(),
        queue: episodes_model(),
        kept: episodes_model(),
        episodes: episodes_model(),
        marks: watched(|r: &mut PodMark, url, img| fill(&r.picture_url, &mut r.picture, url, img)),
    };
}

pub(super) fn fill(has: &str, at: &mut Image, url: &str, img: &Image) -> bool {
    if has == url {
        *at = img.clone();
    }
    has == url
}

pub(super) fn watched<T: Clone + 'static>(f: fn(&mut T, &str, &Image) -> bool) -> Rc<VecModel<T>> {
    let m = Rc::new(VecModel::default());
    images::watch_model(&m, f);
    m
}

fn episodes_model() -> Rc<VecModel<PodEpisode>> {
    watched(|r: &mut PodEpisode, url, img| fill(&r.picture_url, &mut r.picture, url, img))
}

fn with<T>(f: impl FnOnce(&mut Data) -> T) -> T {
    D.with(|d| f(&mut d.borrow_mut()))
}

pub(super) fn models<T>(f: impl FnOnce(&Models) -> T) -> T {
    M.with(f)
}

/// The shows you follow, by their feeds.
pub(super) fn followed(feed: &str) -> bool {
    with(|d| d.shows.iter().any(|s| s.feed_url == feed))
}

// ── rows ────────────────────────────────────────────────────────────────────

pub(super) fn saved_id(id: i64) -> String {
    format!("podcast:{id}")
}

/// "Season 2, episode 7", "Trailer".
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

pub(super) fn row(e: &Episode) -> PodEpisode {
    let (position, duration) = with(|d| match d.places.get(&e.id) {
        Some(&(p, l, _)) if !e.heard => (p, if l > 0.0 { l } else { e.duration }),
        _ => (e.position, e.duration),
    });
    let picture = art(&e.image);
    let begun = position >= 5.0;
    PodEpisode {
        id: e.id as i32,
        show_id: e.podcast_id as i32,
        title: ss(&e.title),
        show: ss(&e.show),
        gist: ss(&e.gist),
        picture: images::get(&picture, Size::Thumb),
        picture_url: ss(picture),
        head: ss(""),
        day: ss(fmt::date(e.published_at)),
        age: ss(fmt::ago(e.published_at)),
        length: ss(if duration > 0.0 { fmt::span(duration) } else { String::new() }),
        left: ss(if begun && duration > 0.0 { fmt::left(duration - position) } else { String::new() }),
        seconds: duration as f32,
        position: position as f32,
        progress: if duration > 0.0 { (position / duration).clamp(0.0, 1.0) as f32 } else { 0.0 },
        label: ss(label(e)),
        heard: e.heard,
        fresh: e.fresh,
        queued: e.queued,
        saved: store::is_saved(&saved_id(e.id)),
        kept: e.kept,
        keeping: with(|d| d.keeping.get(&e.id).map(|k| k.share).unwrap_or(-1.0)),
        size: ss(size_text(e.bytes)),
        marks: e.marks as i32,
        transcript: e.transcript,
        here: sound::current() == Some(e.id),
    }
}

/// Change an episode's row in every list it's in.
pub(super) fn each(f: impl Fn(&mut PodEpisode)) {
    M.with(|m| {
        for model in [&m.started, &m.fresh, &m.queue, &m.kept, &m.episodes] {
            for i in 0..model.row_count() {
                let Some(was) = model.row_data(i) else { continue };
                let mut now = was.clone();
                f(&mut now);
                if now != was {
                    model.set_row_data(i, now);
                }
            }
        }
    });
    let (pods, sound) = (g(), ui().global::<Sound>());
    let change = |was: PodEpisode| {
        let mut now = was.clone();
        f(&mut now);
        (now != was).then_some(now)
    };
    if let Some(r) = change(pods.get_hero()) {
        pods.set_hero(r);
    }
    if let Some(r) = change(pods.get_open()) {
        pods.set_open(r);
    }
    if sound.get_active()
        && let Some(r) = change(sound.get_episode())
    {
        sound.set_episode(r);
    }
}

fn each_of(id: i64, f: impl Fn(&mut PodEpisode)) {
    each(|r| {
        if r.id as i64 == id {
            f(r)
        }
    });
}

fn note(s: &Show) -> String {
    if !s.error.is_empty() {
        return "Its feed didn't answer".into();
    }
    match s.latest_at {
        0 => "No episodes yet".into(),
        t if t > fmt::day_start(0) => "New today".into(),
        t if t > fmt::day_start(1) => "Yesterday".into(),
        t => fmt::ago(t),
    }
}

pub(super) fn show_row(s: &Show) -> PodShow {
    let picture = art(&s.image);
    PodShow {
        id: s.id as i32,
        title: ss(&s.title),
        author: ss(&s.author),
        picture: images::get(&picture, Size::Thumb),
        picture_url: ss(picture),
        fresh: s.fresh as i32,
        note: ss(note(s)),
        trouble: !s.error.is_empty(),
    }
}

// ── reading them, and putting them on screen ────────────────────────────────

/// Read the lists again.
pub fn reload() {
    pool::interactive(
        || {
            let b = api();
            Ok::<_, String>((b.podcasts()?, b.episodes_new()?, b.episodes_started()?, b.podcast_queue()?, b.episodes_kept()?))
        },
        |got| match got {
            Ok((shows, fresh, started, queue, kept)) => {
                with(|d| {
                    d.shows = shows;
                    d.fresh = fresh;
                    d.started = started;
                    d.queue = queue;
                    d.kept = kept;
                });
                build();
            }
            Err(e) => toast::bad(&e),
        },
    );
}

/// Again, once the database has what was just handed to it.
fn reload_soon() {
    slint::Timer::single_shot(Duration::from_millis(250), reload);
}

fn build() {
    let order = prefs().order;
    let shows = with(|d| {
        if order == "name" {
            let plain = |s: &Show| s.title.to_lowercase().trim_start_matches("the ").to_string();
            d.shows.sort_by_key(plain);
        } else {
            d.shows.sort_by_key(|s| std::cmp::Reverse(s.latest_at));
        }
        d.shows.clone()
    });
    let pods = g();
    pods.set_shows_order(ss(order));
    models(|m| sync(&m.shows, shows.iter().map(show_row).collect()));
    build_listen();
    build_kept();
    pods.set_loaded(true);
}

fn when_stopped(at: i64) -> String {
    let day = fmt::day_label(at);
    match day.as_str() {
        "Today" => format!("You stopped here {}", if fmt::now() - at < 3600 { fmt::ago(at) } else { format!("at {}", fmt::clock_at(at)) }),
        "Yesterday" => "You stopped here yesterday".into(),
        d if fmt::now() - at < 7 * 86400 => format!("You stopped here on {d}"),
        _ => format!("You stopped here {}", fmt::ago(at)),
    }
}

/// Where you stopped, what's new and what's up next.
fn build_listen() {
    let pods = g();
    let playing = sound::current();
    let longest = prefs().longest;
    let (fresh, mut started, queue) = with(|d| {
        let mut started = d.started.clone();
        // one you've listened to since the lists were read comes first
        for e in &mut started {
            if let Some(p) = d.places.get(&e.id) {
                (e.position, e.played_at) = (p.0, p.2);
            }
        }
        started.sort_by_key(|e| std::cmp::Reverse(e.played_at));
        (d.fresh.clone(), started, d.queue.clone())
    });

    let first_new = fresh.first().cloned();
    let hero = match playing {
        Some(id) => started.iter().find(|e| e.id == id).cloned().map(row_of).or_else(|| Some(ui().global::<Sound>().get_episode())),
        None => None,
    };
    let (hero, line) = match hero {
        Some(h) => (Some(h), String::new()),
        None => match (started.first().cloned(), first_new) {
            (Some(e), _) => (Some(row(&e)), when_stopped(e.played_at)),
            (None, Some(e)) => (Some(row(&e)), format!("New {}", fmt::ago(e.published_at))),
            _ => match queue.first() {
                Some(e) => (Some(row(e)), "Next in your queue".into()),
                None => (None, String::new()),
            },
        },
    };
    pods.set_hero_line(ss(line));
    pods.set_has_hero(hero.is_some());
    let hero_id = hero.as_ref().map(|h| h.id as i64).unwrap_or(0);
    if let Some(h) = hero {
        pods.set_hero(h);
    }
    started.retain(|e| e.id != hero_id);

    let most = longest.parse::<f64>().map(|m| m * 60.0 + 59.0).unwrap_or(f64::MAX);
    let total = fresh.len();
    let mut day = String::new();
    let rows = fresh
        .iter()
        .filter(|e| e.id != hero_id && (most == f64::MAX || (e.duration > 0.0 && e.duration <= most)))
        .take(NEW_MAX)
        .map(|e| {
            let mut r = row(e);
            let head = fmt::day_label(e.published_at);
            if head != day {
                r.head = ss(&head);
                day = head;
            }
            r
        })
        .collect();
    pods.set_longest(ss(longest));
    pods.set_new_total(total as i32);
    pods.set_fresh_count(total as i32);
    let seconds: f64 = queue.iter().map(|e| (e.duration - e.position).max(0.0)).sum();
    pods.set_queue_note(ss(if seconds > 60.0 { fmt::span(seconds) } else { String::new() }));
    models(|m| {
        sync(&m.fresh, rows);
        sync(&m.started, started.iter().take(8).map(row).collect());
        sync(&m.queue, queue.iter().map(row).collect());
    });
}

fn row_of(e: Episode) -> PodEpisode {
    row(&e)
}

fn build_kept() {
    let (kept, going) = with(|d| (d.kept.clone(), d.keeping.keys().copied().collect::<Vec<_>>()));
    let bytes: i64 = kept.iter().map(|e| e.bytes).sum();
    let folder = api().podcasts_folder().to_string_lossy().replace(&*local::home().to_string_lossy(), "~");
    let line = if kept.is_empty() {
        String::new()
    } else {
        format!("{} on this computer, {}", fmt::plural_of(kept.len(), "episode", "episodes"), size_text(bytes))
    };
    g().set_kept_line(ss(&line));
    let pp = ui().global::<crate::PodPrefs>();
    pp.set_kept_line(ss(if line.is_empty() { "Nothing is kept yet".into() } else { line }));
    pp.set_folder(ss(folder));
    // what's on its way is at the top
    let going: Vec<i64> = going.into_iter().filter(|id| !kept.iter().any(|e| e.id == *id)).collect();
    let rows: Vec<PodEpisode> = kept.iter().map(row).collect();
    if going.is_empty() {
        models(|m| sync(&m.kept, rows));
        return;
    }
    pool::interactive(
        move || going.iter().filter_map(|id| api().episode(*id).ok()).collect::<Vec<_>>(),
        move |eps| {
            let mut all: Vec<PodEpisode> = eps.iter().map(row).filter(|r| r.keeping >= 0.0).collect();
            all.sort_by_key(|r| r.id);
            all.extend(rows);
            models(|m| sync(&m.kept, all));
        },
    );
}

// ── from the player ─────────────────────────────────────────────────────────

pub fn now_playing(id: Option<i64>) {
    each(|r| r.here = Some(r.id as i64) == id);
    build_listen();
}

/// Heard this far.
pub fn moved(id: i64, pos: f64, dur: f64) {
    with(|d| d.places.insert(id, (pos, dur, fmt::now())));
    each_of(id, |r| {
        r.position = pos as f32;
        r.fresh = false;
        if dur > 0.0 {
            r.seconds = dur as f32;
            r.length = ss(fmt::span(dur));
            r.progress = (pos / dur).clamp(0.0, 1.0) as f32;
            r.left = ss(if pos >= 5.0 { fmt::left(dur - pos) } else { String::new() });
        }
    });
}

/// It was paused or closed: the lists have an order to catch up with.
pub fn place_moved() {
    reload_soon();
}

fn unplaced(r: &mut PodEpisode, heard: bool) {
    r.heard = heard;
    r.fresh = false;
    r.position = 0.0;
    r.progress = 0.0;
    r.left = ss("");
    if heard {
        r.queued = false;
    }
}

pub fn finished(e: &Episode) {
    if local::private() {
        return;
    }
    with(|d| d.places.remove(&e.id));
    each_of(e.id, |r| unplaced(r, true));
    reload_soon();
    drop_heard(e.id);
}

fn drop_heard(id: i64) {
    if prefs().drop_heard && with(|d| d.kept.iter().any(|k| k.id == id)) {
        slint::Timer::single_shot(Duration::from_secs(2), move || {
            if sound::current() != Some(id) {
                unkeep(id, false);
            }
        });
    }
}

pub fn forgotten() {
    with(|d| d.places.clear());
    reload();
}

pub fn left_queue(id: i64) {
    let ids: Vec<i64> = with(|d| {
        d.queue.retain(|e| e.id != id);
        d.queue.iter().map(|e| e.id).collect()
    });
    each_of(id, |r| r.queued = false);
    pool::spawn(move || {
        let _ = api().podcast_queue_set(&ids);
    });
}

// ── what you do to an episode ───────────────────────────────────────────────

fn play(id: i64) {
    if sound::current() == Some(id) && ui().global::<Sound>().get_error().is_empty() {
        sound::toggle();
    } else {
        sound::play(id, None);
    }
}

fn queue_ids() -> Vec<i64> {
    with(|d| d.queue.iter().map(|e| e.id).collect())
}

fn set_queue(ids: Vec<i64>, then: impl FnOnce() + 'static) {
    pool::bg(
        move || api().podcast_queue_set(&ids),
        move |r| match r {
            Ok(()) => {
                reload();
                then();
            }
            Err(e) => toast::bad(&e),
        },
    );
}

/// Into the queue, at its end; or out of it.
pub fn enqueue(id: i64) {
    let mut ids = queue_ids();
    if ids.contains(&id) {
        let before = ids.clone();
        ids.retain(|x| *x != id);
        each_of(id, |r| r.queued = false);
        set_queue(ids, || toast::offer("Taken out of the queue", "Undo", move || set_queue(before, || {})));
    } else if sound::current() == Some(id) {
        toast::say("It's playing now.");
    } else {
        ids.push(id);
        let n = ids.len();
        each_of(id, |r| r.queued = true);
        set_queue(ids, move || toast::say(&if n == 1 { "Up next".to_string() } else { format!("In the queue, number {n}") }));
    }
}

pub fn play_next(id: i64) {
    let mut ids = queue_ids();
    ids.retain(|x| *x != id);
    ids.insert(0, id);
    each_of(id, |r| r.queued = true);
    set_queue(ids, || toast::say("It plays next"));
}

fn queue_move(from: i32, to: i32) {
    let mut ids = queue_ids();
    let n = ids.len() as i32;
    if from < 0 || from >= n || to < 0 || to >= n || from == to {
        return;
    }
    let id = ids.remove(from as usize);
    ids.insert(to as usize, id);
    set_queue(ids, || {});
}

fn clear_queue() {
    let before = queue_ids();
    if before.is_empty() {
        return;
    }
    each(|r| r.queued = false);
    set_queue(Vec::new(), || toast::offer("The queue is empty", "Undo", move || set_queue(before, || {})));
}

fn set_fresh(ids: Vec<i64>, on: bool, then: impl FnOnce() + 'static) {
    pool::bg(
        move || api().episodes_fresh(&ids, on),
        move |r| match r {
            Ok(()) => {
                reload();
                then();
            }
            Err(e) => toast::bad(&e),
        },
    );
}

fn aside(id: i64) {
    each_of(id, |r| r.fresh = false);
    set_fresh(vec![id], false, move || toast::offer("Set aside", "Undo", move || set_fresh(vec![id], true, || {})));
}

fn clear_new() {
    let ids: Vec<i64> = with(|d| d.fresh.iter().map(|e| e.id).collect());
    if ids.is_empty() {
        return;
    }
    let n = ids.len();
    let back = ids.clone();
    each(|r| r.fresh = false);
    set_fresh(ids, false, move || {
        toast::offer(&format!("{} set aside", fmt::plural_of(n, "episode", "episodes")), "Undo", move || set_fresh(back, true, || {}))
    });
}

pub(super) fn set_heard(ids: Vec<i64>, on: bool, then: impl FnOnce() + 'static) {
    let list = ids.clone();
    pool::bg(
        move || api().episodes_heard(&list, on),
        move |r| match r {
            Ok(()) => {
                with(|d| ids.iter().for_each(|id| _ = d.places.remove(id)));
                each(|r| {
                    if ids.contains(&(r.id as i64)) {
                        unplaced(r, on);
                    }
                });
                if on {
                    ids.iter().for_each(|id| drop_heard(*id));
                }
                reload();
                then();
            }
            Err(e) => toast::bad(&e),
        },
    );
}

fn heard(id: i64, now: bool) {
    if now && sound::current() == Some(id) {
        sound::close();
    }
    set_heard(vec![id], now, move || {
        toast::offer(if now { "Marked as heard" } else { "Marked as not heard" }, "Undo", move || set_heard(vec![id], !now, || {}))
    });
}

/// Its entry in Saved, which the feed and the episode's own id find again on
/// any computer.
fn item(e: &Episode, feed: &str, guid: &str) -> Value {
    json!({
        "id": saved_id(e.id),
        "platform": "podcast",
        "title": e.title,
        "url": if e.link.starts_with("http") { e.link.as_str() } else { "" },
        "thumbnail": if e.image.is_empty() { Value::Null } else { json!(art(&e.image)) },
        "source": e.show,
        "summary": e.gist.chars().take(300).collect::<String>(),
        "published_at": e.published_at,
        "extra": { "kind": "podcast", "episode_id": e.id, "feed": feed, "guid": guid, "duration": e.duration },
    })
}

pub fn save(id: i64) {
    pool::interactive(
        move || {
            let e = api().episode(id)?;
            let (feed, guid) = api().episode_ref(id)?;
            Ok::<_, String>(item(&e, &feed, &guid))
        },
        move |r| match r {
            Ok(item) => {
                store::remember(&item);
                actions::toggle_save(&saved_id(id));
            }
            Err(e) => toast::bad(&e),
        },
    );
}

pub fn saved_changed(id: &str) {
    if let Some(n) = id.strip_prefix("podcast:").and_then(|n| n.parse::<i64>().ok()) {
        let on = store::is_saved(id);
        each_of(n, |r| r.saved = on);
    }
}

/// Open an episode from Saved. False: it isn't one of this room's.
pub fn open_saved(item: &Value) -> bool {
    let extra = &item["extra"];
    let (Some(feed), Some(guid)) = (extra["feed"].as_str(), extra["guid"].as_str()) else { return false };
    let (feed, guid) = (feed.to_string(), guid.to_string());
    pool::interactive(
        move || {
            let show = api().podcast_open(&feed, false)?;
            Ok::<_, String>((show, api().episode_by_guid(show, &guid)?))
        },
        |r| match r {
            Ok((_, Some(id))) => nav::go(&format!("listening:{id}")),
            Ok((show, None)) => {
                toast::say("The show doesn't list this episode any more.");
                nav::go(&format!("podcast:{show}"));
            }
            Err(e) => toast::bad(&e),
        },
    );
    true
}

// ── on this computer ────────────────────────────────────────────────────────

/// Fetch it, stop fetching it, or take it off this computer.
fn keep(id: i64) {
    if let Some(k) = D.with(|d| d.borrow().keeping.get(&id).map(|k| k.stop.clone())) {
        k.store(true, Ordering::Relaxed);
        with(|d| {
            d.line.retain(|x| x.0 != id);
            d.keeping.remove(&id);
        });
        each_of(id, |r| r.keeping = -1.0);
        build_kept();
    } else if with(|d| d.kept.iter().any(|e| e.id == id)) {
        unkeep(id, true);
    } else {
        fetch(vec![(id, false)]);
    }
}

fn unkeep(id: i64, say: bool) {
    pool::bg(
        move || api().episode_unkeep(id),
        move |r| match r {
            Ok(()) => {
                each_of(id, |r| {
                    r.kept = false;
                    r.size = ss("");
                });
                reload();
                if say {
                    toast::say("Taken off this computer. It still streams.");
                }
            }
            Err(e) if say => toast::bad(&e),
            Err(_) => {}
        },
    );
}

fn fetch(ids: Vec<(i64, bool)>) {
    with(|d| {
        for (id, by_show) in ids {
            if !d.keeping.contains_key(&id) {
                d.keeping.insert(id, Keeping { share: 0.0, stop: Arc::default() });
                d.line.push_back((id, by_show));
            }
        }
    });
    pump();
    let going = with(|d| d.keeping.keys().copied().collect::<Vec<_>>());
    each(|r| {
        if going.contains(&(r.id as i64)) && r.keeping < 0.0 {
            r.keeping = 0.0;
        }
    });
    build_kept();
}

fn pump() {
    loop {
        let next = with(|d| {
            if d.fetching >= FETCHES {
                return None;
            }
            let (id, by_show) = d.line.pop_front()?;
            d.fetching += 1;
            Some((id, by_show, d.keeping.get(&id).map(|k| k.stop.clone()).unwrap_or_default()))
        });
        let Some((id, by_show, stop)) = next else { return };
        std::thread::spawn(move || {
            let mut told = Instant::now();
            let stopped = stop.clone();
            let done = api().episode_keep(id, by_show, move |have, total| {
                if told.elapsed() > Duration::from_millis(250) {
                    told = Instant::now();
                    let share = if total > 0 { (have as f64 / total as f64).min(1.0) as f32 } else { 0.0 };
                    let _ = slint::invoke_from_event_loop(move || came(id, share));
                }
                !stopped.load(Ordering::Relaxed)
            });
            let stopped = stop.load(Ordering::Relaxed);
            let _ = slint::invoke_from_event_loop(move || {
                with(|d| {
                    d.fetching -= 1;
                    // stopped and asked for again: that one is still to come
                    if !stopped {
                        d.keeping.remove(&id);
                    }
                });
                if !stopped {
                    each_of(id, |r| r.keeping = -1.0);
                }
                match done {
                    Ok(()) if !stopped => {
                        each_of(id, |r| r.kept = true);
                        if !by_show {
                            toast::say("It's on this computer now");
                        }
                    }
                    Err(e) if !stopped && !by_show => toast::bad(&e),
                    _ => {}
                }
                reload();
                pump();
            });
        });
    }
}

fn came(id: i64, share: f32) {
    let going = with(|d| d.keeping.get_mut(&id).map(|k| k.share = share).is_some());
    if going {
        each_of(id, |r| r.keeping = share);
    }
}

/// The shows that keep their newest: fetch what's missing, drop what's had its turn.
pub(super) fn keep_newest() {
    pool::bg(
        || {
            let (fetch, drop) = api().podcasts_keeping()?;
            Ok::<_, String>((fetch, drop))
        },
        |r| {
            let Ok((ids, drop)) = r else { return };
            let playing = sound::current();
            for id in drop.into_iter().filter(|id| playing != Some(*id)) {
                unkeep(id, false);
            }
            if !ids.is_empty() {
                fetch(ids.into_iter().map(|id| (id, true)).collect());
            }
        },
    );
}

// ── looking for new episodes ────────────────────────────────────────────────

/// Look at the feeds that are due, or at all of them.
pub fn look(all: bool) {
    if with(|d| std::mem::replace(&mut d.checking, true)) {
        return;
    }
    let every = prefs().every.parse::<i64>().map(|m| m * 60);
    let seconds = if all { 0 } else { every.unwrap_or(i64::MAX / 4) };
    if all {
        g().set_checking(true);
    }
    let before = with(|d| d.fresh.len());
    std::thread::spawn(move || {
        let due = api().podcasts_due(seconds).unwrap_or_default();
        let next = std::sync::Mutex::new(due.iter());
        let new = std::sync::atomic::AtomicUsize::new(0);
        let bad = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..due.len().min(6) {
                s.spawn(|| {
                    loop {
                        let Some(id) = next.lock().unwrap().next().copied() else { return };
                        match api().podcast_look(id) {
                            Ok(ids) => new.fetch_add(ids.len(), Ordering::Relaxed),
                            Err(_) => bad.fetch_add(1, Ordering::Relaxed),
                        };
                    }
                });
            }
        });
        let (looked, new, bad) = (due.len(), new.into_inner(), bad.into_inner());
        let _ = slint::invoke_from_event_loop(move || {
            with(|d| {
                d.checking = false;
                d.looked = Some(Instant::now());
            });
            g().set_checking(false);
            if looked > 0 || before == 0 {
                reload();
                keep_newest();
            }
            if all {
                let mut say = match new {
                    0 => "Nothing new".to_string(),
                    n => fmt::plural_of(n, "new episode", "new episodes"),
                };
                if bad > 0 {
                    say = format!("{say}. {} didn't answer", fmt::plural_of(bad, "feed", "feeds"));
                }
                toast::say(&say);
            }
        });
    });
}

pub fn minute() {
    // an hour's wait is counted by the feeds' own last look, in the database
    if with(|d| d.looked.is_some_and(|t| t.elapsed() > Duration::from_secs(270))) {
        look(false);
    }
}

pub fn start() {
    reload();
    slint::Timer::single_shot(Duration::from_secs(12), || {
        look(false);
        pool::spawn(|| {
            let _ = api().podcasts_sweep();
            let _ = api().podcasts_tidy();
        });
    });
}

// ── the moments you marked ──────────────────────────────────────────────────

pub fn load_marks() {
    pool::interactive(
        || api().podcast_marks(None),
        |r| match r {
            Ok(marks) => {
                with(|d| d.marks = marks);
                build_marks();
            }
            Err(e) => toast::bad(&e),
        },
    );
}

pub(super) fn mark_row(m: &Mark, first: bool, length: f64) -> PodMark {
    let picture = art(&m.image);
    PodMark {
        id: m.id as i32,
        episode: m.episode_id as i32,
        seconds: m.at as f32,
        at: ss(super::clock(m.at)),
        x: if length > 0.0 { (m.at / length).clamp(0.0, 1.0) as f32 } else { 0.0 },
        note: ss(&m.note),
        said: ss(quoted(&m.said)),
        made: ss(fmt::day_label(m.made_at)),
        title: ss(&m.episode),
        show: ss(&m.show),
        picture: images::get(&picture, Size::Thumb),
        picture_url: ss(picture),
        first,
        editing: with(|d| d.editing) == m.id,
    }
}

/// By episode, the one you marked last first; an episode's in its own order.
fn by_episode(marks: &[Mark], find: &str) -> Vec<Mark> {
    let words: Vec<String> = find.to_lowercase().split_whitespace().map(String::from).collect();
    let fits = |m: &Mark| {
        let all = format!("{} {} {} {}", m.note, m.said, m.episode, m.show).to_lowercase();
        words.iter().all(|w| all.contains(w))
    };
    let mut newest: HashMap<i64, i64> = HashMap::new();
    for m in marks {
        let t = newest.entry(m.episode_id).or_default();
        *t = m.made_at.max(*t);
    }
    let mut out: Vec<Mark> = marks.iter().filter(|m| fits(m)).cloned().collect();
    out.sort_by(|a, b| {
        let key = |m: &Mark| (std::cmp::Reverse(newest[&m.episode_id]), m.episode_id);
        key(a).cmp(&key(b)).then(a.at.total_cmp(&b.at))
    });
    out
}

fn build_marks() {
    let (list, total) = with(|d| (by_episode(&d.marks, &d.find), d.marks.len()));
    let mut last = 0;
    let rows = list.iter().map(|m| mark_row(m, std::mem::replace(&mut last, m.episode_id) != m.episode_id, 0.0)).collect();
    g().set_marks_total(total as i32);
    models(|m| sync(&m.marks, rows));
}

/// Marks changed: here, and on the episode's own page.
pub(super) fn marks_changed(episode: i64) {
    if ui().global::<crate::Nav>().get_page() == "podcasts-moments" {
        load_marks();
    }
    page::load_marks(episode);
}

pub(super) fn edit_mark(id: i64) {
    with(|d| d.editing = id);
    build_marks();
    page::marks_shown();
    if id == 0 {
        // the field is gone: the keys work again
        ui().invoke_take_keys();
    }
}

fn episode_of(id: i64) -> i64 {
    with(|d| d.marks.iter().find(|m| m.id == id).map(|m| m.episode_id)).or_else(|| page::mark(id).map(|m| m.episode_id)).unwrap_or(0)
}

fn note_mark(id: i64, note: String) {
    let ep = episode_of(id);
    with(|d| d.editing = 0);
    ui().invoke_take_keys();
    pool::interactive(
        move || api().podcast_mark_note(id, &note),
        move |r| {
            if let Err(e) = r {
                toast::bad(&e);
            }
            marks_changed(ep);
        },
    );
}

fn drop_mark(id: i64) {
    let Some(mark) = with(|d| d.marks.iter().find(|m| m.id == id).cloned()).or_else(|| page::mark(id)) else { return };
    let ep = mark.episode_id;
    pool::interactive(
        move || api().podcast_unmark(id),
        move |r| match r {
            Ok(()) => {
                each_of(ep, |r| r.marks = (r.marks - 1).max(0));
                marks_changed(ep);
                toast::offer("Mark removed", "Undo", move || {
                    pool::interactive(
                        move || api().podcast_remark(&mark),
                        move |_| {
                            each_of(ep, |r| r.marks += 1);
                            marks_changed(ep);
                        },
                    );
                });
            }
            Err(e) => toast::bad(&e),
        },
    );
}

/// Words taken from the middle of a sentence say so.
fn quoted(said: &str) -> String {
    let said = said.trim();
    let mid = said.chars().next().is_some_and(char::is_lowercase);
    if mid { format!("…{said}") } else { said.to_string() }
}

/// What a marked moment says, for pasting somewhere else.
fn mark_text(m: &Mark) -> String {
    let mut out = String::new();
    if !m.said.is_empty() {
        out.push_str(&format!("“{}”\n", quoted(&m.said)));
    }
    if !m.note.is_empty() {
        out.push_str(&format!("{}\n", m.note));
    }
    out.push_str(&format!("{}, {}, at {}", m.episode, m.show, super::clock(m.at)));
    out
}

fn copy_mark(id: i64) {
    if let Some(m) = with(|d| d.marks.iter().find(|m| m.id == id).cloned()).or_else(|| page::mark(id)) {
        actions::copy(&mark_text(&m));
        toast::say("Copied");
    }
}

pub(super) fn marked(ep: i64) {
    each_of(ep, |r| r.marks += 1);
}

pub fn init() {
    let pods = g();
    models(|m| {
        pods.set_shows(ModelRc::from(m.shows.clone()));
        pods.set_started(ModelRc::from(m.started.clone()));
        pods.set_new_ones(ModelRc::from(m.fresh.clone()));
        pods.set_queue(ModelRc::from(m.queue.clone()));
        pods.set_kept(ModelRc::from(m.kept.clone()));
        pods.set_episodes(ModelRc::from(m.episodes.clone()));
        pods.set_marks(ModelRc::from(m.marks.clone()));
    });
    pods.on_refresh(|| look(true));
    pods.on_play(|id| play(id as i64));
    pods.on_play_at(|id, t| sound::play(id as i64, Some(t as f64)));
    pods.on_restart(|id| sound::play(id as i64, Some(0.0)));
    pods.on_open_episode(|id| nav::go(&format!("listening:{id}")));
    pods.on_open_show(|id| nav::go(&format!("podcast:{id}")));
    pods.on_enqueue(|id| enqueue(id as i64));
    pods.on_play_next(|id| play_next(id as i64));
    pods.on_queue_move(queue_move);
    pods.on_clear_queue(clear_queue);
    pods.on_aside(|id| aside(id as i64));
    pods.on_clear_new(clear_new);
    pods.on_heard(|id, on| heard(id as i64, on));
    pods.on_save(|id| save(id as i64));
    pods.on_keep(|id| keep(id as i64));
    pods.on_set_longest(|k| {
        set_pref("longest", json!(k.as_str()));
        build_listen();
    });
    pods.on_order_shows(|k| {
        set_pref("order", json!(k.as_str()));
        build();
    });
    pods.on_open_folder(|| {
        let dir = api().podcasts_folder();
        let _ = std::fs::create_dir_all(&dir);
        if open::that_detached(&dir).is_err() {
            toast::bad("The folder couldn't be opened.");
        }
    });
    pods.on_find_marks(|t| {
        with(|d| d.find = t.to_string());
        build_marks();
    });
    pods.on_edit_mark(|id| edit_mark(id as i64));
    pods.on_note_mark(|id, t| note_mark(id as i64, t.to_string()));
    pods.on_drop_mark(|id| drop_mark(id as i64));
    pods.on_copy_mark(|id| copy_mark(id as i64));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_kept_by_episode() {
        let m = |id, episode_id, at, made_at, note: &str| Mark { id, episode_id, at, made_at, note: note.into(), episode: format!("Ep {episode_id}"), ..Default::default() };
        let marks = [m(1, 7, 90.0, 100, "tea"), m(2, 8, 5.0, 200, "rain"), m(3, 7, 30.0, 300, "a river"), m(4, 8, 2.0, 150, "")];
        let ids = |find: &str| by_episode(&marks, find).iter().map(|m| m.id).collect::<Vec<_>>();
        // episode 7 was marked last; its marks run in its own order
        assert_eq!(ids(""), [3, 1, 4, 2]);
        assert_eq!(ids("RAIN"), [2]);
        assert_eq!(ids("ep 7 tea"), [1]);
        assert_eq!(ids("nothing"), [0i64; 0]);
    }

    #[test]
    fn a_mark_reads_as_a_quotation() {
        let m = Mark { said: "Slow down. ".into(), note: "For Sunday".into(), episode: "On walking".into(), show: "Quiet Hours".into(), at: 3764.0, ..Default::default() };
        assert_eq!(mark_text(&m), "“Slow down.”\nFor Sunday\nOn walking, Quiet Hours, at 1:02:44");
        assert_eq!(quoted("so I left it there. "), "…so I left it there.");
        assert_eq!(quoted(""), "");
    }

    #[test]
    fn episodes_are_numbered_as_their_show_does() {
        let e = |kind: &str, season, number| label(&Episode { kind: kind.into(), season, number, ..Default::default() });
        assert_eq!(e("full", 0, 0), "");
        assert_eq!(e("full", 0, 12), "Episode 12");
        assert_eq!(e("full", 2, 7), "Season 2, episode 7");
        assert_eq!(e("trailer", 2, 0), "Trailer");
    }
}

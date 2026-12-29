//! Films & Series: titles, catalogues, streams and subtitles come from your
//! Stremio add-ons (`addons`), films that are free to share from the Internet
//! Archive (`free`), and the rest from your folders (`library`). Your lists and
//! places stay on this computer (`store`).
//!
//! A title's key is its kind and its add-on's id ("movie:tt0047478"); an episode
//! adds its own ("series:tt0098936 tt0098936:1:2"). That's what plays (`plays`).
//!
//! Routes: `films` (home), `films-discover[:<catalogue>]`, `films-list[:<shelf>]`,
//! `films-calendar`, `films-search`, `films-addons`, `film:<key>`.

pub mod addons;
mod browse;
mod find;
pub mod free;
pub mod gather;
mod home;
pub mod ia;
mod kept;
pub mod knows;
pub mod library;
mod list;
pub mod meta;
mod mine;
pub mod prefs;
pub mod shape;
pub mod share;
pub mod store;
pub mod streams;
pub mod title;
pub mod watch;
pub mod ways;
mod wiki;

use crate::api::Get;
use crate::images::{self, Size};
use crate::{Films, fmt, nav, pool, toast, ui};
use gather::Going;
use meta::{Kind, Title};
use serde_json::Value;
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};

thread_local! {
    // every list of titles on screen, so a change (seen, on your list) shows
    // everywhere at once
    static MODELS: RefCell<Vec<Weak<VecModel<crate::Film>>>> = const { RefCell::new(Vec::new()) };
    /// Titles asked for by `fill`: once a run, whatever came of it.
    static FILLED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

pub(crate) fn fl() -> Films<'static> {
    ui().global::<Films>()
}

pub(crate) fn region() -> String {
    let r = store::read(|d| d.region.clone());
    if r.is_empty() { crate::regions::of_locale() } else { r }
}

/// Where you are, as Wikidata's number (0: a country not listed).
pub(crate) fn region_item() -> i64 {
    crate::regions::region_item(&region()).unwrap_or(0)
}

// ── rows ────────────────────────────────────────────────────────────────────

fn progress_of(plays: &str) -> f32 {
    gather::share_of(plays) as f32
}

/// A title as the pages draw it.
pub(crate) fn row(t: &Title) -> crate::Film {
    let key = t.key();
    let still = gather::wide(&t.still, &t.poster);
    crate::Film {
        title: t.name.as_str().into(),
        line: t.year.as_str().into(),
        poster: images::get(&t.poster, Size::Thumb),
        poster_url: t.poster.as_str().into(),
        still_url: still.into(),
        series: t.kind == Kind::Series,
        watched: gather::seen(&key),
        listed: store::listed(&key),
        progress: progress_of(&key),
        plays: key.as_str().into(),
        key: key.into(),
        ..Default::default()
    }
}

/// Something to go on with, as a still.
pub(crate) fn row_going(g: &Going) -> crate::Film {
    let t = gather::known(&g.key).unwrap_or_default();
    let id = g.plays.split_once(' ').map_or("", |x| x.1);
    let still = t.episodes.iter().find(|e| e.id == id).map(|e| e.still.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| gather::wide(&t.still, &t.poster));
    crate::Film {
        key: g.key.as_str().into(),
        plays: g.plays.as_str().into(),
        line: if g.label.is_empty() { t.year.as_str().into() } else { g.label.as_str().into() },
        note: if g.left > 0.0 { fmt::left(g.left).into() } else { Default::default() },
        still: images::get(&still, Size::Large),
        still_url: still.into(),
        progress: g.share as f32,
        watched: false,
        ..row(&t)
    }
}

fn apply_picture(row: &mut crate::Film, url: &str, img: &Image) -> bool {
    let mut hit = false;
    if row.poster_url == url {
        row.poster = img.clone();
        hit = true;
    }
    if row.still_url == url {
        row.still = img.clone();
        hit = true;
    }
    hit
}

/// Titles for a page, kept up to date as pictures arrive and your marks change.
pub(crate) fn model(rows: Vec<crate::Film>) -> ModelRc<crate::Film> {
    ModelRc::from(model_rc(rows))
}

/// The same, kept by the caller to add more to.
pub(crate) fn model_rc(rows: Vec<crate::Film>) -> Rc<VecModel<crate::Film>> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, apply_picture);
    MODELS.with(|ms| {
        let mut ms = ms.borrow_mut();
        ms.retain(|w| w.strong_count() > 0);
        ms.push(Rc::downgrade(&m));
    });
    m
}

/// Something about you changed (seen, your list, your place): every list on
/// screen shows it.
pub(crate) fn marks_changed() {
    let models: Vec<_> = MODELS.with(|ms| ms.borrow().iter().filter_map(Weak::upgrade).collect());
    for m in models {
        for i in 0..m.row_count() {
            let Some(mut r) = m.row_data(i) else { continue };
            let episode = r.plays != r.key;
            let watched = if episode { store::watched(&r.plays) } else { gather::seen(&r.key) };
            let (listed, progress) = (store::listed(&r.key), progress_of(&r.plays));
            if r.watched != watched || r.listed != listed || (r.progress - progress).abs() > 0.001 {
                r.watched = watched;
                r.listed = listed;
                r.progress = progress;
                m.set_row_data(i, r);
            }
        }
    }
    side();
    title::marks_changed();
}

/// Titles of your lists that aren't known here yet (another device put them there,
/// or an older version did) are asked for; then `done`, if there were any.
pub(crate) fn fill(keys: &[String], done: impl FnOnce() + 'static) {
    let want: Vec<String> = keys
        .iter()
        .filter(|k| gather::known(k).is_none_or(|t| t.poster.is_empty() || t.name.is_empty()))
        .filter(|k| FILLED.with(|f| f.borrow_mut().insert(k.to_string())))
        .take(60)
        .cloned()
        .collect();
    if want.is_empty() {
        return;
    }
    pool::bg(
        move || addons::titles_of(&want),
        move |got| {
            got.iter().for_each(ways::remember);
            if !got.is_empty() {
                done();
            }
        },
    );
}

/// The titles of keys, as far as they're known here.
pub(crate) fn titles(keys: impl IntoIterator<Item = String>) -> Vec<Title> {
    keys.into_iter().filter_map(|k| gather::known(&k)).filter(|t| !t.name.is_empty()).collect()
}

// ── starting ────────────────────────────────────────────────────────────────

pub fn init() {
    let f = fl();
    f.on_refresh(refresh);
    f.on_open(|key| go_to(&format!("film:{key}")));
    f.on_play(|key, plays| play(&key, &plays));
    f.on_toggle_list(|key| toggle_list(&key, None));
    f.on_go(|r| go_to(&r));
    home::init();
    browse::init();
    list::init();
    title::init();
    mine::init();
    prefs::init();
    watch::init();
}

/// A page, with the player in its corner.
pub(crate) fn go_to(route: &str) {
    if crate::player::is_active() {
        crate::player::minimize();
    }
    nav::go(route);
}

pub fn start() {
    prefs::p2p_here();
    side();
    if store::read(|d| !d.folders.is_empty()) {
        scan_folders(false);
    }
    // names the add-ons go by, for the lists of streams
    pool::spawn(addons::learn);
    // films an older version knew by Wikidata's number
    let old = store::unsettled();
    if !old.is_empty() {
        pool::bg(
            move || free::numbers(&old),
            |found| {
                if let Ok(found) = found {
                    store::settle(&found);
                    marks_changed();
                    if nav::current() == "films" {
                        home::show(false);
                    }
                }
            },
        );
    }
}

/// Once a minute: when things would end.
pub fn minute() {
    match nav::current().split(':').next() {
        Some("films") => home::clock(),
        Some("film") => title::clock(),
        _ => {}
    }
}

pub fn show(route: &str, again: bool) {
    let (page, rest) = route.split_once(':').unwrap_or((route, ""));
    match page {
        "films-discover" => browse::show(rest, again),
        "films-list" => list::show(rest),
        "films-calendar" => list::calendar(again),
        "films-search" => browse::show_search(),
        "films-addons" => mine::show(),
        "film" => title::show(rest, again),
        _ => home::show(again),
    }
}

pub fn refresh() {
    kept::expire("");
    find::forget();
    if store::read(|d| !d.folders.is_empty()) {
        scan_folders(false);
    }
    show(&nav::current(), true);
}

/// The add-ons changed: what they said before says nothing any more.
pub(crate) fn addons_changed() {
    kept::expire("");
    find::forget();
    home::forget();
    browse::forget();
    title::ways_changed();
    watch::ways_changed();
}

// ── playing ─────────────────────────────────────────────────────────────────

/// Play from a list: where you are, by the best way there is.
fn play(key: &str, plays: &str) {
    title::play(key, if plays.is_empty() { key } else { plays }, false);
}

// ── your lists ──────────────────────────────────────────────────────────────

/// On or off your list to watch. `on`: None turns it over, and can be undone.
pub(crate) fn toggle_list(key: &str, on: Option<bool>) {
    let was = store::listed(key);
    let now = on.unwrap_or(!was);
    if was == now || meta::parts(key).is_none() {
        return;
    }
    let set = |key: &str, on: bool| {
        store::set_listed("watchlist", key, on, fmt::now());
        marks_changed();
        list::changed();
    };
    set(key, now);
    if on.is_none() {
        let key = key.to_string();
        toast::offer(if now { "Added to To watch" } else { "Removed from To watch" }, "Undo", move || set(&key, was));
    }
}

/// A film that's been seen leaves your list, if that's what you want.
pub(crate) fn seen_now(plays: &str) {
    if !plays.contains(' ') && store::read(|d| d.off_watchlist) {
        toggle_list(plays, Some(false));
    }
    marks_changed();
}

pub(crate) fn scan_folders(say: bool) {
    prefs::scanning(true);
    pool::bg(library::scan, move |(found, unknown)| {
        prefs::scanning(false);
        prefs::folders_shown();
        find::forget();
        list::changed();
        if say {
            toast::say(&match (found, unknown) {
                (0, 0) => "No films or episodes in your folders".to_string(),
                (n, 0) => format!("Found {}", fmt::plural_of(n, "file", "files")),
                (n, u) => format!("Found {}, {u} not recognised", fmt::plural_of(n + u, "file", "files")),
            });
        }
    });
}

/// The sidebar: what you go on with, then your list.
pub(crate) fn side() {
    let going = gather::going(fmt::now());
    let mut rows: Vec<crate::Film> = going.iter().take(5).map(row_going).collect();
    let listed = gather::shelf("watchlist", None).into_iter().map(|k| k.key).filter(|k| !going.iter().any(|g| g.key == *k)).take(12);
    rows.extend(titles(listed).iter().map(row).filter(|r| !r.watched));
    rows.iter_mut().for_each(|r| {
        if r.plays == r.key && r.progress == 0.0 {
            r.note = Default::default();
        }
    });
    rows.retain(|r| !r.title.is_empty());
    fl().set_side(model(rows));
}

// ── keys ────────────────────────────────────────────────────────────────────

pub fn key(text: &str) -> bool {
    let page = nav::current();
    let page = page.split(':').next().unwrap_or_default();
    let tab = |n: &str| match n {
        "1" => Some("films"),
        "2" => Some("films-discover"),
        "3" => Some("films-list"),
        "4" => Some("films-calendar"),
        "5" => Some("films-addons"),
        _ => None,
    };
    if let Some(route) = tab(text) {
        nav::go(route);
        return true;
    }
    match text {
        "/" => {
            let f = fl();
            f.set_focus_search(f.get_focus_search() + 1);
            true
        }
        "r" => {
            refresh();
            true
        }
        _ if page == "film" => title::key(text),
        "p" if page == "films" => home::play(),
        _ => false,
    }
}

// ── Saved, and the phone ────────────────────────────────────────────────────

pub fn open_saved(item: &Value) -> bool {
    match gather::of_saved(item) {
        Some(gather::Saved::Key(key)) => {
            nav::go(&format!("film:{key}"));
            true
        }
        // saved when the room read TMDB
        Some(gather::Saved::Tmdb(n)) => {
            pool::bg(
                move || free::of_tmdb(n),
                |id| match id {
                    Some(id) => nav::go(&format!("film:{}", meta::key(Kind::Movie, &id))),
                    None => toast::bad("Couldn’t find that film."),
                },
            );
            true
        }
        None => item.at("extra").s("key").split_once(':').is_some_and(|_| {
            nav::go(&format!("film:{}", item.at("extra").s("key")));
            true
        }),
    }
}

/// What a phone is kept in step with.
pub static SHARED: crate::share::Shared = crate::share::Shared {
    kinds: &share::SHARES,
    all: |kind| Ok(share::shares(kind)),
    take: |kind, changes| {
        share::take(kind, changes);
        Ok(())
    },
    taken: |_| {
        marks_changed();
        list::changed();
        if nav::current() == "films" {
            home::show(false);
        }
    },
};

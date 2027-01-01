//! Anime library, search, weekly schedule and title pages.
//! Rebuild pages as data arrives from the embedded AniList client.
//! List edits are optimistic and rolled back if AniList refuses them.

pub mod knows;
mod bio;
mod browse;
pub mod cards;
pub(crate) mod edit;
pub mod give;
mod html;
mod markup;
mod md;
pub mod party;
mod people;
mod profile;
mod social;
pub mod shape;
mod studio;
mod title;
mod wanted;
pub mod watching;

use crate::api::{Get, api, query};
use crate::images::{self, Size};
use crate::{AirDay, Airing, Anime, Cast, Choice, DayPart, Pick, Show, ShowRow, Stat, WeekDay, fmt, local, nav, pool, store, toast, ui};
use chrono::{Datelike, Local, TimeZone, Timelike};
use serde_json::{Value, json};
use shape::{Ep, Watch};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// On Watching but untouched this long: "left a while ago".
const STALLED_AFTER: i64 = 30 * 86400;
/// The list is read again when you come back to the room after this long.
const STALE_AFTER: i64 = 120;

#[derive(Default)]
struct Data {
    entries: Vec<Value>,
    viewer: Value,
    list_loaded: bool,
    list_at: i64,
    connected: bool,
    error: String,
    // every title seen anywhere, by id, as it was listed (for a quick title page)
    known: HashMap<i64, Value>,
    // a title's full details, and its episodes once a source has been asked
    details: HashMap<i64, Value>,
    episodes: HashMap<i64, Vec<Ep>>,
    eps_waiting: HashSet<i64>,
    audio: HashMap<i64, String>,
    // this week
    week: Vec<Value>,
    week_loaded: bool,
    week_mine: bool,
    // the season
    season: (String, i32),
    season_now: (String, i32),
    season_items: Vec<Value>,
    season_left: Vec<Value>,
    season_token: u64,
    season_format: String,
    season_sort: String,
    // your list
    shelf: String,
    list_sort: String,
    list_view: String,
    list_filter: String,
    list_genres: Vec<String>, // genres a title has to have, all of them
    trending: Vec<Value>,
    // what comes next after what you finished
    sequels: Vec<Value>,
    sequels_asked: bool,
    // home's rows from the whole of AniList
    seasonal: Vec<Value>,
    seasonal_asked: bool,
    trending_asked: bool,
    genre_rows: Vec<(String, Vec<Value>)>,
    genres_for: String,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data::default());
}

fn a() -> Anime<'static> {
    ui().global::<Anime>()
}

fn with<R>(f: impl FnOnce(&mut Data) -> R) -> R {
    D.with(|d| f(&mut d.borrow_mut()))
}

// ── starting ────────────────────────────────────────────────────────────────

pub fn init() {
    let now = Local::now();
    let (season, year) = shape::season_of(now.month(), now.year());
    let saved = local::get("anime");
    with(|d| {
        d.connected = true;
        d.season = (season.into(), year);
        d.season_now = (season.into(), year);
        d.season_format = "all".into();
        d.season_sort = "popular".into();
        d.shelf = saved.s("shelf").to_string();
        if d.shelf.is_empty() {
            d.shelf = "CURRENT".into();
        }
        d.list_sort = saved.s("sort").to_string();
        if d.list_sort.is_empty() {
            d.list_sort = "recent".into();
        }
        d.list_view = saved.s("view").to_string();
        if d.list_view.is_empty() {
            d.list_view = "posters".into();
        }
        d.week_mine = saved.get("week_mine").and_then(Value::as_bool).unwrap_or(false);
    });
    let an = a();
    an.set_now_season(season.into());
    an.set_season_label(format!("{} {year}", shape::season_word(season)).into());
    an.set_season_now(true);
    with(|d| {
        an.set_shelf(d.shelf.clone().into());
        an.set_list_sort(d.list_sort.clone().into());
        an.set_list_view(d.list_view.clone().into());
        an.set_week_mine(d.week_mine);
    });

    an.on_refresh(refresh);
    an.on_open(|id| nav::go(&format!("title:{id}")));
    an.on_play_next(|id| play_next(id as i64));
    an.on_bump(|id, by| bump(id as i64, by as i64));
    an.on_plan(|id| set_status(id as i64, "PLANNING"));
    an.on_start(|id| {
        set_status(id as i64, "CURRENT");
        play_episode(id as i64, 1);
    });
    an.on_connect(|| nav::go("settings:anime"));
    an.on_set_week_mine(|on| {
        with(|d| d.week_mine = on);
        remember_view();
        build_week();
    });
    an.on_step_season(|by| {
        let (s, y) = with(|d| d.season.clone());
        let (s, y) = shape::step_season(&s, y, by);
        with(|d| d.season = (s.into(), y));
        load_season();
    });
    an.on_set_season_format(|f| {
        with(|d| d.season_format = f.to_string());
        build_season();
    });
    an.on_set_season_sort(|s| {
        with(|d| d.season_sort = s.to_string());
        build_season();
    });
    an.on_set_shelf(|s| {
        // the filters stay on: "Also 3 on Completed" goes there to see them
        with(|d| d.shelf = s.to_string());
        remember_view();
        build_list();
        nav::scroll_by(-1e7);
    });
    an.on_set_list_sort(|s| {
        with(|d| d.list_sort = s.to_string());
        remember_view();
        build_list();
    });
    an.on_set_list_view(|v| {
        with(|d| d.list_view = v.to_string());
        remember_view();
        build_list();
    });
    an.on_set_list_filter(|f| {
        with(|d| d.list_filter = f.to_string());
        build_list();
    });
    an.on_pick_list_genre(|g| {
        with(|d| {
            if g.is_empty() {
                d.list_genres.clear();
            } else {
                shape::toggle_genre(&mut d.list_genres, &g);
            }
        });
        build_list();
    });
    an.on_clear_list_filters(|| {
        with(|d| {
            d.list_filter.clear();
            d.list_genres.clear();
        });
        a().set_list_filter("".into());
        build_list();
    });
    an.on_search(|q| browse::search(q.trim()));
    an.on_pick_genre(|g| browse::genre(&g));

    title::init();
    watching::init();
    browse::init();
    people::init();
    studio::init();
    social::init();
    profile::init();
    edit::init();
    cards::init();
    give::init();
    party::init();
}

fn remember_view() {
    let v = with(|d| json!({ "shelf": d.shelf, "sort": d.list_sort, "view": d.list_view, "week_mine": d.week_mine }));
    local::set("anime", v);
}

/// Only the account list is shared across rooms. Defer the multi-page
/// calendar and recommendations until the corresponding page is visible.
pub fn start() {
    load_list(false);
}

fn load_home_rows() {
    load_seasonal();
    load_trending();
    if with(|d| d.list_loaded && d.connected) {
        load_genre_rows();
        load_sequels();
    }
}

/// AniList was linked or unlinked in Settings: read the list again.
pub fn account_changed() {
    refresh();
    social::account_changed();
    title::account_changed();
}

fn refresh() {
    let an = a();
    if an.get_refreshing() {
        return;
    }
    an.set_refreshing(true);
    pool::bg(|| api().post("/refresh?scope=anime&keep=1", &json!({})), |_| {
        with(|d| {
            d.week_loaded = false;
            d.sequels_asked = false;
            d.seasonal_asked = false;
            d.trending_asked = false;
            d.genres_for.clear();
            d.details.clear();
        });
        load_list(true);
        match nav::current().as_str() {
            "anime-week" => load_week(),
            "anime-season" => load_season(),
            route if route.starts_with("title:") => title::refresh_section(),
            "anime" => {
                load_seasonal();
                load_trending();
            }
            _ => {}
        }
    });
}

/// The route on screen changed (`again`: you picked the place you're at).
pub fn show(route: &str, again: bool) {
    let (page, arg) = route.split_once(':').unwrap_or((route, ""));
    match page {
        "anime" | "anime-list" => {
            let stale = with(|d| d.list_loaded && fmt::now() - d.list_at > STALE_AFTER);
            if again || stale {
                load_list(true);
            }
            if page == "anime" {
                load_home_rows();
            }
        }
        "anime-week" => {
            if again || !with(|d| d.week_loaded) {
                load_week();
            }
        }
        "anime-season" => {
            let empty = with(|d| d.season_items.is_empty() && d.season_left.is_empty());
            if again || empty {
                load_season();
            }
        }
        "anime-browse" => browse::show(again),
        "anime-social" => social::show(again),
        "title" => {
            if let Ok(id) = arg.parse::<i64>() {
                title::open(id, again);
            }
        }
        "character" => {
            if let Ok(id) = arg.parse::<i64>() {
                people::open_character(id, again);
            }
        }
        "person" => {
            if let Ok(id) = arg.parse::<i64>() {
                people::open_person(id, again);
            }
        }
        "studio" => {
            if let Ok(id) = arg.parse::<i64>() {
                studio::open(id, again);
            }
        }
        "user" => profile::open(arg, again),
        _ => {}
    }
}

// ── your list ───────────────────────────────────────────────────────────────

fn load_list(quiet: bool) {
    let an = a();
    if !quiet || !with(|d| d.list_loaded) {
        an.set_loading(true);
    }
    pool::bg(|| api().get("/anime/lists"), |res| {
        let an = a();
        an.set_loading(false);
        an.set_refreshing(false);
        match res {
            Ok(v) => {
                let entries = entries_of(v.list("lists"));
                with(|d| {
                    for e in &entries {
                        let m = e.at("media");
                        if let Some(id) = m.i("id") {
                            d.known.insert(id, m.clone());
                        }
                    }
                    d.entries = entries;
                    d.viewer = v.at("viewer").clone();
                    d.list_loaded = true;
                    d.list_at = fmt::now();
                    d.connected = true;
                    d.error.clear();
                });
                let viewer = with(|d| d.viewer.clone());
                an.set_viewer(viewer.s("name").into());
                let face = viewer.s("avatar_url").to_string();
                images::when(&face, Size::Face, |img| a().set_viewer_face(img));
                if nav::current() == "anime" {
                    load_genre_rows();
                    load_sequels();
                }
            }
            Err(e) => with(|d| {
                // the backend says 401 in words: "anilist is not connected", "anilist token expired — reconnect"
                let low = e.to_lowercase();
                if low.starts_with("anilist") && (low.contains("not connected") || low.contains("reconnect")) {
                    d.connected = false;
                } else {
                    d.error = e;
                }
                d.list_loaded = true;
            }),
        }
        build_all();
        title::list_changed();
        social::viewer_known();
    });
}

/// Every title on the list once: custom lists repeat titles from the shelves.
fn entries_of(lists: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for g in lists {
        if g.b("custom") {
            continue;
        }
        for e in g.list("entries") {
            let Some(id) = e.at("media").i("id") else { continue };
            if seen.insert(id) {
                out.push(e.clone());
            }
        }
    }
    out
}

fn entry_of(id: i64) -> Option<Value> {
    with(|d| d.entries.iter().find(|e| e.at("media").i("id") == Some(id)).cloned())
}

/// The media of a title, as fully as it's known here.
fn media_of(id: i64) -> Option<Value> {
    with(|d| d.details.get(&id).cloned().or_else(|| d.known.get(&id).cloned()))
}

fn score_format() -> String {
    with(|d| d.viewer.s("score_format").to_string())
}

fn local_progress(key: &str) -> Option<(f64, f64)> {
    store::progress(key)
}

/// Where you are with a title, from your list (or the media's own list entry).
fn watch_of(m: &Value) -> (String, Watch, Value) {
    let id = m.i("id").unwrap_or(0);
    let entry = entry_of(id).unwrap_or_else(|| m.at("list_entry").clone());
    let status = entry.s("status").to_string();
    let watched = entry.i("progress").unwrap_or(0);
    let w = shape::watch(m, &status, watched, &local_progress, fmt::now());
    (status, w, entry)
}

// ── a title as the interface shows it ───────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Ctx {
    Feature,
    Going,
    Stalled,
    Soon,
    Side,
    Poster,
    Season,
    Plan,
    Row,
    Card, // a result with its story: Browse's cards
    Work, // a studio's: when it came out, and its score
}

fn minutes(m: i64) -> String {
    if m < 60 {
        format!("{m} min")
    } else if m < 600 {
        let (h, r) = (m / 60, m % 60);
        if r == 0 { format!("{h} h") } else { format!("{h} h {r:02} min") }
    } else {
        format!("{} h", (m as f64 / 60.0).round())
    }
}

fn year_of(m: &Value) -> String {
    m.i("year").or(m.i("start_year")).map(|y| y.to_string()).unwrap_or_default()
}

fn studio_of(m: &Value) -> String {
    m.list("studios").first().and_then(Value::as_str).unwrap_or("").to_string()
}

fn short_day(t: i64) -> String {
    let Some(dt) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let today = Local::now().date_naive();
    if dt.date_naive() == today {
        format!("Today {}", dt.format("%H:%M"))
    } else if (dt.date_naive() - today).num_days() < 7 {
        dt.format("%a %H:%M").to_string()
    } else {
        dt.format("%-d %b").to_string()
    }
}

/// When the next one airs, after "next": "today 16:28", "Thu 16:28", "3 Jan".
fn next_words(t: i64) -> String {
    let Some(dt) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let today = Local::now().date_naive();
    match (dt.date_naive() - today).num_days() {
        0 => format!("today {}", dt.format("%H:%M")),
        1 => format!("tomorrow {}", dt.format("%H:%M")),
        2..=6 => dt.format("%a %H:%M").to_string(),
        _ => dt.format("%-d %b").to_string(),
    }
}

fn airing_line(w: &Watch) -> String {
    if w.airing_at > 0 && w.airing_ep > 0 { format!("Ep {} · {}", w.airing_ep, short_day(w.airing_at)) } else { String::new() }
}

pub(crate) fn show_of(m: &Value, ctx: Ctx) -> Show {
    let id = m.i("id").unwrap_or(0);
    let (status, w, entry) = watch_of(m);
    let total_s = |n: i64| if w.total > 0 { format!("Episode {n} of {}", w.total) } else { format!("Episode {n}") };
    let format = shape::format_word(m.s("format"));
    let year = year_of(m);
    let mean = m.i("score").filter(|s| *s > 0).map(|s| format!("{s}%")).unwrap_or_default();
    let what = [format.clone(), year.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let updated = entry.i("updated_at").unwrap_or(0);
    let (kicker, line, note) = match ctx {
        Ctx::Feature => {
            let kicker = if w.next_n > 0 {
                if w.resume > 0.0 { format!("Pick up · {}", total_s(w.next_n)) } else { format!("Up next · {}", total_s(w.next_n)) }
            } else {
                what.clone()
            };
            (kicker, String::new(), facts_line(m, &w))
        }
        Ctx::Going => {
            let line = if w.resume > 0.0 {
                let dur = local_progress(&format!("anime:{id}:{}", w.next_n)).map(|p| p.1).unwrap_or(0.0);
                format!("{} left of it", fmt::left(dur * (1.0 - w.resume)).trim_end_matches(" left"))
            } else if w.left > 1 {
                format!("{} to watch · about {}", w.left, minutes(w.catch_up))
            } else if w.airing_at > 0 {
                format!("Out now · next {}", next_words(w.airing_at))
            } else {
                "The last one out".into()
            };
            (total_s(w.next_n), line, String::new())
        }
        Ctx::Soon => {
            let line = if w.airing_at > 0 { format!("Episode {} · {}", w.airing_ep, next_words(w.airing_at)) } else { String::new() };
            (what.clone(), line, String::new())
        }
        Ctx::Stalled => {
            let line = format!("Last touched {} · {} to go", fmt::ago(updated), w.left.max(1));
            (total_s(w.next_n), line, String::new())
        }
        Ctx::Side => {
            let note = if w.airing_at > 0 { short_day(w.airing_at).split(' ').next().unwrap_or("").to_string() } else { String::new() };
            (String::new(), String::new(), note)
        }
        Ctx::Poster => {
            let line = [what.clone(), mean.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            (what.clone(), line, studio_of(m))
        }
        Ctx::Season => {
            let studio = studio_of(m);
            let when = match m.s("status") {
                "NOT_YET_RELEASED" => match m.s("start_date") {
                    "" => "Date to come".to_string(),
                    d => format!("Starts {}", date_words(d)),
                },
                _ if w.aired > 0 => {
                    if w.total > 0 { format!("{} of {} out", w.aired, w.total) } else { format!("{} out", w.aired) }
                }
                _ => shape::status_word(m.s("status")).to_string(),
            };
            let line = [studio, when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            (what.clone(), line, mean.clone())
        }
        Ctx::Plan => {
            let eps = if w.total > 1 { format!("{} episodes", w.total) } else { String::new() };
            let line = [format.clone(), eps, year.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            (what.clone(), line, String::new())
        }
        Ctx::Row => {
            let line = if updated > 0 { fmt::ago(updated) } else { String::new() };
            (what.clone(), line, studio_of(m))
        }
        Ctx::Card => {
            let eps = if w.total > 1 { format!("{} episodes", w.total) } else { String::new() };
            let line = [eps, when_of(m), studio_of(m)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            (if format.is_empty() { "Anime".into() } else { format.clone() }, line, String::new())
        }
        Ctx::Work => {
            let line = [format.clone(), mean.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            (when_of(m), line, String::new())
        }
    };
    let score = entry.f("score").unwrap_or(0.0);
    // the wide picture and the story only where a page shows them
    let wide = matches!(ctx, Ctx::Feature | Ctx::Going | Ctx::Stalled);
    let banner_url = if wide { m.s("banner").to_string() } else { String::new() };
    let desc = match ctx {
        Ctx::Feature => first_sentences(&shape::plain(m.s("description")), 260),
        Ctx::Card => first_sentences(&shape::plain(m.s("description")), 320),
        _ => String::new(),
    };
    let cover_url = if ctx == Ctx::Side || ctx == Ctx::Row {
        if m.s("cover").is_empty() { m.s("cover_xl") } else { m.s("cover") }
    } else if m.s("cover_xl").is_empty() {
        m.s("cover")
    } else {
        m.s("cover_xl")
    }
    .to_string();
    Show {
        id: id as i32,
        title: m.s("title").into(),
        native: m.s("title_native").into(),
        cover: images::get(&cover_url, Size::Thumb),
        cover_url: cover_url.into(),
        kicker: kicker.into(),
        line: line.into(),
        note: note.into(),
        shelf: shape::shelf_name(&status).into(),
        status: status.into(),
        watched: w.watched as i32,
        aired: w.aired as i32,
        total: w.total as i32,
        next_n: w.next_n as i32,
        resume: w.resume as f32,
        left: w.left as i32,
        airing: airing_line(&w).into(),
        soon: w.airing_at > 0 && w.airing_at - fmt::now() < 86400,
        score: shape::score_text(&score_format(), score).into(),
        mean: mean.into(),
        saved: store::is_saved(&format!("anime:{id}")),
        banner: images::get(&banner_url, Size::Large),
        banner_url: banner_url.into(),
        desc: desc.into(),
        season: m.s("season").into(),
        when: when_of(m).into(),
        genres: m.list("genres").iter().filter_map(Value::as_str).take(3).collect::<Vec<_>>().join(" · ").into(),
    }
}

/// When a title came out: "Spring 2019", or the year alone.
pub fn when_of(m: &Value) -> String {
    match (m.s("season"), m.i("year").or(m.i("start_year"))) {
        (s, Some(y)) if !s.is_empty() => format!("{} {y}", shape::season_word(s)),
        (_, Some(y)) => y.to_string(),
        _ => String::new(),
    }
}

/// What a title is, in one line: "2026 · TV · 12 episodes · 24 min · MAPPA".
pub fn facts_line(m: &Value, w: &Watch) -> String {
    let eps = match w.total {
        0 => String::new(),
        1 => String::new(),
        n => format!("{n} episodes"),
    };
    let dur = m.i("duration").filter(|d| *d > 0).map(minutes).unwrap_or_default();
    [year_of(m), shape::format_word(m.s("format")).to_string(), eps, dur, studio_of(m)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "2027-01-10" → "10 January".
fn date_words(d: &str) -> String {
    match chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d") {
        Ok(day) => {
            if day.year() == Local::now().year() || day.year() == Local::now().year() + 1 {
                day.format("%-d %B").to_string()
            } else {
                day.format("%-d %B %Y").to_string()
            }
        }
        Err(_) => d.to_string(),
    }
}

pub(crate) fn set_cover_pub(s: &mut Show, url: &str, img: &Image) -> bool {
    set_cover(s, url, img)
}

fn set_cover(s: &mut Show, url: &str, img: &Image) -> bool {
    let mut hit = false;
    if s.cover_url == url {
        s.cover = img.clone();
        hit = true;
    }
    if s.banner_url == url {
        s.banner = img.clone();
        hit = true;
    }
    hit
}

pub fn shows(rows: Vec<Show>) -> ModelRc<Show> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_cover);
    ModelRc::from(m)
}

fn set_airing_cover(s: &mut Airing, url: &str, img: &Image) -> bool {
    if s.cover_url == url {
        s.cover = img.clone();
        true
    } else {
        false
    }
}

fn airings(rows: Vec<Airing>) -> ModelRc<Airing> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_airing_cover);
    ModelRc::from(m)
}

pub(crate) fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

// ── building the pages ──────────────────────────────────────────────────────

fn build_all() {
    build_home();
    build_side();
    build_list();
    build_week();
    build_season();
}

fn mine(status: &str) -> bool {
    matches!(status, "CURRENT" | "REPEATING")
}

/// Titles you're watching that have an episode to play, the one you touched
/// last first (one you'd started an episode of before the rest).
fn ready_entries() -> (Vec<Value>, Vec<Value>) {
    let entries = with(|d| d.entries.clone());
    let now = fmt::now();
    let mut ready: Vec<(bool, i64, Value)> = Vec::new();
    let mut stalled: Vec<(i64, Value)> = Vec::new();
    for e in entries {
        let status = e.s("status");
        if !mine(status) {
            continue;
        }
        let w = shape::watch(e.at("media"), status, e.i("progress").unwrap_or(0), &local_progress, now);
        if !w.can_play {
            continue;
        }
        let touched = e.i("updated_at").unwrap_or(0);
        if now - touched > STALLED_AFTER && w.resume == 0.0 {
            stalled.push((touched, e));
        } else {
            ready.push((w.resume > 0.0, touched, e));
        }
    }
    ready.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    stalled.sort_by(|a, b| b.0.cmp(&a.0));
    (ready.into_iter().map(|x| x.2).collect(), stalled.into_iter().map(|x| x.1).collect())
}

/// Home: a few titles in the big picture, then the rows.
fn build_home() {
    let an = a();
    let (connected, error) = with(|d| (d.connected, d.error.clone()));
    an.set_connected(connected);
    an.set_error(error.into());
    let (ready, stalled) = ready_entries();
    let full = |e: &Value| media_of(e.at("media").i("id").unwrap_or(0)).unwrap_or_else(|| e.at("media").clone());
    an.set_going(shows(ready.iter().map(|e| show_of(&full(e), Ctx::Going)).collect()));
    an.set_stalled(shows(stalled.iter().map(|e| show_of(&full(e), Ctx::Stalled)).collect()));
    an.set_ready_count(ready.len() as i32);

    // from your plan: what's out, the most recently added first
    let mut plan: Vec<Value> = with(|d| d.entries.iter().filter(|e| e.s("status") == "PLANNING").cloned().collect());
    plan.retain(|e| matches!(e.at("media").s("status"), "FINISHED" | "RELEASING"));
    plan.sort_by_key(|e| -e.i("created_at").unwrap_or(0));
    an.set_planned(shows(plan.iter().take(20).map(|e| show_of(e.at("media"), Ctx::Plan)).collect()));

    // yours that air in the next seven days, the soonest first
    let now = fmt::now();
    let mut soon: Vec<(i64, Value)> = with(|d| d.entries.clone())
        .into_iter()
        .filter(|e| matches!(e.s("status"), "CURRENT" | "REPEATING" | "PLANNING"))
        .filter_map(|e| {
            let t = e.at("media").i("next_airing_at")?;
            (t > now && t < now + 7 * 86400).then(|| (t, e))
        })
        .collect();
    soon.sort_by_key(|x| x.0);
    an.set_airing_soon(shows(soon.iter().map(|x| show_of(&full(&x.1), Ctx::Soon)).collect()));
    let today = if let Some(week) = with(|d| d.week_loaded.then(|| d.week.clone())) {
        week.iter().filter(|it| is_mine_airing(it) && is_today(it.i("airing_at").unwrap_or(0))).count()
    } else {
        soon.iter().filter(|(at, _)| is_today(*at)).count()
    };
    an.set_today_count(today as i32);

    // the big picture: what you're in the middle of, else what's popular now
    let mut picks: Vec<Value> = ready.iter().map(&full).collect();
    picks.sort_by_key(|m| m.s("banner").is_empty());
    picks.truncate(3);
    let seasonal = with(|d| d.seasonal.clone());
    for m in seasonal.iter().filter(|m| !m.s("banner").is_empty()) {
        if picks.len() >= 5 {
            break;
        }
        let id = m.i("id").unwrap_or(0);
        let on_list = entry_of(id).is_some_and(|e| e.s("status") != "PLANNING");
        if !on_list && !picks.iter().any(|p| p.i("id") == Some(id)) {
            picks.push(m.clone());
        }
    }
    let featured: Vec<Show> = picks
        .iter()
        .map(|m| {
            let mut s = show_of(m, Ctx::Feature);
            if s.next_n == 0 {
                // one of the season's: say where it stands
                let rank = seasonal.iter().position(|x| x.i("id") == m.i("id"));
                if let Some(r) = rank {
                    s.kicker = ss(format!("#{} this season", r + 1));
                }
            }
            s
        })
        .collect();
    let same = {
        let old = an.get_featured();
        old.row_count() == featured.len() && featured.iter().enumerate().all(|(i, f)| old.row_data(i).is_some_and(|o| o.id == f.id))
    };
    if !same {
        an.set_feature_at(0);
    }
    an.set_featured(shows(featured));

    let top: Vec<Show> = seasonal.iter().take(10).map(|m| show_of(m, Ctx::Poster)).collect();
    an.set_top_season(shows(top));
    build_trending();
    build_genre_rows();
    build_sequels();
}

fn first_sentences(text: &str, max: usize) -> String {
    let p = text.split("\n\n").next().unwrap_or("").trim();
    if p.chars().count() <= max {
        return p.to_string();
    }
    let cut: String = p.chars().take(max).collect();
    match cut.rfind(". ") {
        Some(i) if i > max / 3 => cut[..=i].to_string(),
        _ => format!("{}…", cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut)),
    }
}

fn build_side() {
    let entries = with(|d| d.entries.clone());
    let now = fmt::now();
    let mut rows: Vec<(i64, i64, Value)> = entries
        .into_iter()
        .filter(|e| mine(e.s("status")))
        .map(|e| {
            let w = shape::watch(e.at("media"), e.s("status"), e.i("progress").unwrap_or(0), &local_progress, now);
            // ready ones first, then by the next airing
            let key = if w.left > 0 { 0 } else if w.airing_at > 0 { w.airing_at } else { i64::MAX };
            (key, -e.i("updated_at").unwrap_or(0), e)
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    a().set_side(shows(rows.iter().map(|r| show_of(r.2.at("media"), Ctx::Side)).collect()));
}

// ── the week ────────────────────────────────────────────────────────────────

fn load_week() {
    if a().get_week_loading() {
        return;
    }
    a().set_week_loading(true);
    let start = fmt::day_start(0);
    let end = start + 7 * 86400;
    pool::bg(
        move || api().get(&format!("/anime/schedule{}", query(&[("start", &start.to_string()), ("end", &end.to_string())]))),
        |res| {
            let an = a();
            an.set_week_loading(false);
            match res {
                Ok(v) => {
                    with(|d| {
                        d.week = v.list("items").to_vec();
                        d.week_loaded = true;
                        for it in &d.week {
                            let m = it.at("media");
                            if let Some(id) = m.i("id") {
                                d.known.entry(id).or_insert_with(|| m.clone());
                            }
                        }
                    });
                    an.set_week_error("".into());
                }
                Err(e) => an.set_week_error(e.into()),
            }
            build_week();
            build_home();
        },
    );
}

fn is_today(t: i64) -> bool {
    let start = fmt::day_start(0);
    t >= start && t < start + 86400
}

fn is_mine_airing(it: &Value) -> bool {
    let id = it.at("media").i("id").unwrap_or(0);
    entry_of(id).is_some_and(|e| matches!(e.s("status"), "CURRENT" | "REPEATING" | "PLANNING"))
}

/// The parts a day is laid out in, each from the hour it starts until the next:
/// six hours apiece, so a part is the same width on the day's line.
const PARTS: [(&str, &str, u32); 4] = [("night", "Night", 0), ("morning", "Morning", 6), ("afternoon", "Afternoon", 12), ("evening", "Evening", 18)];

fn part_index(hour: u32) -> usize {
    PARTS.iter().rposition(|p| hour >= p.2).unwrap_or(0)
}

fn part_hours(i: usize) -> String {
    let from = PARTS[i].2;
    let to = PARTS.get(i + 1).map(|p| p.2).unwrap_or(24);
    format!("{from:02}:00 – {to:02}:00")
}

/// How far through its local day a moment is, 0 at midnight.
fn day_fraction(t: i64) -> f32 {
    Local.timestamp_opt(t, 0).single().map(|d| (d.hour() * 3600 + d.minute() * 60 + d.second()) as f32 / 86400.0).unwrap_or(0.0)
}

fn hour_of(t: i64) -> u32 {
    Local.timestamp_opt(t, 0).single().map(|d| d.hour()).unwrap_or(0)
}

/// The next seven days, each with its airings in order and by part of the day.
fn days(only_mine: bool) -> Vec<AirDay> {
    let items = with(|d| d.week.clone());
    let now = fmt::now();
    let start = fmt::day_start(0);
    let mut out = Vec::new();
    for i in 0..7 {
        let from = start + i * 86400;
        // a day is from one local midnight to the next (DST moves it an hour)
        let to = fmt::day_start(-(i + 1)).max(from + 3600);
        let mut rows: Vec<(i64, Airing)> = Vec::new();
        let mut mine_n = 0;
        for it in &items {
            let t = it.i("airing_at").unwrap_or(0);
            if t < from || t >= to {
                continue;
            }
            let m = it.at("media");
            let id = m.i("id").unwrap_or(0);
            let entry = entry_of(id);
            let status = entry.as_ref().map(|e| e.s("status").to_string()).unwrap_or_default();
            let is_mine = matches!(status.as_str(), "CURRENT" | "REPEATING" | "PLANNING");
            if is_mine {
                mine_n += 1;
            }
            if only_mine && !is_mine {
                continue;
            }
            let cover = if m.s("cover").is_empty() { m.s("cover_xl") } else { m.s("cover") }.to_string();
            rows.push((
                t,
                Airing {
                    show: id as i32,
                    title: m.s("title").into(),
                    cover: images::get(&cover, Size::Thumb),
                    cover_url: cover.into(),
                    time: fmt::clock_at(t).into(),
                    episode: it.i("episode").unwrap_or(0) as i32,
                    total: m.i("episodes").unwrap_or(0) as i32,
                    mine: is_mine,
                    out: t <= now,
                    shelf: shape::shelf_name(&status).into(),
                    at: day_fraction(t),
                    left: if t > now && t - now < 86400 && i == 0 { fmt::until(t).into() } else { SharedString::new() },
                },
            ));
        }
        rows.sort_by_key(|r| r.0);
        let today = i == 0;
        let now_part = part_index(hour_of(now));
        let parts: Vec<DayPart> = PARTS
            .iter()
            .enumerate()
            .map(|(p, (key, label, _))| {
                let mine: Vec<&(i64, Airing)> = rows.iter().filter(|r| part_index(hour_of(r.0)) == p).collect();
                let is_now = today && p == now_part;
                DayPart {
                    key: ss(*key),
                    label: ss(*label),
                    hours: ss(part_hours(p)),
                    mine: mine.iter().filter(|r| r.1.mine).count() as i32,
                    now: is_now,
                    now_at: if is_now { mine.iter().filter(|r| r.0 <= now).count() as i32 } else { -1 },
                    now_time: if is_now { ss(fmt::clock_at(now)) } else { SharedString::new() },
                    items: airings(mine.into_iter().map(|r| r.1.clone()).collect()),
                }
            })
            .collect();
        let dt = Local.timestamp_opt(from + 3600, 0).single();
        let label = match i {
            0 => "Today".to_string(),
            1 => "Tomorrow".to_string(),
            _ => dt.map(|d| d.format("%A").to_string()).unwrap_or_default(),
        };
        out.push(AirDay {
            label: label.into(),
            date: dt.map(|d| d.format("%-d %B").to_string()).unwrap_or_default().into(),
            short: if today { ss("Today") } else { dt.map(|d| d.format("%a").to_string()).unwrap_or_default().into() },
            short_date: dt.map(|d| d.format("%-d %b").to_string()).unwrap_or_default().into(),
            today,
            mine: mine_n,
            items: airings(rows.into_iter().map(|r| r.1).collect()),
            parts: ModelRc::new(VecModel::from(parts)),
            now: if today { day_fraction(now) } else { -1.0 },
        });
    }
    out
}

fn build_week() {
    let an = a();
    let only = with(|d| d.week_mine);
    let all = with(|d| d.week.len());
    let yours = with(|d| d.week.clone()).iter().filter(|it| is_mine_airing(it)).count();
    an.set_week_all(all as i32);
    an.set_week_yours(yours as i32);
    an.set_week_mine(only);
    let loaded = with(|d| d.week_loaded);
    let week = if loaded { days(only) } else { Vec::new() };
    // the next of yours still to come, and the day it's on
    let mut next = Airing::default();
    let (mut next_on, mut next_day) = (0, String::new());
    'find: for (i, d) in week.iter().enumerate() {
        for a in d.items.iter() {
            if a.mine && !a.out {
                next = a;
                next_on = i as i32;
                next_day = match i {
                    0 => "today".into(),
                    1 => "tomorrow".into(),
                    _ => d.label.to_string(),
                };
                break 'find;
            }
        }
    }
    an.set_week_next(next);
    an.set_week_next_on(next_on);
    an.set_week_next_day(next_day.into());
    an.set_week(ModelRc::new(VecModel::from(week)));
}

/// Another minute: what's out and where now is move on.
pub fn minute() {
    if nav::current() == "anime-week" && with(|d| d.week_loaded) {
        build_week();
    }
}

/// A day sideways in the week (h and l).
pub fn step_week_day(by: i32) {
    let an = a();
    let n = an.get_week().row_count() as i32;
    if n > 0 {
        an.set_week_day((an.get_week_day() + by).clamp(0, n - 1));
    }
}

// ── the season ──────────────────────────────────────────────────────────────

fn load_season() {
    let (s, y) = with(|d| {
        d.season_token += 1;
        d.season.clone()
    });
    let token = with(|d| d.season_token);
    let an = a();
    an.set_season_loading(true);
    an.set_season_error("".into());
    an.set_season_label(format!("{} {y}", shape::season_word(&s)).into());
    an.set_season_now(with(|d| d.season == d.season_now));
    with(|d| {
        d.season_items.clear();
        d.season_left.clear();
    });
    build_season();
    let q = query(&[("season", &s), ("year", &y.to_string())]);
    pool::bg(
        move || api().get(&format!("/anime/season{q}")),
        move |res| {
            if with(|d| d.season_token) != token {
                return;
            }
            let an = a();
            an.set_season_loading(false);
            match res {
                Ok(v) => with(|d| {
                    d.season_items = v.list("items").to_vec();
                    d.season_left = v.list("leftovers").to_vec();
                    for m in d.season_items.iter().chain(d.season_left.iter()) {
                        if let Some(id) = m.i("id") {
                            d.known.entry(id).or_insert_with(|| m.clone());
                        }
                    }
                }),
                Err(e) => an.set_season_error(e.into()),
            }
            build_season();
        },
    );
}

fn season_rows(items: &[Value], format: &str, sort: &str) -> Vec<Show> {
    let mut rows: Vec<&Value> = items
        .iter()
        .filter(|m| match format {
            "TV" => m.s("format") == "TV",
            "MOVIE" => m.s("format") == "MOVIE",
            "ONA" => matches!(m.s("format"), "ONA" | "OVA" | "SPECIAL"),
            "SHORT" => matches!(m.s("format"), "TV_SHORT" | "MUSIC"),
            _ => true,
        })
        .collect();
    match sort {
        "score" => rows.sort_by_key(|m| -m.i("score").unwrap_or(0)),
        "start" => rows.sort_by(|a, b| {
            let k = |m: &Value| if m.s("start_date").is_empty() { "9999".to_string() } else { m.s("start_date").to_string() };
            k(a).cmp(&k(b))
        }),
        _ => rows.sort_by_key(|m| -m.i("popularity").unwrap_or(0)),
    }
    rows.into_iter().map(|m| show_of(m, Ctx::Season)).collect()
}

fn build_season() {
    let (items, left, format, sort) = with(|d| (d.season_items.clone(), d.season_left.clone(), d.season_format.clone(), d.season_sort.clone()));
    let an = a();
    an.set_season_format(format.clone().into());
    an.set_season_sort(sort.clone().into());
    an.set_season(shows(season_rows(&items, &format, &sort)));
    an.set_leftovers(shows(season_rows(&left, &format, &sort)));
}

// ── your list ───────────────────────────────────────────────────────────────

fn build_list() {
    let (entries, shelf, sort, view, filter, picked) =
        with(|d| (d.entries.clone(), d.shelf.clone(), d.list_sort.clone(), d.list_view.clone(), d.list_filter.clone(), d.list_genres.clone()));
    let an = a();
    an.set_shelf(shelf.clone().into());
    an.set_list_sort(sort.clone().into());
    an.set_list_view(view.clone().into());
    let counts = |s: &str| entries.iter().filter(|e| e.s("status") == s).count();
    let shelves: Vec<Choice> = shape::SHELVES
        .iter()
        .filter(|(k, _)| counts(k) > 0 || *k == "CURRENT" || *k == "PLANNING" || *k == "COMPLETED")
        .map(|(k, label)| Choice { key: ss(k), label: ss(label), note: ss(counts(k).to_string()), ..Default::default() })
        .collect();
    an.set_shelves(ModelRc::new(VecModel::from(if entries.is_empty() { Vec::new() } else { shelves })));
    let on_shelf: Vec<&Value> = entries.iter().filter(|e| e.s("status") == shelf).collect();
    // the genres the shelf's titles have, and how many each would leave
    let titles: Vec<&Value> = on_shelf.iter().map(|e| e.at("media")).collect();
    let genres: Vec<Pick> = shape::genre_counts(&titles, &filter, &picked)
        .into_iter()
        .map(|(g, n, on)| Pick { key: ss(&g), label: ss(&g), note: ss(n.to_string()), on, ..Default::default() })
        .collect();
    an.set_list_genres(ModelRc::new(VecModel::from(genres)));
    an.set_list_genre_words(ss(shape::genre_words(&picked)));
    let mut rows: Vec<&Value> = on_shelf.iter().copied().filter(|e| shape::passes(e.at("media"), &filter, &picked)).collect();
    // narrowed: how many are left here, and which other shelves have some
    let narrowed = !filter.trim().is_empty() || !picked.is_empty();
    an.set_list_narrowed(narrowed);
    an.set_list_count(ss(format!("{} of {} on {}", rows.len(), on_shelf.len(), shape::shelf_name(&shelf))));
    let elsewhere: Vec<Choice> = if narrowed {
        shape::SHELVES
            .iter()
            .filter(|(k, _)| *k != shelf)
            .filter_map(|(k, label)| {
                let n = entries.iter().filter(|e| e.s("status") == *k && shape::passes(e.at("media"), &filter, &picked)).count();
                (n > 0).then(|| Choice { key: ss(k), label: ss(label), note: ss(n.to_string()), ..Default::default() })
            })
            .collect()
    } else {
        Vec::new()
    };
    an.set_list_elsewhere(ModelRc::new(VecModel::from(elsewhere)));
    match sort.as_str() {
        "title" => rows.sort_by_key(|e| e.at("media").s("title").to_lowercase()),
        "score" => rows.sort_by(|a, b| b.f("score_100").unwrap_or(0.0).total_cmp(&a.f("score_100").unwrap_or(0.0))),
        "year" => rows.sort_by(|a, b| b.at("media").s("start_date").cmp(a.at("media").s("start_date"))),
        _ => rows.sort_by_key(|e| -e.i("updated_at").unwrap_or(0)),
    }
    let ctx = if view == "rows" { Ctx::Row } else { Ctx::Plan };
    let items: Vec<Show> = rows
        .iter()
        .map(|e| {
            let mut s = show_of(e.at("media"), ctx);
            if ctx == Ctx::Plan {
                // under a cover on your shelf: how far, or your score
                s.line = match shelf.as_str() {
                    "COMPLETED" => {
                        if s.score.is_empty() { s.kicker.clone() } else { ss(format!("{} · scored {}", s.kicker, s.score)) }
                    }
                    "PLANNING" => s.line.clone(),
                    _ => ss(format!("{} of {}", s.watched, if s.total > 0 { s.total.to_string() } else { format!("{}+", s.aired) })),
                };
            }
            s
        })
        .collect();
    an.set_shelf_items(shows(items));
    build_ledger(&entries);
}

/// All told: how much you've watched, and how you score.
fn build_ledger(entries: &[Value]) {
    let an = a();
    if entries.is_empty() {
        an.set_ledger(ModelRc::default());
        an.set_scores(ModelRc::default());
        return;
    }
    let completed = entries.iter().filter(|e| e.s("status") == "COMPLETED").count();
    let episodes: i64 = entries.iter().map(|e| e.i("progress").unwrap_or(0) * (1 + e.i("repeat").unwrap_or(0))).sum();
    let minutes: i64 = entries
        .iter()
        .map(|e| e.i("progress").unwrap_or(0) * (1 + e.i("repeat").unwrap_or(0)) * e.at("media").i("duration").filter(|d| *d > 0).unwrap_or(24))
        .sum();
    let scored: Vec<f64> = entries.iter().filter_map(|e| e.f("score_100")).filter(|s| *s > 0.0).collect();
    let mean = if scored.is_empty() { 0.0 } else { scored.iter().sum::<f64>() / scored.len() as f64 };
    let mut stats = vec![
        Stat { value: ss(fmt::grouped(completed as i64)), label: ss("titles finished") },
        Stat { value: ss(fmt::grouped(episodes)), label: ss("episodes seen") },
        Stat { value: ss(format!("{:.0}", minutes as f64 / 1440.0)), label: ss("days of it") },
    ];
    if mean > 0.0 {
        stats.push(Stat { value: ss(format!("{mean:.0}")), label: ss("your average score") });
    }
    an.set_ledger(ModelRc::new(VecModel::from(stats)));
    let mut buckets = [0i32; 10];
    for s in &scored {
        let b = ((s / 10.0).round() as usize).clamp(1, 10) - 1;
        buckets[b] += 1;
    }
    let most = *buckets.iter().max().unwrap_or(&0);
    let rows: Vec<WeekDay> = buckets
        .iter()
        .enumerate()
        .map(|(i, n)| WeekDay {
            label: ss((i + 1).to_string()),
            count: *n,
            share: if most > 0 { *n as f32 / most as f32 } else { 0.0 },
            today: *n == most && most > 0,
        })
        .collect();
    an.set_scores(ModelRc::new(VecModel::from(if scored.is_empty() { Vec::new() } else { rows })));
    an.set_scores_note(ss(if scored.is_empty() { String::new() } else { format!("{} scored, out of 10", scored.len()) }));
}

// ── what comes next after what you finished ─────────────────────────────────

fn load_sequels() {
    if with(|d| std::mem::replace(&mut d.sequels_asked, true)) {
        return;
    }
    a().set_sequels_loading(true);
    pool::bg(|| api().get("/anime/sequels"), |res| {
        a().set_sequels_loading(false);
        if let Ok(v) = res {
            with(|d| {
                d.sequels = v.list("out_now").to_vec();
                for r in &d.sequels {
                    let m = r.at("media");
                    if let Some(id) = m.i("id") {
                        d.known.entry(id).or_insert_with(|| m.clone());
                    }
                }
            });
        } else {
            with(|d| d.sequels_asked = false);
        }
        build_sequels();
    });
}

fn build_sequels() {
    let rows = with(|d| d.sequels.clone());
    let items: Vec<Show> = rows
        .iter()
        .filter(|r| entry_of(r.at("media").i("id").unwrap_or(0)).is_none())
        .take(12)
        .map(|r| {
            let mut s = show_of(r.at("media"), Ctx::Poster);
            let after = r.list("after").first().map(|x| x.s("title").to_string()).unwrap_or_default();
            let kind = if r.s("kind") == "sequel" { "Sequel" } else { "Side story" };
            s.line = ss(if after.is_empty() { kind.to_string() } else { format!("{kind} to {after}") });
            s
        })
        .collect();
    a().set_sequels(shows(items));
}

// ── search and genres ───────────────────────────────────────────────────────

fn load_trending() {
    if with(|d| std::mem::replace(&mut d.trending_asked, true)) {
        return;
    }
    pool::bg(|| api().get("/anime/browse?kind=trending"), |res| {
        match res {
            Ok(v) => {
                let items = v.list("items").to_vec();
                with(|d| {
                    remember_all(d, &items);
                    d.trending = items;
                });
            }
            Err(_) => with(|d| d.trending_asked = false),
        }
        build_trending();
    });
}

fn build_trending() {
    let items = with(|d| d.trending.clone());
    a().set_trending(shows(items.iter().map(|m| show_of(m, Ctx::Poster)).collect()));
}

fn remember_all(d: &mut Data, items: &[Value]) {
    for m in items {
        if let Some(id) = m.i("id") {
            d.known.entry(id).or_insert_with(|| m.clone());
        }
    }
}

/// This season's most popular, for home's big picture and its top ten.
fn load_seasonal() {
    if with(|d| std::mem::replace(&mut d.seasonal_asked, true)) {
        return;
    }
    pool::bg(|| api().get("/anime/browse?kind=seasonal"), |res| {
        match res {
            Ok(v) => {
                let items: Vec<Value> = v.list("items").iter().filter(|m| !m.b("adult")).cloned().collect();
                with(|d| {
                    remember_all(d, &items);
                    d.seasonal = items;
                });
            }
            Err(_) => with(|d| d.seasonal_asked = false),
        }
        build_home();
    });
}

/// The kinds you watch most, weighed by how you score them: "Drama", "Action".
fn favourite_genres(entries: &[Value]) -> Vec<String> {
    let mut weight: HashMap<String, f64> = HashMap::new();
    for e in entries.iter().filter(|e| matches!(e.s("status"), "COMPLETED" | "CURRENT" | "REPEATING")) {
        let w = 1.0 + e.f("score_100").unwrap_or(0.0).max(0.0) / 100.0;
        for g in e.at("media").list("genres").iter().filter_map(Value::as_str) {
            *weight.entry(g.to_string()).or_default() += w;
        }
    }
    let mut out: Vec<(String, f64)> = weight.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    out.into_iter().take(2).map(|x| x.0).collect()
}

/// A row for each of your two favourite kinds: the popular ones you haven't got.
fn load_genre_rows() {
    let Some(genres) = with(|d| (d.connected && d.entries.len() >= 5).then(|| favourite_genres(&d.entries))) else {
        return;
    };
    let key = genres.join(",");
    if key.is_empty() || with(|d| d.genres_for == key) {
        return;
    }
    with(|d| {
        d.genres_for = key.clone();
        d.genre_rows = genres.iter().map(|g| (g.clone(), Vec::new())).collect();
    });
    for g in genres {
        let path = format!("/anime/discover{}", query(&[("genres", &g), ("sort", "popular"), ("on_list", "0")]));
        let want = key.clone();
        pool::bg(
            move || api().get(&path),
            move |res| {
                if with(|d| d.genres_for != want) {
                    return;
                }
                match res {
                    Ok(v) => {
                        let items = v.list("items").to_vec();
                        with(|d| {
                            remember_all(d, &items);
                            if let Some(row) = d.genre_rows.iter_mut().find(|r| r.0 == g) {
                                row.1 = items;
                            }
                        });
                    }
                    // another time: the next list read asks again
                    Err(_) => with(|d| d.genres_for.clear()),
                }
                build_genre_rows();
            },
        );
    }
}

fn build_genre_rows() {
    let rows = with(|d| d.genre_rows.clone());
    let out: Vec<ShowRow> = rows
        .iter()
        .filter_map(|(g, items)| {
            // what went on your list since stays off the row
            let items: Vec<Show> = items.iter().filter(|m| entry_of(m.i("id").unwrap_or(0)).is_none()).take(20).map(|m| show_of(m, Ctx::Poster)).collect();
            (items.len() >= 4).then(|| ShowRow { key: ss(g), title: ss(g), note: ss("Popular, and not on your list yet"), items: shows(items) })
        })
        .collect();
    a().set_genre_rows(ModelRc::new(VecModel::from(out)));
}

// ── changing your list ──────────────────────────────────────────────────────

/// Put a change on your list now, and on AniList; undo it here if AniList says no.
fn save(id: i64, change: Value, done_words: Option<String>) {
    if !with(|d| d.connected && d.list_loaded) {
        toast::bad("Link AniList in the settings first.");
        return;
    }
    let before = entry_of(id);
    apply_local(id, &change);
    title::busy(id, true);
    let mut body = change.clone();
    body["media_id"] = json!(id);
    pool::bg(
        move || api().post("/anime/list", &body),
        move |res| {
            title::busy(id, false);
            match res {
                Ok(stored) => {
                    // AniList's word is the last one (it completes a title by itself)
                    let mut echo = json!({});
                    for k in ["status", "progress", "score", "updated_at", "started_at", "completed_at", "repeat"] {
                        if let Some(v) = stored.get(k).filter(|v| !v.is_null()) {
                            echo[k] = v.clone();
                        }
                    }
                    if let Some(eid) = stored.i("id") {
                        echo["entry_id"] = json!(eid);
                    }
                    apply_local(id, &echo);
                    if let Some(w) = done_words {
                        toast::say(&w);
                    }
                }
                Err(e) => {
                    restore(id, before);
                    toast::bad(&e);
                }
            }
        },
    );
}

fn apply_local(id: i64, change: &Value) {
    let known = media_of(id);
    with(|d| {
        let pos = d.entries.iter().position(|e| e.at("media").i("id") == Some(id));
        let entry = match pos {
            Some(i) => &mut d.entries[i],
            None => {
                let Some(m) = known else { return };
                d.entries.push(json!({ "status": "PLANNING", "progress": 0, "score": 0, "created_at": fmt::now(), "media": m }));
                d.entries.last_mut().unwrap()
            }
        };
        if let Some(o) = change.as_object() {
            for (k, v) in o {
                entry[k] = v.clone();
            }
        }
        if change.get("score").is_some() {
            let fmt_ = d.viewer.s("score_format").to_string();
            let s = change.f("score").unwrap_or(0.0);
            entry["score_100"] = json!(if fmt_ == "POINT_100" { s } else if fmt_ == "POINT_5" { s * 20.0 } else if fmt_ == "POINT_3" { s * 33.3 } else { s * 10.0 });
        }
        entry["updated_at"] = json!(fmt::now());
    });
    changed();
}

fn restore(id: i64, before: Option<Value>) {
    with(|d| {
        d.entries.retain(|e| e.at("media").i("id") != Some(id));
        if let Some(b) = before {
            d.entries.push(b);
        }
    });
    changed();
}

/// Your list changed here: every page that shows it.
fn changed() {
    build_home();
    build_side();
    build_list();
    build_week();
    build_season();
    title::list_changed();
    watching::episodes_changed();
}

pub fn set_status(id: i64, status: &str) {
    let mut change = json!({ "status": status });
    let entry = entry_of(id);
    let words = match status {
        "PLANNING" => "On your plan",
        "CURRENT" => "On Watching",
        "COMPLETED" => "Finished",
        "PAUSED" => "Paused",
        "DROPPED" => "Dropped",
        "REPEATING" => "Watching again",
        _ => "",
    };
    // finishing marks every episode seen; watching again starts from nothing
    if status == "COMPLETED" {
        if let Some(total) = media_of(id).and_then(|m| m.i("episodes")).filter(|n| *n > 0) {
            change["progress"] = json!(total);
        }
    }
    if status == "REPEATING" && entry.as_ref().is_some_and(|e| e.s("status") == "COMPLETED") {
        change["progress"] = json!(0);
    }
    save(id, change, Some(words.into()));
}

fn bump(id: i64, by: i64) {
    let Some(e) = entry_of(id) else {
        if by > 0 {
            save(id, json!({ "status": "CURRENT", "progress": 1 }), Some("Episode 1 seen".into()));
        }
        return;
    };
    let now = e.i("progress").unwrap_or(0);
    let total = e.at("media").i("episodes").unwrap_or(0);
    let next = (now + by).max(0);
    if total > 0 && next > total {
        return;
    }
    let mut change = json!({ "progress": next });
    if e.s("status") == "PLANNING" && next > 0 {
        change["status"] = json!("CURRENT");
    }
    let words = if by > 0 { format!("Episode {next} seen") } else { format!("Back to episode {}", next + 1) };
    save(id, change, Some(words));
}

pub fn set_score(id: i64, marks: i32) {
    let format = score_format();
    let now = entry_of(id).map(|e| shape::score_lit(&format, e.f("score").unwrap_or(0.0))).unwrap_or(0);
    // the mark you'd lit already takes the score off
    let score = if marks == now { 0.0 } else { shape::score_of(&format, marks) };
    save(id, json!({ "score": score }), None);
}

pub fn remove(id: i64) {
    let Some(e) = entry_of(id) else { return };
    let title = e.at("media").s("title").to_string();
    let eid = e.i("entry_id").unwrap_or(0);
    toast::offer(&format!("Remove {title} from your list?"), "Remove", move || {
        let before = entry_of(id);
        with(|d| d.entries.retain(|e| e.at("media").i("id") != Some(id)));
        changed();
        pool::bg(
            move || api().delete(&format!("/anime/list/{eid}")),
            move |res| match res {
                Ok(_) => toast::say("Removed from your list"),
                Err(err) => {
                    restore(id, before);
                    toast::bad(&err);
                }
            },
        );
    });
}

// ── playing ─────────────────────────────────────────────────────────────────

fn audio_for(id: i64) -> String {
    with(|d| d.audio.get(&id).cloned()).unwrap_or_else(|| {
        let pref = store::settings().s("anime_sub_pref").to_string();
        if pref == "dub" { pref } else { "sub".into() }
    })
}

pub fn set_audio(id: i64, audio: &str) {
    with(|d| d.audio.insert(id, audio.to_string()));
}

/// A title's episodes, from the source (asked once; the first time is slow).
fn with_episodes(id: i64, then: impl FnOnce(&[Ep]) + 'static) {
    if let Some(eps) = with(|d| d.episodes.get(&id).cloned()) {
        then(&eps);
        return;
    }
    with(|d| d.eps_waiting.insert(id));
    title::episodes_loading(id, true);
    pool::bg(
        move || api().get(&format!("/anime/episodes/{id}")),
        move |res| {
            with(|d| d.eps_waiting.remove(&id));
            title::episodes_loading(id, false);
            let src = match res {
                Ok(v) => v.list("episodes").to_vec(),
                Err(e) => {
                    title::episodes_failed(id, &e);
                    Vec::new()
                }
            };
            let media = media_of(id).unwrap_or_else(|| json!({ "id": id }));
            let eps = shape::episode_list(&media, &src);
            with(|d| d.episodes.insert(id, eps.clone()));
            title::episodes_arrived(id);
            watching::episodes_changed();
            then(&eps);
        },
    );
}

pub fn episodes_of(id: i64) -> Option<Vec<Ep>> {
    with(|d| d.episodes.get(&id).cloned())
}

/// The source is asked again for a title whose list doesn't have this episode.
fn forget_episodes_without(id: i64, n: i64) {
    with(|d| {
        if d.episodes.get(&id).is_some_and(|eps| !eps.iter().any(|e| e.number == n && !e.key.is_empty())) {
            d.episodes.remove(&id);
        }
    });
}

/// What you're watching, the latest first.
fn watching_now(most: usize) -> Vec<Value> {
    with(|d| {
        let mut all: Vec<&Value> = d.entries.iter().filter(|e| matches!(e.s("status"), "CURRENT" | "REPEATING")).collect();
        all.sort_by_key(|e| std::cmp::Reverse(e.i("updated_at").unwrap_or(0)));
        all.into_iter().take(most).map(|e| e.at("media").clone()).collect()
    })
}

pub fn ask_episodes(id: i64) {
    if with(|d| d.episodes.contains_key(&id) || d.eps_waiting.contains(&id)) {
        return;
    }
    with_episodes(id, |_| {});
}

/// The player item for episode `n` of a title, if a source has it.
fn item_for(id: i64, n: i64) -> Option<Value> {
    let media = media_of(id)?;
    let eps = with(|d| d.episodes.get(&id).cloned())?;
    let e = eps.iter().find(|e| e.number == n && !e.key.is_empty())?;
    Some(shape::episode_item(&media, e, &audio_for(id)))
}

pub fn play_episode(id: i64, n: i64) {
    let known = with(|d| d.episodes.contains_key(&id));
    if !known {
        let name = media_of(id).map(|m| m.s("title").to_string()).unwrap_or_default();
        toast::say(&format!("Finding episode {n} of {name}. The first time takes a while."));
    }
    with_episodes(id, move |_| match item_for(id, n) {
        Some(item) => {
            crate::player::play(item, None);
        }
        None => {
            let name = media_of(id).map(|m| m.s("title").to_string()).unwrap_or_default();
            toast::bad(&format!("No source has episode {n} of {name} yet."));
        }
    });
}

fn play_next(id: i64) {
    let Some(m) = media_of(id) else { return };
    let (_, w, _) = watch_of(&m);
    if w.next_n > 0 {
        play_episode(id, w.next_n);
    } else {
        nav::go(&format!("title:{id}"));
    }
}

/// The episode after `item`, if it has aired and a source has it (for the
/// player's queue; no network).
pub fn following(item: &Value) -> Option<Value> {
    let x = item.at("extra");
    let id = x.i("anilist_id")?;
    let n = x.i("episode")?;
    let eps = episodes_of(id)?;
    let media = media_of(id)?;
    let (_, w, _) = watch_of(&media);
    let next = eps.iter().find(|e| e.number == n + 1 && !e.key.is_empty())?;
    if next.number > w.aired.max(n + 1) && w.aired > 0 {
        return None;
    }
    Some(shape::episode_item(&media, next, &audio_for(id)))
}

/// You've seen enough of an episode for AniList to count it (the backend marks
/// it there at 80 %): move your place on here at once.
pub fn seen_enough(item: &Value) {
    let x = item.at("extra");
    let (Some(id), Some(n)) = (x.i("anilist_id"), x.i("episode")) else { return };
    let Some(e) = entry_of(id) else { return };
    if n <= e.i("progress").unwrap_or(0) {
        return;
    }
    // as the backend marks it on AniList (anilist.mark_episode_watched)
    let total = e.at("media").i("episodes").unwrap_or(0);
    let status = if total > 0 && n >= total { "COMPLETED" } else { "CURRENT" };
    apply_local(id, &json!({ "progress": n, "status": status }));
}

/// A title's media, for the player's strip (its cover and name).
pub fn media(id: i64) -> Option<Value> {
    media_of(id)
}

pub fn audio_of(id: i64) -> String {
    audio_for(id)
}

pub fn saved_changed(id: &str) {
    if let Some(n) = id.strip_prefix("anime:").and_then(|x| x.parse::<i64>().ok()) {
        title::saved_changed(n);
    }
    people::saved_changed(id);
    studio::saved_changed(id);
}

/// A forum thread, read in the Social tab (from Saved).
pub fn open_thread(id: i64) {
    nav::go("anime-social");
    social::open_thread(id);
}

/// A post, in the Social tab's reader.
pub fn open_activity(id: i64) {
    nav::go("anime-social");
    social::open_activity(id);
}

/// Your AniList list, as it's held here (for the pages that compare with it).
pub(crate) fn entries() -> Vec<Value> {
    with(|d| d.entries.clone())
}

/// A setting of your account changed on your profile page: what this room
/// shows that follows it is read again (scores convert to the new format,
/// titles and names come in the new language).
pub(super) fn settings_changed(field: &str, value: Value) {
    with(|d| {
        if d.viewer.is_object() {
            d.viewer[field] = value;
        }
    });
    if matches!(field, "score_format" | "title_language" | "staff_name_language") {
        refresh();
    }
}

pub(crate) fn viewer() -> Value {
    with(|d| d.viewer.clone())
}

pub fn entry(id: i64) -> Option<Value> {
    entry_of(id)
}


pub fn connected() -> bool {
    with(|d| d.connected)
}

pub fn remember_media(m: &Value) {
    if let Some(id) = m.i("id") {
        with(|d| {
            d.details.insert(id, m.clone());
            d.known.insert(id, m.clone());
        });
    }
}


/// A title went in or out of your AniList favourites: the copy kept here says so.
pub fn favourite_changed(id: i64, on: bool, count: i64) {
    with(|d| {
        for m in [d.details.get_mut(&id), d.known.get_mut(&id)].into_iter().flatten() {
            m["is_favourite"] = json!(on);
            if count > 0 {
                m["favourites"] = json!(count);
            }
        }
    });
}

pub fn detail_of(id: i64) -> Option<Value> {
    with(|d| d.details.get(&id).cloned())
}

pub fn show_for(m: &Value, poster: bool) -> Show {
    show_of(m, if poster { Ctx::Poster } else { Ctx::Feature })
}

pub fn watch_for(m: &Value) -> (String, Watch, Value) {
    watch_of(m)
}

pub fn score_fmt() -> String {
    score_format()
}

pub fn date(d: &str) -> String {
    date_words(d)
}

pub fn ago_words(t: i64) -> String {
    fmt::ago(t)
}

pub fn short_when(t: i64) -> String {
    short_day(t)
}

pub(crate) fn bump_from_title(id: i64, by: i64) {
    bump(id, by);
}

/// A title seen in passing (a relation, a recommendation), for a quick page.
pub(crate) fn remember_known(m: &Value) {
    if let Some(id) = m.i("id") {
        with(|d| {
            d.known.entry(id).or_insert_with(|| m.clone());
        });
    }
}

pub(crate) fn with_cast(rows: Vec<Cast>) -> ModelRc<Cast> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |c: &mut Cast, url, img| {
        let mut hit = false;
        if c.face_url == url {
            c.face = img.clone();
            hit = true;
        }
        if c.voice_face_url == url {
            c.voice_face = img.clone();
            hit = true;
        }
        hit
    });
    ModelRc::from(m)
}

/// The player started something else.
pub fn playing_changed() {
    title::playing_changed();
}

/// A forum thread kept in Saved, read in the Social tab.
pub fn open_saved(item: &Value) -> bool {
    let x = item.at("extra");
    let id = x.i("anilist_id").or_else(|| item.s("id").rsplit(':').next().and_then(|n| n.parse().ok()));
    match id.filter(|_| x.s("kind") == "thread") {
        Some(id) => open_thread(id),
        None => return false,
    }
    true
}

/// Back, while the Social tab's reader is over a title: the reader closes.
pub fn back() -> bool {
    let social = ui().global::<crate::Social>();
    let over = ui().global::<crate::Nav>().get_page() == "title" && social.get_from_title();
    if over {
        social.invoke_close_reader();
    }
    over
}

/// The room's keys.
pub fn key(text: &str) -> bool {
    use crate::keys::is;
    use slint::platform::Key;
    let page = ui().global::<crate::Nav>().get_page();
    // the week: a day sideways, and yours or everything
    if page == "anime-week" {
        let by = match text {
            "h" => -1,
            "l" => 1,
            t if is(t, Key::LeftArrow) => -1,
            t if is(t, Key::RightArrow) => 1,
            _ => 0,
        };
        if by != 0 {
            step_week_day(by);
            return true;
        }
        if text == "m" {
            let an = a();
            an.invoke_set_week_mine(!an.get_week_mine());
            return true;
        }
    }
    // someone's profile: h and l move between its parts
    if page == "user" && profile::key(text) {
        return true;
    }
    let an = a();
    match text {
        // on your list, / finds on the shelf; elsewhere in the room, on AniList
        "/" if page == "anime-list" => an.set_focus_list_find(an.get_focus_list_find() + 1),
        "/" => an.set_focus_search(an.get_focus_search() + 1),
        "1" => nav::go("anime"),
        "2" => nav::go("anime-week"),
        "3" => nav::go("anime-season"),
        "4" => nav::go("anime-list"),
        "5" => nav::go("anime-browse"),
        "6" => nav::go("anime-social"),
        "r" => an.invoke_refresh(),
        _ => return false,
    }
    true
}

/// What a phone is kept in step with. Your list is AniList's: both read it there.
pub static SHARED: crate::share::Shared = crate::share::Shared {
    kinds: &["anime.places"],
    all: |_| api().places("anime").map_err(|e| e.to_string()),
    take: |_, changes| api().take_places("anime", changes).map_err(|e| e.to_string()),
    taken: |_| {
        crate::share::places_taken();
        build_home();
    },
};

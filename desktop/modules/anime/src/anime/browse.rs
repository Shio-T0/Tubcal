//! Browse: all of AniList, narrowed by a column of drawers (genres, tags, kind,
//! when, airing, length, score, country, your list), each showing what's chosen
//! in it while it's shut. What's chosen is also written out over the results
//! as a line of words, each one pressed to take it off. With nothing chosen it
//! offers a few starting points. It also finds characters, people and studios,
//! and says whose birthday it is.
//!
//! Every change is one AniList request (the budget is 30 a minute), so the year
//! steppers wait for a pause before they ask.

use super::{Ctx, show_of, ss};
use crate::api::{Get, api, query};
use crate::images::{self, Size};
use crate::{Browse, Choice, Drawer, Face, Pick, Show, Studio, nav, pool, ui};
use chrono::Datelike;
use serde_json::Value;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Titles on fewer lists than this are left out unless you ask for them.
const OBSCURE: i64 = 1000;

const FORMATS: [(&str, &str); 7] = [
    ("TV", "TV"),
    ("TV_SHORT", "TV short"),
    ("MOVIE", "Film"),
    ("OVA", "OVA"),
    ("ONA", "Online"),
    ("SPECIAL", "Special"),
    ("MUSIC", "Music video"),
];
const STATUSES: [(&str, &str); 5] = [
    ("RELEASING", "Airing now"),
    ("FINISHED", "Finished"),
    ("NOT_YET_RELEASED", "Not out yet"),
    ("HIATUS", "On a break"),
    ("CANCELLED", "Cancelled"),
];
const SEASONS: [(&str, &str); 4] = [("WINTER", "Winter"), ("SPRING", "Spring"), ("SUMMER", "Summer"), ("FALL", "Autumn")];
const LENGTHS: [(&str, &str, i64, i64); 4] = [
    ("one", "One episode, or a film", 0, 1),
    ("short", "Up to 13 episodes", 2, 13),
    ("mid", "14 to 26 episodes", 14, 26),
    ("long", "27 or more", 27, 0),
];
const SCORES: [i64; 5] = [60, 70, 75, 80, 85];
const COUNTRIES: [(&str, &str); 4] = [("JP", "Japan"), ("CN", "China"), ("KR", "South Korea"), ("TW", "Taiwan")];
const SORTS: [(&str, &str); 8] = [
    ("popular", "Most popular"),
    ("trending", "Trending now"),
    ("score", "Highest scored"),
    ("favourites", "Most loved"),
    ("newest", "Newest first"),
    ("oldest", "Oldest first"),
    ("title", "By title"),
    ("match", "Closest to the tags"),
];
/// Tags worth suggesting before you type, if AniList has them.
const SUGGESTED_TAGS: [&str; 12] = [
    "Iyashikei",
    "Coming of Age",
    "Found Family",
    "Cute Girls Doing Cute Things",
    "Food",
    "Travel",
    "Time Manipulation",
    "Ensemble Cast",
    "Music",
    "Rural",
    "Episodic",
    "Female Protagonist",
];

#[derive(Default, Clone, PartialEq)]
struct Filters {
    query: String,
    genres: Vec<String>,
    tags: Vec<String>,
    formats: Vec<String>,
    statuses: Vec<String>,
    season: String,
    year_from: i32,
    year_to: i32,
    length: String,
    score: i64,
    country: String,
    on_list: String,
}

impl Filters {
    fn anything(&self) -> bool {
        *self != Filters::default()
    }
}

struct B {
    f: Filters,
    obscure_hidden: bool,
    sort: String,
    view: String,
    kind: String,
    drawer: String,
    tag_filter: String,
    page: i64,
    more: bool,
    items: Vec<Value>,
    token: u64,
    genres: Vec<String>,
    tags: Vec<(String, String)>, // name, category
    vocabulary_asked: bool,
    // characters, people, studios
    faces_q: String,
    birthdays: Value,
    birthdays_asked: bool,
    years_token: u64,
}

impl Default for B {
    fn default() -> Self {
        B {
            f: Filters::default(),
            obscure_hidden: true,
            sort: "popular".into(),
            view: "covers".into(),
            kind: "titles".into(),
            drawer: "genres".into(),
            tag_filter: String::new(),
            page: 1,
            more: false,
            items: Vec::new(),
            token: 0,
            genres: Vec::new(),
            tags: Vec::new(),
            vocabulary_asked: false,
            faces_q: String::new(),
            birthdays: Value::Null,
            birthdays_asked: false,
            years_token: 0,
        }
    }
}

thread_local! {
    static S: RefCell<B> = RefCell::new(B::default());
}

fn with<R>(f: impl FnOnce(&mut B) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn b() -> Browse<'static> {
    ui().global::<Browse>()
}

pub fn init() {
    let saved = crate::local::get("browse");
    with(|s| {
        if let Some(v) = saved.get("view").and_then(Value::as_str) {
            s.view = v.to_string();
        }
        if let Some(v) = saved.get("obscure_hidden").and_then(Value::as_bool) {
            s.obscure_hidden = v;
        }
    });
    let br = b();
    br.on_set_kind(|k| set_kind(&k));
    br.on_open_drawer(|d| {
        with(|s| s.drawer = if s.drawer == d.as_str() { String::new() } else { d.to_string() });
        build_column();
    });
    br.on_pick(|d, k| pick(&d, &k));
    br.on_set_tag_filter(|t| {
        with(|s| s.tag_filter = t.to_string());
        build_column();
    });
    br.on_step_year(|end, by| step_year(&end, by));
    br.on_set_hide_obscure(|on| {
        with(|s| s.obscure_hidden = on);
        remember();
        changed();
    });
    br.on_take_off(|k| take_off(&k));
    br.on_clear(|| {
        with(|s| s.f = Filters::default());
        ui().global::<crate::Anime>().set_query("".into());
        changed();
    });
    br.on_preset(|k| preset(&k));
    br.on_set_sort(|k| {
        with(|s| s.sort = k.to_string());
        changed();
    });
    br.on_set_view(|v| {
        with(|s| s.view = v.to_string());
        remember();
        build_results();
    });
    br.on_more_results(more);
    br.on_open_face(|kind, id| {
        let route = match kind.as_str() {
            "character" => format!("character:{id}"),
            "studio" => format!("studio:{id}"),
            _ => format!("person:{id}"),
        };
        nav::go(&route);
    });
    with(|s| {
        br.set_view(s.view.clone().into());
        br.set_hide_obscure(s.obscure_hidden);
    });
}

fn remember() {
    let v = with(|s| serde_json::json!({ "view": s.view, "obscure_hidden": s.obscure_hidden }));
    crate::local::set("browse", v);
}

/// The page came on screen (`again`: its tab was pressed while on it).
pub fn show(again: bool) {
    load_vocabulary();
    if again || with(|s| s.items.is_empty()) {
        changed();
    } else {
        build_all();
    }
    if with(|s| s.kind != "titles") {
        load_birthdays();
    }
}

/// Go to the page and ask once: arriving asks by itself when there's nothing
/// on it, so it's emptied first.
fn arrive_and_ask() {
    if nav::current() == "anime-browse" {
        changed();
    } else {
        with(|s| s.items.clear());
        nav::go("anime-browse");
    }
}

/// A search from the bar at the top: titles by that name (or characters,
/// people or studios, when that's what the page is finding).
pub fn search(q: &str) {
    let q = q.trim().to_string();
    // the box emptied on another page: nothing to go and find
    if q.is_empty() && nav::current() != "anime-browse" {
        with(|s| {
            if !s.f.query.is_empty() || !s.faces_q.is_empty() {
                s.f.query.clear();
                s.faces_q.clear();
                s.items.clear(); // asked again when the page is next opened
            }
        });
        return;
    }
    let different = with(|s| {
        let field = if s.kind == "titles" { &mut s.f.query } else { &mut s.faces_q };
        let d = *field != q;
        *field = q.clone();
        d
    });
    if different || nav::current() != "anime-browse" {
        arrive_and_ask();
    }
}

/// One genre and nothing else (from a title's page, or a row's "More").
pub fn genre(g: &str) {
    with(|s| {
        s.kind = "titles".into();
        s.f = Filters { genres: vec![g.to_string()], ..Filters::default() };
        s.sort = "popular".into();
        s.drawer = "genres".into();
    });
    ui().global::<crate::Anime>().set_query("".into());
    arrive_and_ask();
}

/// The page with what somebody asked for in words chosen in its drawers.
pub(super) fn wanted(w: &super::wanted::Wants) {
    let length = LENGTHS.iter().find(|l| w.episodes_max > 0 && l.3 == w.episodes_max || w.episodes_min > 0 && l.2 == w.episodes_min && l.3 == 0).map(|l| l.0.to_string()).unwrap_or_default();
    let (from, to) = w.years.unwrap_or_default();
    with(|s| {
        s.kind = "titles".into();
        s.f = Filters {
            genres: w.genres.clone(),
            tags: w.tags.clone(),
            formats: w.formats.clone(),
            statuses: w.statuses.clone(),
            season: w.season.clone(),
            year_from: if from <= 1900 { 0 } else { from },
            year_to: to,
            length,
            country: w.country.clone(),
            on_list: w.on_list.clone(),
            ..Filters::default()
        };
        s.sort = if w.sort.is_empty() { "popular".into() } else { w.sort.clone() };
    });
    ui().global::<crate::Anime>().set_query("".into());
    arrive_and_ask();
}

/// The page finding titles ("titles"), "characters", "staff" or "studios" by a name.
pub(super) fn find(kind: &str, q: &str) {
    with(|s| {
        s.kind = kind.into();
        s.f = Filters::default();
    });
    ui().global::<crate::Anime>().set_query(q.into());
    search(q);
}

fn set_kind(k: &str) {
    let q = ui().global::<crate::Anime>().get_query().to_string();
    with(|s| {
        s.kind = k.to_string();
        s.faces_q = if k == "titles" { String::new() } else { q.trim().to_string() };
    });
    if k != "titles" {
        load_birthdays();
    }
    changed();
}

// ── choosing ────────────────────────────────────────────────────────────────

fn toggle(list: &mut Vec<String>, k: &str) {
    if let Some(i) = list.iter().position(|x| x == k) {
        list.remove(i);
    } else {
        list.push(k.to_string());
    }
}

fn pick(drawer: &str, k: &str) {
    with(|s| {
        let f = &mut s.f;
        match drawer {
            "genres" => toggle(&mut f.genres, k),
            "tags" => toggle(&mut f.tags, k),
            "format" => toggle(&mut f.formats, k),
            "status" => toggle(&mut f.statuses, k),
            "when" => {
                if let Some(season) = k.strip_prefix("season:") {
                    f.season = if f.season == season { String::new() } else { season.to_string() };
                } else if let Some(range) = k.strip_prefix("range:") {
                    let year = chrono::Local::now().year();
                    let (a, b) = match range {
                        "this" => (year, year),
                        "five" => (year - 4, year),
                        "2010s" => (2010, 2019),
                        "2000s" => (2000, 2009),
                        "1990s" => (1990, 1999),
                        "older" => (0, 1989),
                        _ => (0, 0),
                    };
                    if (f.year_from, f.year_to) == (a, b) {
                        f.year_from = 0;
                        f.year_to = 0;
                    } else {
                        f.year_from = a;
                        f.year_to = b;
                    }
                }
            }
            "length" => f.length = if f.length == k { String::new() } else { k.to_string() },
            "score" => {
                let n: i64 = k.parse().unwrap_or(0);
                f.score = if f.score == n { 0 } else { n };
            }
            "country" => f.country = if f.country == k { String::new() } else { k.to_string() },
            "list" => f.on_list = if f.on_list == k { String::new() } else { k.to_string() },
            _ => {}
        }
        if f.tags.is_empty() && s.sort == "match" {
            s.sort = "popular".into();
        }
    });
    changed();
}

/// The year steppers: moved at once on screen, asked for after a pause.
fn step_year(end: &str, by: i32) {
    let now = chrono::Local::now().year() + 1;
    with(|s| {
        let f = &mut s.f;
        let v = if end == "from" { &mut f.year_from } else { &mut f.year_to };
        *v = if *v == 0 { if end == "from" { now - 10 } else { now - 1 } } else { (*v + by).clamp(1940, now) };
        if f.year_from > 0 && f.year_to > 0 && f.year_from > f.year_to {
            if end == "from" {
                f.year_to = f.year_from;
            } else {
                f.year_from = f.year_to;
            }
        }
        s.years_token += 1;
    });
    build_column();
    let token = with(|s| s.years_token);
    slint::Timer::single_shot(Duration::from_millis(700), move || {
        if with(|s| s.years_token) == token {
            changed();
        }
    });
}

fn take_off(k: &str) {
    let (what, arg) = k.split_once(':').unwrap_or((k, ""));
    with(|s| {
        let f = &mut s.f;
        match what {
            "q" => f.query.clear(),
            "genre" => f.genres.retain(|g| g != arg),
            "tag" => f.tags.retain(|g| g != arg),
            "format" => f.formats.retain(|g| g != arg),
            "status" => f.statuses.retain(|g| g != arg),
            "season" => f.season.clear(),
            "years" => {
                f.year_from = 0;
                f.year_to = 0;
            }
            "length" => f.length.clear(),
            "score" => f.score = 0,
            "country" => f.country.clear(),
            "list" => f.on_list.clear(),
            _ => {}
        }
        if f.tags.is_empty() && s.sort == "match" {
            s.sort = "popular".into();
        }
    });
    if what == "q" {
        ui().global::<crate::Anime>().set_query("".into());
    }
    changed();
}

fn presets(signed_in: bool) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut out = vec![
        ("gentle", "Quiet and gentle", "Slice of Life · Iyashikei"),
        ("evening", "For one evening", "Films · 75% and up"),
        ("short", "Short, and finished", "Up to 13 episodes · finished · 75% and up"),
        ("airing", "On the air now", "Airing · the most popular"),
        ("coming", "Coming soon", "Not out yet · the most popular"),
        ("older", "Older favourites", "Before 2000 · 75% and up"),
    ];
    if signed_in {
        out.push(("new", "Well liked, and new to you", "80% and up · not on your list"));
    }
    out
}

fn preset(k: &str) {
    let mut f = Filters::default();
    let mut sort = "popular";
    match k {
        "gentle" => {
            f.genres = vec!["Slice of Life".into()];
            f.tags = vec!["Iyashikei".into()];
        }
        "evening" => {
            f.formats = vec!["MOVIE".into()];
            f.score = 75;
        }
        "short" => {
            f.length = "short".into();
            f.statuses = vec!["FINISHED".into()];
            f.score = 75;
        }
        "airing" => f.statuses = vec!["RELEASING".into()],
        "coming" => f.statuses = vec!["NOT_YET_RELEASED".into()],
        "older" => {
            f.year_to = 1999;
            f.score = 75;
            sort = "score";
        }
        "new" => {
            f.score = 80;
            f.on_list = "0".into();
            sort = "score";
        }
        _ => return,
    }
    with(|s| {
        s.f = f;
        s.sort = sort.into();
    });
    changed();
}

// ── asking AniList ──────────────────────────────────────────────────────────

fn path_for(s: &B, page: i64) -> String {
    let f = &s.f;
    let join = |v: &Vec<String>| v.join(",");
    let mut q: Vec<(&str, String)> = vec![("sort", s.sort.clone()), ("page", page.to_string())];
    let mut add = |k: &'static str, v: String| {
        if !v.is_empty() && v != "0" {
            q.push((k, v));
        }
    };
    add("q", f.query.clone());
    add("genres", join(&f.genres));
    add("tags", join(&f.tags));
    add("formats", join(&f.formats));
    add("statuses", join(&f.statuses));
    add("season", f.season.clone());
    add("year_from", f.year_from.to_string());
    add("year_to", f.year_to.to_string());
    if let Some((_, _, lo, hi)) = LENGTHS.iter().find(|l| l.0 == f.length) {
        add("episodes_min", lo.to_string());
        add("episodes_max", hi.to_string());
    }
    add("score_min", f.score.to_string());
    add("country", f.country.clone());
    if !f.on_list.is_empty() {
        q.push(("on_list", f.on_list.clone()));
    }
    // something always narrows it, so the backend asks AniList (it won't for nothing)
    if s.obscure_hidden || !f.anything() {
        q.push(("popularity_min", OBSCURE.to_string()));
    }
    let pairs: Vec<(&str, &str)> = q.iter().map(|(k, v)| (*k, v.as_str())).collect();
    format!("/anime/discover{}", query(&pairs))
}

/// Something chosen changed: ask again from the first page.
fn changed() {
    let kind = with(|s| {
        s.token += 1;
        s.page = 1;
        s.items.clear();
        s.more = false;
        s.kind.clone()
    });
    build_all();
    // the filters stay put beside the list: what they let through starts at its top
    if nav::current() == "anime-browse" {
        ui().global::<crate::Nav>().set_scroll_y(0.0);
    }
    if kind == "titles" {
        fetch();
    } else {
        fetch_faces();
    }
}

fn fetch() {
    let (path, token) = with(|s| (path_for(s, s.page), s.token));
    let br = b();
    let first = with(|s| s.page == 1);
    if first {
        br.set_loading(true);
    } else {
        br.set_loading_more(true);
    }
    br.set_error("".into());
    pool::bg(
        move || api().get(&path),
        move |res| {
            if with(|s| s.token) != token {
                return;
            }
            let br = b();
            br.set_loading(false);
            br.set_loading_more(false);
            match res {
                Ok(v) => with(|s| {
                    let items = v.list("items").to_vec();
                    for m in &items {
                        super::remember_known(m);
                    }
                    let seen: std::collections::HashSet<i64> = s.items.iter().filter_map(|m| m.i("id")).collect();
                    s.items.extend(items.into_iter().filter(|m| !m.b("adult") && !seen.contains(&m.i("id").unwrap_or(-1))));
                    s.more = v.b("has_next");
                }),
                Err(e) => br.set_error(e.into()),
            }
            build_results();
        },
    );
}

fn more() {
    let go = with(|s| {
        if !s.more || s.items.is_empty() {
            return false;
        }
        s.page += 1;
        true
    });
    if go {
        if with(|s| s.kind == "titles") {
            fetch();
        } else {
            fetch_faces();
        }
    }
}

fn load_vocabulary() {
    if with(|s| std::mem::replace(&mut s.vocabulary_asked, true)) {
        return;
    }
    pool::bg(|| api().get("/anime/genres"), |res| match res {
        Ok(v) => {
            with(|s| {
                s.genres = v.list("genres").iter().filter_map(|g| g.as_str().map(str::to_string)).filter(|g| g != "Hentai").collect();
                s.tags = v.list("tags").iter().map(|t| (t.s("name").to_string(), category_words(t.s("category")))).filter(|t| !t.0.is_empty()).collect();
            });
            build_column();
        }
        Err(_) => with(|s| s.vocabulary_asked = false),
    });
}

/// "Theme-Slice of Life" → "Theme · Slice of Life".
fn category_words(c: &str) -> String {
    c.split('-').map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")
}

// ── characters, people, studios ─────────────────────────────────────────────

fn fetch_faces() {
    let (kind, q, page, token) = with(|s| (s.kind.clone(), s.faces_q.clone(), s.page, s.token));
    let api_kind = match kind.as_str() {
        "characters" => "characters",
        "studios" => "studios",
        _ => "staff",
    };
    let path = format!("/anime/people{}", query(&[("kind", api_kind), ("q", &q), ("page", &page.to_string())]));
    let br = b();
    if page == 1 {
        br.set_loading(true);
    } else {
        br.set_loading_more(true);
    }
    br.set_error("".into());
    pool::bg(
        move || api().get(&path),
        move |res| {
            if with(|s| s.token) != token {
                return;
            }
            let br = b();
            br.set_loading(false);
            br.set_loading_more(false);
            match res {
                Ok(v) => with(|s| {
                    s.items.extend(v.list("items").iter().cloned());
                    s.more = v.b("has_next");
                }),
                Err(e) => br.set_error(e.into()),
            }
            build_results();
        },
    );
}

fn load_birthdays() {
    if with(|s| std::mem::replace(&mut s.birthdays_asked, true)) {
        return;
    }
    pool::bg(|| api().get("/anime/birthdays"), |res| {
        match res {
            Ok(v) => with(|s| s.birthdays = v),
            Err(_) => with(|s| s.birthdays_asked = false),
        }
        build_results();
    });
}

/// AniList's stand-in picture for someone it has none of.
pub fn picture(url: &str) -> String {
    if url.ends_with("/default.jpg") || url.ends_with("/default.png") { String::new() } else { url.to_string() }
}

pub fn face_of(v: &Value, kind: &str, line: String) -> Face {
    let img = picture(v.s("image"));
    Face {
        id: v.i("id").unwrap_or(0) as i32,
        kind: kind.into(),
        name: v.s("name").into(),
        native: v.s("native").into(),
        image: images::get(&img, Size::Thumb),
        image_url: img.into(),
        line: line.into(),
        note: Default::default(),
    }
}

pub fn faces(rows: Vec<Face>) -> ModelRc<Face> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |f: &mut Face, url, img| {
        if f.image_url == url {
            f.image = img.clone();
            true
        } else {
            false
        }
    });
    ModelRc::from(m)
}

fn loved(n: i64) -> String {
    if n <= 0 { String::new() } else { format!("{} hearts", crate::fmt::count(n)) }
}

fn person_line(v: &Value) -> String {
    let occ = v.list("occupations").iter().filter_map(Value::as_str).next().unwrap_or("").to_string();
    let lang = v.s("language");
    let first = match (occ.as_str(), lang) {
        ("", "") => String::new(),
        ("", l) => l.to_string(),
        (o, "") => o.to_string(),
        (o, l) if o.to_lowercase().contains("voice") => format!("{o}, {l}"),
        (o, _) => o.to_string(),
    };
    first
}

// ── building the page ───────────────────────────────────────────────────────

fn build_all() {
    build_column();
    build_results();
}

fn names(keys: &[String], table: &[(&str, &str)]) -> Vec<String> {
    keys.iter().map(|k| table.iter().find(|t| t.0 == k).map(|t| t.1.to_string()).unwrap_or_else(|| k.clone())).collect()
}

/// The years chosen, as a drawer shows them ("2015 to 2026"), and as the
/// line over the results says them ("from 2015 to 2026").
fn years_words(f: &Filters) -> (String, String) {
    match (f.year_from, f.year_to) {
        (0, 0) => (String::new(), String::new()),
        (a, 0) => (format!("{a} on"), format!("from {a} on")),
        (0, b) => (format!("Before {}", b + 1), format!("before {}", b + 1)),
        (a, b) if a == b => (a.to_string(), format!("from {a}")),
        (a, b) => (format!("{a} to {b}"), format!("from {a} to {b}")),
    }
}

fn build_column() {
    let (f, drawer, genres, tags, tag_filter, kind) = with(|s| (s.f.clone(), s.drawer.clone(), s.genres.clone(), s.tags.clone(), s.tag_filter.to_lowercase(), s.kind.clone()));
    let signed_in = super::connected();
    let br = b();
    br.set_kind(kind.into());
    br.set_signed_in(signed_in);
    let any = |v: String| if v.is_empty() { "Any".to_string() } else { v };
    let when = [f.season.as_str()].iter().filter(|s| !s.is_empty()).map(|s| names(&[s.to_string()], &SEASONS).join("")).chain(std::iter::once(years_words(&f).0)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let mut drawers = vec![
        Drawer { key: ss("genres"), label: ss("Genres"), value: ss(any(f.genres.join(", "))), set: !f.genres.is_empty() },
        Drawer { key: ss("tags"), label: ss("Tags"), value: ss(any(f.tags.join(", "))), set: !f.tags.is_empty() },
        Drawer { key: ss("format"), label: ss("Kind"), value: ss(any(names(&f.formats, &FORMATS).join(", "))), set: !f.formats.is_empty() },
        Drawer { key: ss("when"), label: ss("When"), value: ss(any(when)), set: !f.season.is_empty() || f.year_from > 0 || f.year_to > 0 },
        Drawer { key: ss("status"), label: ss("Airing"), value: ss(any(names(&f.statuses, &STATUSES).join(", "))), set: !f.statuses.is_empty() },
        Drawer {
            key: ss("length"),
            label: ss("Length"),
            value: ss(any(LENGTHS.iter().find(|l| l.0 == f.length).map(|l| l.1.to_string()).unwrap_or_default())),
            set: !f.length.is_empty(),
        },
        Drawer { key: ss("score"), label: ss("Score"), value: ss(if f.score > 0 { format!("{}% and up", f.score) } else { "Any".into() }), set: f.score > 0 },
        Drawer { key: ss("country"), label: ss("Country"), value: ss(any(names(&[f.country.clone()].into_iter().filter(|c| !c.is_empty()).collect::<Vec<_>>(), &COUNTRIES).join(""))), set: !f.country.is_empty() },
    ];
    if signed_in {
        drawers.push(Drawer {
            key: ss("list"),
            label: ss("Your list"),
            value: ss(match f.on_list.as_str() {
                "0" => "Not on it",
                "1" => "On it",
                _ => "Either",
            }),
            set: !f.on_list.is_empty(),
        });
    }
    br.set_drawers(ModelRc::new(VecModel::from(drawers)));
    br.set_drawer(drawer.clone().into());

    // the open drawer's choices
    let p = |key: &str, label: &str, on: bool| Pick { key: ss(key), label: ss(label), note: ss(""), on, group: ss("") };
    let picks: Vec<Pick> = match drawer.as_str() {
        "genres" => genres.iter().map(|g| p(g, g, f.genres.contains(g))).collect(),
        "tags" => {
            let mut out: Vec<Pick> = Vec::new();
            if tag_filter.is_empty() {
                for t in SUGGESTED_TAGS.iter().filter(|t| tags.iter().any(|x| x.0 == **t) && !f.tags.iter().any(|c| c == *t)) {
                    out.push(Pick { group: ss("Some to start with"), ..p(t, t, false) });
                }
            } else {
                let mut found: Vec<&(String, String)> = tags.iter().filter(|t| t.0.to_lowercase().contains(&tag_filter) && !f.tags.contains(&t.0)).collect();
                // the ones that start with what you typed first
                found.sort_by_key(|t| (!t.0.to_lowercase().starts_with(&tag_filter), t.1.clone(), t.0.clone()));
                for t in found.into_iter().take(40) {
                    out.push(Pick { group: ss(&t.1), ..p(&t.0, &t.0, false) });
                }
            }
            out
        }
        "format" => FORMATS.iter().map(|(k, l)| p(k, l, f.formats.iter().any(|x| x == k))).collect(),
        "status" => STATUSES.iter().map(|(k, l)| p(k, l, f.statuses.iter().any(|x| x == k))).collect(),
        "when" => {
            let year = chrono::Local::now().year();
            let mut out: Vec<Pick> = SEASONS.iter().map(|(k, l)| Pick { group: ss("Season"), ..p(&format!("season:{k}"), l, f.season == *k) }).collect();
            let ranges = [
                ("this", "This year".to_string(), (year, year)),
                ("five", "The last five years".to_string(), (year - 4, year)),
                ("2010s", "The 2010s".to_string(), (2010, 2019)),
                ("2000s", "The 2000s".to_string(), (2000, 2009)),
                ("1990s", "The 1990s".to_string(), (1990, 1999)),
                ("older", "Before 1990".to_string(), (0, 1989)),
            ];
            for (k, l, r) in ranges {
                out.push(Pick { group: ss("Years"), ..p(&format!("range:{k}"), &l, (f.year_from, f.year_to) == r) });
            }
            out
        }
        "length" => LENGTHS.iter().map(|(k, l, _, _)| p(k, l, f.length == *k)).collect(),
        "score" => SCORES.iter().map(|n| p(&n.to_string(), &format!("{n}% and up"), f.score == *n)).collect(),
        "country" => COUNTRIES.iter().map(|(k, l)| p(k, l, f.country == *k)).collect(),
        "list" => [("0", "Not on your list"), ("1", "On your list")].iter().map(|(k, l)| p(k, l, f.on_list == *k)).collect(),
        _ => Vec::new(),
    };
    br.set_picks(ModelRc::new(VecModel::from(picks)));
    br.set_chosen_tags(ModelRc::new(VecModel::from(f.tags.iter().map(|t| p(t, t, true)).collect::<Vec<_>>())));
    br.set_tag_filter(with(|s| s.tag_filter.clone()).into());
    br.set_year_from(f.year_from);
    br.set_year_to(f.year_to);
    br.set_years_note(ss(match years_words(&f).0 {
        w if w.is_empty() => "Any year".to_string(),
        w => w,
    }));
    br.set_hide_obscure(with(|s| s.obscure_hidden));

    // what's chosen, in words
    let mut words: Vec<Choice> = Vec::new();
    let mut say = |key: String, label: String| words.push(Choice { key: key.into(), label: label.into(), ..Default::default() });
    if !f.query.is_empty() {
        say("q".into(), format!("called “{}”", f.query));
    }
    for g in &f.genres {
        say(format!("genre:{g}"), g.clone());
    }
    for t in &f.tags {
        say(format!("tag:{t}"), t.clone());
    }
    for k in &f.formats {
        say(format!("format:{k}"), names(&[k.clone()], &FORMATS).join(""));
    }
    for k in &f.statuses {
        say(format!("status:{k}"), names(&[k.clone()], &STATUSES).join("").to_lowercase());
    }
    if !f.season.is_empty() {
        say("season:".into(), format!("in {}", names(&[f.season.clone()], &SEASONS).join("").to_lowercase()));
    }
    let y = years_words(&f).1;
    if !y.is_empty() {
        say("years:".into(), y);
    }
    if let Some(l) = LENGTHS.iter().find(|l| l.0 == f.length) {
        say("length:".into(), l.1.to_lowercase());
    }
    if f.score > 0 {
        say("score:".into(), format!("scored {}% and up", f.score));
    }
    if !f.country.is_empty() {
        say("country:".into(), format!("from {}", names(&[f.country.clone()], &COUNTRIES).join("")));
    }
    match f.on_list.as_str() {
        "0" => say("list:".into(), "not on your list".into()),
        "1" => say("list:".into(), "on your list".into()),
        _ => {}
    }
    // a line of words: its first one starts with a capital
    if let Some(first) = words.first_mut() {
        let mut c = first.label.chars();
        if let Some(h) = c.next() {
            first.label = format!("{}{}", h.to_uppercase(), c.as_str()).into();
        }
    }
    br.set_sentence(ModelRc::new(VecModel::from(words)));
    br.set_anything(f.anything());
    br.set_presets(ModelRc::new(VecModel::from(
        presets(signed_in).into_iter().map(|(k, l, n)| Choice { key: ss(k), label: ss(l), note: ss(n), ..Default::default() }).collect::<Vec<_>>(),
    )));
    let sorts: Vec<Choice> = SORTS
        .iter()
        .filter(|(k, _)| *k != "match" || !f.tags.is_empty())
        .map(|(k, l)| Choice { key: ss(k), label: ss(l), ..Default::default() })
        .collect();
    br.set_sorts(ModelRc::new(VecModel::from(sorts)));
    br.set_sort(with(|s| s.sort.clone()).into());
}

fn build_results() {
    let (kind, items, more, view, birthdays, q) = with(|s| (s.kind.clone(), s.items.clone(), s.more, s.view.clone(), s.birthdays.clone(), s.faces_q.clone()));
    let br = b();
    br.set_more(more && !items.is_empty());
    br.set_view(view.clone().into());
    if kind == "titles" {
        let ctx = if view == "cards" { Ctx::Card } else { Ctx::Poster };
        let shows: Vec<Show> = items.iter().map(|m| {
            let mut s = show_of(m, ctx);
            if let Some(tm) = m.at("tag_match").f("mean").filter(|x| *x > 0.0) {
                s.mean = ss(if s.mean.is_empty() { format!("tags {tm:.0}%") } else { format!("{} · tags {tm:.0}%", s.mean) });
            }
            s
        }).collect();
        let n = shows.len();
        br.set_results(super::shows(shows));
        br.set_count_note(ss(match (n, more) {
            (0, _) => String::new(),
            (n, true) => format!("The first {n}, more as you go down"),
            (1, false) => "The one title AniList has".to_string(),
            (n, false) => format!("All {n} AniList has"),
        }));
        br.set_faces(ModelRc::default());
        br.set_studios(ModelRc::default());
        br.set_born_today(ModelRc::default());
        return;
    }
    br.set_results(ModelRc::default());
    let title = match (kind.as_str(), q.is_empty()) {
        ("characters", true) => "The most loved characters",
        ("characters", false) => "Characters by that name",
        ("studios", true) => "The most loved studios",
        ("studios", false) => "Studios by that name",
        (_, true) => "The most loved people",
        (_, false) => "People by that name",
    };
    br.set_faces_title(title.into());
    if kind == "studios" {
        let rows: Vec<Studio> = items
            .iter()
            .map(|v| {
                let works: Vec<Show> = v
                    .list("works")
                    .iter()
                    .take(4)
                    .map(|w| {
                        let cover = w.s("cover").to_string();
                        Show { id: w.i("id").unwrap_or(0) as i32, title: w.s("title").into(), cover: images::get(&cover, Size::Thumb), cover_url: cover.into(), ..Default::default() }
                    })
                    .collect();
                let m = Rc::new(VecModel::from(works));
                images::watch_model(&m, super::set_cover_pub);
                Studio {
                    id: v.i("id").unwrap_or(0) as i32,
                    name: v.s("name").into(),
                    line: ss([if v.b("animation") { "Animation studio".to_string() } else { "Producer".to_string() }, loved(v.i("favourites").unwrap_or(0))].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")),
                    works: ModelRc::from(m),
                }
            })
            .collect();
        br.set_studios(ModelRc::new(VecModel::from(rows)));
        br.set_faces(ModelRc::default());
        br.set_born_today(ModelRc::default());
        br.set_count_note("".into());
        return;
    }
    br.set_studios(ModelRc::default());
    let face_kind = if kind == "characters" { "character" } else { "staff" };
    let rows: Vec<Face> = items
        .iter()
        .map(|v| {
            let line = if kind == "characters" {
                v.at("from").s("title").to_string()
            } else {
                person_line(v)
            };
            face_of(v, face_kind, line)
        })
        .collect();
    br.set_faces(faces(rows));
    let born: Vec<Face> = birthdays
        .list(if kind == "characters" { "characters" } else { "staff" })
        .iter()
        .take(12)
        .map(|v| {
            let line = if kind == "characters" {
                v.at("from").s("title").to_string()
            } else {
                match v.i("age") {
                    Some(a) if a > 0 => format!("{a} today"),
                    _ => person_line(v),
                }
            };
            face_of(v, face_kind, line)
        })
        .collect();
    br.set_born_today(if q.is_empty() && kind != "studios" { faces(born) } else { ModelRc::default() });
    br.set_count_note("".into());
}

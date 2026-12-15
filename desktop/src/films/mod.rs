//! Films: any film on TMDB, your TMDB account's lists, and the films that play
//! here: those the Internet Archive streams freely and the files in your own
//! folders, plus trailers through the YouTube player.
//!
//! Like the News room, this room doesn't go through the Tubcal server: TMDB
//! (`tmdb`), the Internet Archive (`ia`) and your folders (`library`) are read
//! by the app itself, and what you've watched is kept on this computer
//! (`store`). The server is asked only for what every room shares: pictures
//! (through its guarded `/api/img`) and Saved.
//!
//! Routes: `films` (tonight), `films-calendar`, `films-years`, `films-list`
//! (`films-list:<shelf>`), `films-search`, `film:<id>`, `film-person:<id>`,
//! `film-set:<collection|company|keyword|genre>:<id>`.

pub mod ia;
pub mod library;
mod lists;
mod people;
pub mod prefs;
pub mod shape;
pub mod store;
mod title;
pub mod tmdb;
pub mod watch;

use crate::api::Get;
use crate::images::{self, Size};
use crate::{Films, fmt, nav, pool, toast, ui};
use chrono::Datelike;
use serde_json::{Value, json};
use shape::Film as F;
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

/// Pictures at the sizes the pages use; one address per use, so a picture
/// that arrives fills every row that shows it.
pub fn poster_url(path: &str) -> String {
    tmdb::image(path, "w342")
}
pub fn still_url(path: &str) -> String {
    tmdb::image(path, "w780")
}
pub fn big_url(path: &str) -> String {
    tmdb::image(path, "w1280")
}
pub fn face_url(path: &str) -> String {
    tmdb::image(path, "w185")
}

#[derive(Default)]
pub(crate) struct Data {
    pub ready: bool,
    /// Every film seen in any list, by id.
    pub known: HashMap<i64, F>,
    /// Your TMDB lists, as TMDB orders them (newest first).
    pub watchlist: Vec<F>,
    pub rated: Vec<F>,
    pub favourites: Vec<F>,
    pub lists_loaded: bool,
    pub lists_error: String,
    /// What plays here: a film's Archive item ("" = looked, none).
    pub archive: HashMap<i64, String>,
    // tonight
    pub features: Vec<F>,
    pub free: Vec<F>,
    pub free_asked: bool,
    pub cinemas: Vec<F>,
    pub chart: Vec<F>,
    pub tonight_at: i64,
    /// A film's runtime and makers, from its details.
    pub runtimes: HashMap<i64, i64>,
    pub makers: HashMap<i64, String>,
    /// Who it stars: the first names in the cast.
    pub leads: HashMap<i64, Vec<String>>,
}

thread_local! {
    pub(crate) static D: RefCell<Data> = RefCell::new(Data::default());
    // every list of films on screen, so a change (watched, on your watchlist)
    // shows everywhere at once
    static MODELS: RefCell<Vec<Weak<VecModel<crate::Film>>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn with<R>(f: impl FnOnce(&mut Data) -> R) -> R {
    D.with(|d| f(&mut d.borrow_mut()))
}

pub(crate) fn fl() -> Films<'static> {
    ui().global::<Films>()
}

pub(crate) fn this_year() -> i32 {
    chrono::Local::now().year()
}

pub(crate) fn region() -> String {
    let r = store::read(|d| d.region.clone());
    if !r.is_empty() {
        return r;
    }
    // from the locale: en_US.UTF-8 → US
    let lang = std::env::var("LC_ALL").ok().filter(|s| !s.is_empty()).or_else(|| std::env::var("LANG").ok()).unwrap_or_default();
    lang.split('.').next().and_then(|l| l.split('_').nth(1)).filter(|c| c.len() == 2).map(str::to_uppercase).unwrap_or_else(|| "US".into())
}

pub(crate) fn keys_from_store() {
    let a = store::account();
    tmdb::set_keys(tmdb::Keys {
        token: a.token.clone(),
        session: a.session.clone(),
        account: a.account,
        language: store::read(|d| d.language.clone()),
    });
}

// ── rows ────────────────────────────────────────────────────────────────────

/// "One film", "12 films".
pub(crate) fn films_word(n: usize) -> String {
    if n == 1 { "One film".into() } else { format!("{n} films") }
}

/// Whether a film plays here: a file of yours, or an Archive item.
pub(crate) fn plays(id: i64) -> bool {
    with(|d| d.archive.get(&id).is_some_and(|s| !s.is_empty())) || !library::files_for(id).is_empty()
}

pub(crate) fn listed(id: i64) -> bool {
    with(|d| d.watchlist.iter().any(|f| f.id == id))
}

pub(crate) fn my_rating(id: i64) -> f64 {
    with(|d| d.rated.iter().find(|f| f.id == id).map(|f| f.mine).unwrap_or(0.0))
}

pub(crate) fn minutes_of(id: i64) -> i64 {
    with(|d| d.runtimes.get(&id).copied()).or_else(|| store::brief(id).map(|b| b.runtime).filter(|m| *m > 0)).unwrap_or(0)
}

pub(crate) fn progress_of(id: i64) -> f64 {
    match store::place(id) {
        Some(p) if p.dur > 0.0 && p.pos / p.dur < store_complete() => (p.pos / p.dur).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

fn store_complete() -> f64 {
    0.95
}

/// The genres in words: "Comedy, Drama".
pub(crate) fn genre_words(ids: &[i64], most: usize) -> String {
    ids.iter().map(|g| shape::genre_name(*g)).filter(|s| !s.is_empty()).take(most).collect::<Vec<_>>().join(", ")
}

/// A film as the pages draw it. `note` is the third line.
pub(crate) fn row(f: &F, note: String) -> crate::Film {
    let id = f.id;
    let minutes = minutes_of(id);
    let maker = with(|d| d.makers.get(&id).cloned()).or_else(|| store::brief(id).map(|b| b.director).filter(|s| !s.is_empty()));
    let line = match (maker, minutes) {
        (Some(m), mm) if mm > 0 => format!("{m} · {}", shape::runtime(mm)),
        (Some(m), _) => m,
        (None, mm) if mm > 0 => format!("{} · {}", genre_words(&f.genres, 1), shape::runtime(mm)).trim_start_matches(" · ").to_string(),
        _ => genre_words(&f.genres, 2),
    };
    let poster = poster_url(&f.poster);
    let still = still_url(&f.still);
    let mine = if f.mine > 0.0 { f.mine } else { my_rating(id) };
    crate::Film {
        id: id as i32,
        title: f.title.clone().into(),
        year: f.year.clone().into(),
        line: line.into(),
        note: note.into(),
        poster: images::get(&poster, Size::Thumb),
        poster_url: poster.into(),
        still: images::get(&still, Size::Large),
        still_url: still.into(),
        vote: shape::vote(f.vote, f.votes).into(),
        stars: shape::stars(mine).into(),
        watched: store::watched(id),
        listed: listed(id),
        plays: plays(id),
        progress: progress_of(id) as f32,
        rank: 0,
        minutes: minutes as i32,
        route: Default::default(),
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

/// A list of films for a page, kept up to date as pictures arrive and as
/// your marks change.
pub(crate) fn model(rows: Vec<crate::Film>) -> ModelRc<crate::Film> {
    ModelRc::from(model_rc(rows))
}

/// The same, kept by the caller to add more to (a list that loads as you scroll).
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

/// Films from TMDB answers, with a note each.
pub(crate) fn rows_of(films: &[F], note: impl Fn(&F) -> String) -> Vec<crate::Film> {
    films.iter().map(|f| row(f, note(f))).collect()
}

/// Something about you changed (watched, a rating, your watchlist, a file):
/// every list on screen shows it.
/// Details came in: every film on screen gets its maker and length on its line.
pub(crate) fn relines() {
    MODELS.with(|ms| {
        for w in ms.borrow().iter() {
            let Some(m) = w.upgrade() else { continue };
            for i in 0..m.row_count() {
                let Some(mut r) = m.row_data(i) else { continue };
                let id = r.id as i64;
                let Some(x) = with(|d| d.known.get(&id).cloned()) else { continue };
                let fresh = row(&x, String::new());
                if r.line != fresh.line || r.minutes != fresh.minutes {
                    r.line = fresh.line;
                    r.minutes = fresh.minutes;
                    m.set_row_data(i, r);
                }
            }
        }
    });
}

pub(crate) fn marks_changed() {
    MODELS.with(|ms| {
        for w in ms.borrow().iter() {
            let Some(m) = w.upgrade() else { continue };
            for i in 0..m.row_count() {
                let Some(mut r) = m.row_data(i) else { continue };
                let id = r.id as i64;
                let (watched, listed, plays, progress) = (store::watched(id), listed(id), plays(id), progress_of(id) as f32);
                let mine = my_rating(id);
                let stars: slint::SharedString = shape::stars(mine).into();
                if r.watched != watched || r.listed != listed || r.plays != plays || (r.progress - progress).abs() > 0.001 || (mine > 0.0 && r.stars != stars) {
                    r.watched = watched;
                    r.listed = listed;
                    r.plays = plays;
                    r.progress = progress;
                    if mine > 0.0 {
                        r.stars = stars;
                    }
                    m.set_row_data(i, r);
                }
            }
        }
    });
    side();
}

pub(crate) fn remember_films(films: &[F]) {
    with(|d| {
        for f in films {
            d.known.entry(f.id).or_insert_with(|| f.clone());
        }
    });
}

// ── starting ────────────────────────────────────────────────────────────────

pub fn init() {
    keys_from_store();
    let f = fl();
    f.on_refresh(refresh);
    f.on_open(|id| nav::go(&format!("film:{id}")));
    f.on_play(|id| title::play_best(id as i64));
    f.on_toggle_list(|id| toggle_watchlist(id as i64, None));
    f.on_search(|q| lists::search(&q));
    f.on_go_to(|r| {
        if crate::player::is_active() {
            crate::player::minimize();
        }
        if let Some(shelf) = r.strip_prefix("films-list:") {
            lists::set_shelf(shelf);
            nav::go("films-list");
        } else {
            nav::go(&r);
        }
    });
    f.on_setup(|| nav::go("settings:films"));
    f.on_step_feature(|by| {
        let f = fl();
        let n = f.get_features().row_count() as i32;
        if n > 0 {
            f.set_feature_at((f.get_feature_at() + by).rem_euclid(n));
            feature_words();
        }
    });
    lists::init();
    title::init();
    people::init();
    prefs::init();
    let f = fl();
    f.set_clock(chrono::Local::now().format("%H:%M").to_string().into());
    f.set_state(if tmdb::has_key() { "ready" } else { "nokey" }.into());
}

/// The server answers: read your account and your folders.
pub fn start() {
    with(|d| d.ready = true);
    side();
    if tmdb::has_key() {
        load_account(false);
    }
    let any_folders = store::read(|d| !d.folders.is_empty());
    if any_folders {
        scan_folders(false);
    }
}

/// Once a minute: the clock, and the times things would end.
pub fn minute() {
    let f = fl();
    f.set_clock(chrono::Local::now().format("%H:%M").to_string().into());
    if crate::ui().global::<crate::Nav>().get_section() == "films" && crate::ui().global::<crate::Nav>().get_page() == "films" {
        feature_words();
    }
}

/// A key was saved or taken away.
pub fn key_changed() {
    keys_from_store();
    let f = fl();
    f.set_state(if tmdb::has_key() { "ready" } else { "nokey" }.into());
    tmdb::expire("");
    with(|d| {
        d.free_asked = false;
        d.tonight_at = 0;
    });
    if tmdb::has_key() {
        load_account(true);
        let any = store::read(|d| !d.folders.is_empty());
        if any {
            scan_folders(false);
        }
    }
}

pub fn show(route: &str, again: bool) {
    if !tmdb::has_key() {
        fl().set_state("nokey".into());
        return;
    }
    fl().set_state("ready".into());
    let (page, rest) = route.split_once(':').unwrap_or((route, ""));
    match page {
        "films" => tonight(again),
        "films-calendar" => lists::calendar(again),
        "films-years" => lists::decades(again),
        "films-list" => {
            if !rest.is_empty() {
                lists::set_shelf(rest);
            } else {
                lists::shelf(again);
            }
        }
        "films-search" => lists::find_page(again),
        "film" => title::show(rest.parse().unwrap_or(0), again),
        "film-person" => people::person(rest.parse().unwrap_or(0), again),
        "film-set" => people::set(rest, again),
        _ => tonight(again),
    }
}

pub fn refresh() {
    tmdb::expire("");
    with(|d| {
        d.tonight_at = 0;
        d.free_asked = false;
    });
    fl().set_refreshing(true);
    load_account(true);
    let any = store::read(|d| !d.folders.is_empty());
    if any {
        scan_folders(false);
    }
    let route = nav::current();
    show(&route, true);
    slint::Timer::single_shot(std::time::Duration::from_millis(1500), || fl().set_refreshing(false));
}

// ── your account ────────────────────────────────────────────────────────────

/// Your face and name, and your three lists.
pub(crate) fn load_account(force: bool) {
    let f = fl();
    if !tmdb::signed_in() {
        f.set_signed_in(false);
        with(|d| {
            d.watchlist.clear();
            d.rated.clear();
            d.favourites.clear();
            d.lists_loaded = true;
        });
        return;
    }
    let a = store::account();
    f.set_signed_in(true);
    f.set_username((if a.name.is_empty() { a.username.clone() } else { a.name.clone() }).into());
    if !a.avatar.is_empty() {
        let url = a.avatar.clone();
        images::when(&url, Size::Face, |img| fl().set_face(img));
    }
    if with(|d| d.lists_loaded) && !force {
        return;
    }
    let account = a.account;
    pool::bg(
        move || -> Result<(Vec<F>, Vec<F>, Vec<F>), String> {
            let all = |what: &str| -> Result<Vec<F>, String> {
                let mut out = Vec::new();
                for page in 1..=12 {
                    let p = page.to_string();
                    let v = tmdb::mine(&format!("/account/{account}/{what}/movies"), &[("page", &p), ("sort_by", "created_at.desc")])?;
                    out.extend(shape::films(&v));
                    let (at, total) = shape::pages(&v);
                    if at >= total {
                        break;
                    }
                }
                Ok(out)
            };
            Ok((all("watchlist")?, all("rated")?, all("favorite")?))
        },
        |res| match res {
            Ok((w, r, fav)) => {
                remember_films(&w);
                remember_films(&r);
                remember_films(&fav);
                // a rating means you've seen it
                with(|d| {
                    d.watchlist = w;
                    d.rated = r;
                    d.favourites = fav;
                    d.lists_loaded = true;
                    d.lists_error.clear();
                });
                marks_changed();
                lists::account_changed();
                if nav::current() == "films" {
                    tonight(true);
                }
            }
            Err(e) => {
                with(|d| {
                    d.lists_loaded = true;
                    d.lists_error = e.clone();
                });
                lists::account_changed();
            }
        },
    );
}

/// On or off your watchlist. `on`: None flips it.
pub(crate) fn toggle_watchlist(id: i64, on: Option<bool>) {
    if !tmdb::signed_in() {
        toast::offer("Sign in to TMDB to keep a watchlist", "Settings", || nav::go("settings:films"));
        return;
    }
    let was = listed(id);
    let now = on.unwrap_or(!was);
    if was == now {
        return;
    }
    let film = with(|d| d.known.get(&id).cloned()).unwrap_or(F { id, ..Default::default() });
    with(|d| {
        if now {
            d.watchlist.insert(0, film.clone());
        } else {
            d.watchlist.retain(|f| f.id != id);
        }
    });
    marks_changed();
    title::marks_changed(id);
    let account = store::account().account;
    pool::bg(
        move || tmdb::send("POST", &format!("/account/{account}/watchlist"), &json!({ "media_type": "movie", "media_id": id, "watchlist": now })),
        move |res| match res {
            Ok(_) => {
                if on.is_none() {
                    toast::say(if now { "On your watchlist" } else { "Off your watchlist" });
                }
                lists::account_changed();
            }
            Err(e) => {
                with(|d| {
                    if now {
                        d.watchlist.retain(|f| f.id != id);
                    } else {
                        d.watchlist.insert(0, film);
                    }
                });
                marks_changed();
                title::marks_changed(id);
                toast::bad(&e);
            }
        },
    );
}

// ── your folders ────────────────────────────────────────────────────────────

pub(crate) fn scan_folders(say: bool) {
    prefs::scanning(true);
    pool::bg(library::scan, move |(n, unknown)| {
        prefs::scanning(false);
        prefs::folders_shown();
        // the films found need their details, for their posters and lengths
        let ids: Vec<i64> = store::read(|d| {
            let mut v: Vec<i64> = d.files.iter().map(|f| f.id).filter(|id| *id > 0 && !d.briefs.contains_key(id)).collect();
            v.dedup();
            v
        });
        if !ids.is_empty() {
            pool::bg(
                move || {
                    for id in ids {
                        if let Ok(v) = tmdb::get(&format!("/movie/{id}"), &[("append_to_response", "credits")], tmdb::WEEK) {
                            store::remember(id, library::brief_of(&v));
                        }
                    }
                },
                |_| {
                    marks_changed();
                    lists::folder_changed();
                },
            );
        }
        marks_changed();
        lists::folder_changed();
        if say {
            toast::say(&match (n, unknown) {
                (0, _) => "No films in those folders".to_string(),
                (n, 0) => format!("{} found", films_word(n)),
                (n, u) => format!("{n} films found; TMDB couldn't place {u}"),
            });
        }
    });
}

// ── the sidebar ─────────────────────────────────────────────────────────────

/// What you left half-watched, then the top of your watchlist.
pub(crate) fn side() {
    let going = lists::going_films();
    let mut rows: Vec<crate::Film> = going
        .iter()
        .take(5)
        .map(|f| {
            let left = store::place(f.id).map(|p| (p.dur - p.pos).max(0.0)).unwrap_or(0.0);
            row(f, if left > 0.0 { fmt::span_short(left) } else { String::new() })
        })
        .collect();
    let title = if rows.is_empty() { "YOUR WATCHLIST" } else { "UP NEXT" };
    let w: Vec<F> = with(|d| d.watchlist.iter().filter(|f| !store::watched(f.id)).take(12).cloned().collect());
    for f in &w {
        if !rows.iter().any(|r| r.id as i64 == f.id) {
            rows.push(row(f, String::new()));
        }
    }
    let f = fl();
    f.set_side_title(title.into());
    f.set_side(model(rows));
}

// ── tonight ─────────────────────────────────────────────────────────────────

/// A number that's the same all day for a film, so tonight's choice doesn't
/// change each time you look.
fn day_hash(id: i64) -> u64 {
    let day = chrono::Local::now().num_days_from_ce() as u64;
    let mut x = (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ day.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x.wrapping_mul(0x94D0_49BB_1331_11EB)
}

fn tonight(again: bool) {
    let f = fl();
    let fresh = with(|d| d.tonight_at > 0 && fmt::now() - d.tonight_at < 600);
    if fresh && !again {
        feature_words();
        side();
        return;
    }
    with(|d| d.tonight_at = fmt::now());
    if f.get_features().row_count() == 0 {
        f.set_tonight_loading(true);
    }
    f.set_error("".into());
    let reg = region();
    pool::bg(
        move || -> Result<(Vec<F>, Vec<F>), String> {
            let cinemas = shape::films(&tmdb::get("/movie/now_playing", &[("region", &reg)], tmdb::DAY)?);
            let chart = shape::films(&tmdb::get("/trending/movie/week", &[], tmdb::HOUR * 6)?);
            Ok((cinemas, chart))
        },
        |res| {
            let f = fl();
            f.set_tonight_loading(false);
            match res {
                Ok((cinemas, chart)) => {
                    remember_films(&cinemas);
                    remember_films(&chart);
                    with(|d| {
                        d.cinemas = cinemas;
                        d.chart = chart;
                    });
                    lay_tonight();
                }
                Err(e) => {
                    f.set_error(e.into());
                    lay_tonight();
                }
            }
        },
    );
    free_films();
}

/// Tonight's page from what's known: the films for tonight, then the parts.
pub(crate) fn lay_tonight() {
    let f = fl();
    // tonight's film: from your watchlist when there is one (not seen yet),
    // else what's free here, else the week's most looked at
    let mut pool_of: Vec<F> = with(|d| d.watchlist.iter().filter(|x| !store::watched(x.id) && !x.still.is_empty()).cloned().collect());
    let from_list = !pool_of.is_empty();
    if pool_of.is_empty() {
        pool_of = with(|d| d.free.iter().filter(|x| !store::watched(x.id) && !x.still.is_empty()).cloned().collect());
    }
    if pool_of.is_empty() {
        pool_of = with(|d| d.chart.iter().filter(|x| !x.still.is_empty()).cloned().collect());
    }
    pool_of.sort_by_key(|x| day_hash(x.id));
    pool_of.truncate(5);
    let ids: Vec<i64> = pool_of.iter().map(|x| x.id).collect();
    with(|d| d.features = pool_of.clone());
    let rows: Vec<crate::Film> = pool_of
        .iter()
        .map(|x| {
            let mut r = row(x, String::new());
            let big = big_url(&x.still);
            r.still = images::get(&big, Size::Large);
            r.still_url = big.into();
            r
        })
        .collect();
    f.set_features(model(rows));
    if f.get_feature_at() as usize >= ids.len() {
        f.set_feature_at(0);
    }
    f.set_feature_why(if from_list { "From your watchlist" } else { "" }.into());
    feature_words();
    // the details of tonight's films: who made them, how long they run
    details_for(ids, || {
        feature_words();
        marks_changed();
        relay_features();
    });

    // where you left off
    let going = lists::going_films();
    f.set_going(model(
        going
            .iter()
            .map(|x| {
                let p = store::place(x.id).unwrap_or_default();
                let left = (p.dur - p.pos).max(0.0);
                let ends = shape::ends_at(left / 60.0, fmt::now());
                row(x, format!("{} left · ends at {ends} · stopped {}", fmt::span(left), fmt::ago(p.at)))
            })
            .collect(),
    ));
    let free = with(|d| d.free.clone());
    f.set_free(model(rows_of(&free, |_| String::new())));
    let listed: Vec<F> = with(|d| d.watchlist.iter().filter(|x| !store::watched(x.id)).take(14).cloned().collect());
    f.set_listed(model(rows_of(&listed, |_| String::new())));
    let mut seen = HashSet::new();
    let folder: Vec<F> = store::read(|d| d.files.iter().filter(|x| x.id > 0 && seen.insert(x.id)).map(|x| x.id).take(14).collect::<Vec<_>>())
        .into_iter()
        .map(|id| known_or_brief(id))
        .collect();
    f.set_folder(model(rows_of(&folder, |_| "On this computer".into())));
    let this = this_year();
    let cinemas = with(|d| d.cinemas.iter().take(14).cloned().collect::<Vec<_>>());
    f.set_cinemas(model(rows_of(&cinemas, |x| if x.date.is_empty() { String::new() } else { format!("Out {}", shape::day(&x.date, this)) })));
    let chart = with(|d| d.chart.iter().take(10).cloned().collect::<Vec<_>>());
    let mut chart_rows = rows_of(&chart, |_| String::new());
    for (i, r) in chart_rows.iter_mut().enumerate() {
        r.rank = i as i32 + 1;
    }
    let more = chart_rows.split_off(chart_rows.len().min(5));
    f.set_chart(model(chart_rows));
    f.set_chart_more(model(more));
    side();
    // and theirs, for the lines under them
    let mut rest: Vec<i64> = going.iter().chain(&free).chain(&listed).chain(&chart).map(|x| x.id).collect();
    rest.sort_unstable();
    rest.dedup();
    details_for(rest, relines);
}

/// The feature rows again, with their lengths now known.
fn relay_features() {
    let f = fl();
    let m = f.get_features();
    for i in 0..m.row_count() {
        if let Some(mut r) = m.row_data(i) {
            let id = r.id as i64;
            let minutes = minutes_of(id);
            r.minutes = minutes as i32;
            if let Some(x) = with(|d| d.known.get(&id).cloned()) {
                let fresh = row(&x, String::new());
                r.line = fresh.line;
            }
            m.set_row_data(i, r);
        }
    }
    feature_words();
}

/// The words beside tonight's film, and the line over it.
fn feature_words() {
    let f = fl();
    let m = f.get_features();
    let n = m.row_count();
    let now = fmt::now();
    let clock = chrono::Local::now().format("%H:%M").to_string();
    let day = chrono::Local::now().format("%A %-d %B").to_string();
    // how many on your watchlist end before midnight
    let midnight = {
        let t = chrono::Local::now().date_naive().and_hms_opt(23, 59, 59).unwrap();
        chrono::TimeZone::from_local_datetime(&chrono::Local, &t).single().map(|x| x.timestamp()).unwrap_or(now)
    };
    let fits = with(|d| d.watchlist.iter().filter(|x| !store::watched(x.id)).map(|x| x.id).collect::<Vec<_>>())
        .into_iter()
        .filter(|id| {
            let m = minutes_of(*id);
            m > 0 && now + m * 60 <= midnight
        })
        .count();
    let tail = match fits {
        0 => String::new(),
        1 => " · one film on your watchlist ends before midnight".to_string(),
        n => format!(" · {n} films on your watchlist end before midnight"),
    };
    f.set_tonight_line(format!("Tonight · {day} · {clock}{tail}").into());
    if n == 0 {
        return;
    }
    let at = (f.get_feature_at().max(0) as usize) % n;
    let Some(mut r) = m.row_data(at) else { return };
    let id = r.id as i64;
    let minutes = minutes_of(id) as f64;
    let left = match store::place(id) {
        Some(p) if p.dur > 0.0 && p.pos / p.dur < 0.95 => (p.dur - p.pos) / 60.0,
        _ => minutes,
    };
    let ends = shape::ends_at(left, now);
    if r.note != ends.as_str() {
        r.note = ends.into();
        m.set_row_data(at, r);
    }
    let x = with(|d| d.features.get(at).cloned()).unwrap_or_default();
    f.set_feature_overview(x.overview.clone().into());
    // the caps line names who made it; this one, who's in it
    let leads = with(|d| d.leads.get(&id).cloned()).unwrap_or_default();
    f.set_feature_credit(match leads.as_slice() {
        [] => String::new(),
        [a] => format!("With {a}"),
        [a, b] => format!("With {a} and {b}"),
        [a, b, c, ..] => format!("With {a}, {b} and {c}"),
    }.into());
    let where_ = if !library::files_for(id).is_empty() {
        "It's in your folders.".to_string()
    } else if with(|d| d.archive.get(&id).is_some_and(|s| !s.is_empty())) {
        "Free to watch, from the Internet Archive.".to_string()
    } else {
        "Open it to see where it's streaming.".to_string()
    };
    f.set_feature_where(where_.into());
}

/// Fetch films' details (a week's copy is fine) for their runtimes and
/// directors, then `done`.
pub(crate) fn details_for(ids: Vec<i64>, done: impl FnOnce() + 'static) {
    let want: Vec<i64> = ids.into_iter().filter(|id| with(|d| !d.runtimes.contains_key(id))).collect();
    if want.is_empty() {
        done();
        return;
    }
    pool::bg(
        move || {
            want.into_iter()
                .filter_map(|id| tmdb::get(&format!("/movie/{id}"), &[("append_to_response", "credits")], tmdb::WEEK).ok().map(|v| (id, v)))
                .collect::<Vec<_>>()
        },
        move |got| {
            for (id, v) in got {
                store::remember(id, library::brief_of(&v));
                let d = shape::details(&v);
                let maker = shape::directors(&d.crew);
                let leads = d.cast.iter().take(3).map(|p| p.name.clone()).collect();
                with(|x| {
                    x.runtimes.insert(id, d.runtime);
                    x.makers.insert(id, maker);
                    x.leads.insert(id, leads);
                    x.known.entry(id).or_insert_with(|| d.film.clone());
                });
            }
            done();
        },
    );
}

pub(crate) fn known_or_brief(id: i64) -> F {
    if let Some(f) = with(|d| d.known.get(&id).cloned()) {
        return f;
    }
    let b = store::brief(id).unwrap_or_default();
    F { id, title: b.title, year: b.year, poster: b.poster, still: b.still, ..Default::default() }
}

/// What's free to watch here: the Archive's most watched free films, each
/// matched to its film on TMDB. Asked once a run (each match is kept a month).
fn free_films() {
    if with(|d| d.free_asked) || !store::read(|d| d.archive) {
        return;
    }
    with(|d| d.free_asked = true);
    fl().set_free_loading(true);
    let this = this_year();
    pool::bg(
        move || -> Vec<(F, String)> {
            let mut out = Vec::new();
            let Ok(docs) = tmdb::cached("ia:popular:1", tmdb::WEEK, || {
                ia::popular(1).map(|d| Value::Array(d.into_iter().map(|x| json!({"id": x.id, "title": x.title, "year": x.year, "minutes": x.minutes, "licence": x.licence})).collect()))
            }) else {
                return out;
            };
            for d in docs.as_array().cloned().unwrap_or_default() {
                if out.len() >= 12 {
                    break;
                }
                let (title, year) = (d.s("title").to_string(), d.i("year").unwrap_or(0));
                if year == 0 || !ia::free(d.s("licence"), year as i32, this) {
                    continue;
                }
                let y = year.to_string();
                let Ok(v) = tmdb::get("/search/movie", &[("query", &title), ("year", &y)], tmdb::MONTH) else { continue };
                let films = shape::films(&v);
                let Some(f) = films.into_iter().find(|f| shape::same_title(&f.title, &title) || shape::same_title(&f.original, &title)) else { continue };
                // a short isn't the feature-length film we'd want here
                let minutes = d.f("minutes").unwrap_or(0.0);
                if minutes > 0.0 && minutes < 40.0 {
                    continue;
                }
                if f.still.is_empty() || out.iter().any(|(x, _): &(F, String)| x.id == f.id) {
                    continue;
                }
                out.push((f, d.s("id").to_string()));
            }
            out
        },
        |got| {
            fl().set_free_loading(false);
            let films: Vec<F> = got.iter().map(|(f, _)| f.clone()).collect();
            remember_films(&films);
            with(|d| {
                for (f, item) in &got {
                    d.archive.insert(f.id, item.clone());
                }
                d.free = films;
            });
            let ids: Vec<i64> = got.iter().map(|(f, _)| f.id).collect();
            lay_tonight();
            details_for(ids, marks_changed);
        },
    );
}

// ── keys ────────────────────────────────────────────────────────────────────

pub fn key(text: &str) -> bool {
    let page = ui().global::<crate::Nav>().get_page();
    match text {
        "/" => {
            let f = fl();
            if page != "films-search" {
                nav::go("films-search");
            }
            f.set_focus_search(f.get_focus_search() + 1);
            true
        }
        "1" => {
            nav::go("films");
            true
        }
        "2" => {
            nav::go("films-calendar");
            true
        }
        "3" => {
            nav::go("films-years");
            true
        }
        "4" => {
            nav::go("films-list");
            true
        }
        "5" => {
            nav::go("films-search");
            true
        }
        "r" => {
            refresh();
            true
        }
        _ if page == "film" => title::key(text),
        "h" | "l" if page == "films-years" => {
            lists::step_year(if text == "h" { -1 } else { 1 });
            true
        }
        "h" | "l" if page == "films-calendar" => {
            lists::cal_step(if text == "h" { -1 } else { 1 });
            true
        }
        "h" | "l" if page == "films" => {
            let by = if text == "h" { -1 } else { 1 };
            fl().invoke_step_feature(by);
            true
        }
        _ => false,
    }
}

// ── Saved ───────────────────────────────────────────────────────────────────

/// A film as Saved keeps it.
pub(crate) fn saved_item(f: &F) -> Value {
    // "1968 · George A. Romero" under its title (the year alone off the main thread)
    let maker = with(|d| d.makers.get(&f.id).cloned()).filter(|m| !m.is_empty());
    let source = match maker {
        Some(m) if !f.year.is_empty() => format!("{} · {m}", f.year),
        Some(m) => m,
        None => f.year.clone(),
    };
    json!({
        "id": format!("tmdb:movie:{}", f.id),
        "platform": "tmdb",
        "title": f.title,
        "url": format!("https://www.themoviedb.org/movie/{}", f.id),
        "thumbnail": poster_url(&f.poster),
        "source": source,
        "published_at": 0,
        "extra": { "kind": "film", "tmdb_id": f.id, "year": f.year, "description": f.overview, "still": still_url(&f.still) }
    })
}

pub fn saved_changed(id: &str) {
    title::saved_changed(id);
}

/// Saved opens a film here.
pub fn open_saved(item: &Value) -> bool {
    let id = item.at("extra").i("tmdb_id").or_else(|| item.s("id").strip_prefix("tmdb:movie:").and_then(|n| n.parse().ok()));
    match id {
        Some(id) if id > 0 => {
            nav::go(&format!("film:{id}"));
            true
        }
        _ => false,
    }
}

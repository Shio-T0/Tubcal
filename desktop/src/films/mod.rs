//! Films reads a movie catalogue (`movie_api`), Wikipedia and Wikidata
//! (`wiki`, `lookup`), the Internet Archive (`ia`) and your folders (`library`).
//! Watch history and lists are kept on this computer (`store`).
//!
//! Positive ids are Wikidata items. Catalogue titles use negative IMDb numbers.
//!
//! Routes: `films` (tonight), `films-calendar`, `films-years`, `films-list`
//! (`films-list:<shelf>`), `films-search`, `film:<id>`, `film-person:<id>`,
//! `film-set:<series|company|genre|about>:<id>`.

pub mod ia;
pub mod library;
mod lists;
pub mod lookup;
mod movie_api;
mod people;
pub mod prefs;
pub mod shape;
pub mod store;
mod title;
pub mod watch;
pub mod wiki;

use crate::api::Get;
use crate::images::{self, Size};
use crate::{Films, fmt, nav, pool, toast, ui};
use chrono::Datelike;
use serde_json::{Value, json};
use shape::{Facts, Film as F};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

/// The picture a film shows wide: a still of it, or its poster set on a
/// blur of itself (`images` makes that from the address).
pub fn still_of(f: &F) -> String {
    if !f.still.is_empty() {
        f.still.clone()
    } else if !f.poster.is_empty() {
        format!("wide:{}", f.poster)
    } else {
        String::new()
    }
}

#[derive(Default)]
pub(crate) struct Data {
    pub ready: bool,
    /// Every film seen in any list, by id.
    pub known: HashMap<i64, F>,
    /// A film's few facts (its length, who directed it, its kinds).
    pub facts: HashMap<i64, Facts>,
    /// What plays here: a film's Archive item ("" = looked, none).
    pub archive: HashMap<i64, String>,
    // tonight
    pub features: Vec<F>,
    pub trending: Vec<F>,
    pub tonight_token: u64,
    pub free: Vec<F>,
    pub free_asked: bool,
    pub lately: Vec<F>,
    pub lately_here: bool,
    pub chart: Vec<(F, i64)>,
    pub tonight_at: i64,
    /// Who it stars, and the start of its article, for tonight's films.
    pub leads: HashMap<i64, Vec<String>>,
    pub intros: HashMap<i64, String>,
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

/// Where you are, as a Wikidata item (0: a country not listed).
pub(crate) fn region_item() -> i64 {
    prefs::region_item(&region()).unwrap_or(0)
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
    store::listed(id)
}

pub(crate) fn my_rating(id: i64) -> f64 {
    store::rating(id)
}

pub(crate) fn minutes_of(id: i64) -> i64 {
    with(|d| d.facts.get(&id).map(|f| f.minutes).filter(|m| *m > 0).or_else(|| d.known.get(&id).map(|f| f.minutes).filter(|m| *m > 0)))
        .or_else(|| store::brief(id).map(|b| b.runtime).filter(|m| *m > 0))
        .unwrap_or(0)
}

/// Who directed it, as far as is known yet.
pub(crate) fn maker_of(id: i64) -> String {
    with(|d| {
        d.facts
            .get(&id)
            .map(|f| shape::names(&f.directors.iter().take(2).cloned().collect::<Vec<_>>()))
            .filter(|m| !m.is_empty())
            .or_else(|| d.known.get(&id).map(|f| f.maker.clone()).filter(|m| !m.is_empty()))
    })
    .or_else(|| store::brief(id).map(|b| b.director).filter(|s| !s.is_empty()))
    .unwrap_or_default()
}

pub(crate) fn year_of(f: &F) -> String {
    if !f.year.is_empty() {
        return f.year.clone();
    }
    with(|d| d.facts.get(&f.id).map(|x| x.year.clone())).filter(|y| !y.is_empty()).or_else(|| store::brief(f.id).map(|b| b.year)).unwrap_or_default()
}

pub(crate) fn progress_of(id: i64) -> f64 {
    match store::place(id) {
        Some(p) if p.dur > 0.0 && p.pos / p.dur < 0.95 => (p.pos / p.dur).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// Its kinds in words: "Comedy, Drama".
pub(crate) fn genre_words(id: i64, own: &[String], most: usize) -> String {
    let g: Vec<String> = if own.is_empty() { with(|d| d.facts.get(&id).map(|f| f.genres.clone()).unwrap_or_default()) } else { own.to_vec() };
    let mut out: Vec<String> = Vec::new();
    for x in g.iter().map(|x| shape::genre_word(x)).filter(|x| !x.is_empty()) {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out.truncate(most);
    out.join(", ")
}

/// A film as the pages draw it. `note` is the third line.
pub(crate) fn row(f: &F, note: String) -> crate::Film {
    let id = f.id;
    let minutes = minutes_of(id);
    let maker = maker_of(id);
    let line = match (maker.is_empty(), minutes) {
        (false, mm) if mm > 0 => format!("{maker} · {}", shape::runtime(mm)),
        (false, _) => maker,
        (true, mm) if mm > 0 => format!("{} · {}", genre_words(id, &f.genres, 1), shape::runtime(mm)).trim_start_matches(" · ").to_string(),
        _ => genre_words(id, &f.genres, 2),
    };
    let poster = f.poster.clone();
    let still = still_of(f);
    crate::Film {
        id: id as i32,
        title: f.title.clone().into(),
        year: year_of(f).into(),
        line: line.into(),
        note: note.into(),
        poster: images::get(&poster, Size::Thumb),
        poster_url: poster.into(),
        still: images::get(&still, Size::Large),
        still_url: still.into(),
        stars: shape::stars(if f.mine > 0.0 { f.mine } else { my_rating(id) }).into(),
        watched: store::watched(id),
        listed: listed(id),
        plays: plays(id),
        progress: progress_of(id) as f32,
        rank: 0,
        minutes: minutes as i32,
        route: Default::default(),
    }
}

pub(crate) fn apply_picture(row: &mut crate::Film, url: &str, img: &Image) -> bool {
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

/// Films as rows, with a note each.
pub(crate) fn rows_of(films: &[F], note: impl Fn(&F) -> String) -> Vec<crate::Film> {
    films.iter().map(|f| row(f, note(f))).collect()
}

/// Facts came in: every film on screen gets its maker, length and year.
pub(crate) fn relines() {
    MODELS.with(|ms| {
        for w in ms.borrow().iter() {
            let Some(m) = w.upgrade() else { continue };
            for i in 0..m.row_count() {
                let Some(mut r) = m.row_data(i) else { continue };
                let id = r.id as i64;
                if id <= 0 || !r.route.is_empty() {
                    continue;
                }
                let Some(x) = with(|d| d.known.get(&id).cloned()) else { continue };
                let fresh = row(&x, String::new());
                if r.line != fresh.line || r.minutes != fresh.minutes || (r.year.is_empty() && !fresh.year.is_empty()) {
                    r.line = fresh.line;
                    r.minutes = fresh.minutes;
                    if r.year.is_empty() {
                        r.year = fresh.year;
                    }
                    m.set_row_data(i, r);
                }
            }
        }
    });
}

/// Something about you changed (watched, a rating, your watchlist, a file):
/// every list on screen shows it.
pub(crate) fn marks_changed() {
    MODELS.with(|ms| {
        for w in ms.borrow().iter() {
            let Some(m) = w.upgrade() else { continue };
            for i in 0..m.row_count() {
                let Some(mut r) = m.row_data(i) else { continue };
                let id = r.id as i64;
                if !r.route.is_empty() {
                    continue;
                }
                let (watched, listed, plays, progress) = (store::watched(id), listed(id), plays(id), progress_of(id) as f32);
                let stars: slint::SharedString = shape::stars(my_rating(id)).into();
                if r.watched != watched || r.listed != listed || r.plays != plays || (r.progress - progress).abs() > 0.001 || r.stars != stars {
                    r.watched = watched;
                    r.listed = listed;
                    r.plays = plays;
                    r.progress = progress;
                    r.stars = stars;
                    m.set_row_data(i, r);
                }
            }
        }
    });
    side();
}

/// Films seen in a list, kept to draw them elsewhere (what's known of each
/// is merged: a list without posters doesn't take one away).
pub(crate) fn remember_films(films: &[F]) {
    with(|d| {
        for f in films {
            if f.id < 0 {
                // A catalogue page provides a complete snapshot, including
                // corrected titles, runtimes and artwork after a refresh.
                d.known.insert(f.id, f.clone());
                continue;
            }
            match d.known.get_mut(&f.id) {
                Some(k) => {
                    for (mine, theirs) in [(&mut k.poster, &f.poster), (&mut k.still, &f.still), (&mut k.year, &f.year), (&mut k.wiki, &f.wiki), (&mut k.maker, &f.maker), (&mut k.date, &f.date)] {
                        if mine.is_empty() && !theirs.is_empty() {
                            *mine = theirs.clone();
                        }
                    }
                    if k.overview.len() < f.overview.len() {
                        k.overview = f.overview.clone();
                    }
                    if k.minutes == 0 {
                        k.minutes = f.minutes;
                    }
                }
                None => {
                    d.known.insert(f.id, f.clone());
                }
            }
        }
    });
}

/// What's kept about a film for the diary and the lists, from what's known.
pub(crate) fn brief_of(f: &F) -> store::Brief {
    store::Brief {
        title: f.title.clone(),
        year: year_of(f),
        poster: f.poster.clone(),
        still: f.still.clone(),
        runtime: minutes_of(f.id),
        director: maker_of(f.id),
        genres: f.genres.clone(),
        wiki: f.wiki.clone(),
    }
}

// ── starting ────────────────────────────────────────────────────────────────

pub fn init() {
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
    f.set_state("ready".into());
}

/// The server answers: read your folders.
pub fn start() {
    with(|d| d.ready = true);
    side();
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

pub fn show(route: &str, again: bool) {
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
    wiki::expire("");
    with(|d| {
        d.tonight_at = 0;
        d.free_asked = false;
    });
    fl().set_refreshing(true);
    let any = store::read(|d| !d.folders.is_empty());
    if any {
        scan_folders(false);
    }
    let route = nav::current();
    show(&route, true);
    slint::Timer::single_shot(std::time::Duration::from_millis(1500), || fl().set_refreshing(false));
}

// ── your lists ──────────────────────────────────────────────────────────────

/// On or off your watchlist. `on`: None flips it.
pub(crate) fn toggle_watchlist(id: i64, on: Option<bool>) {
    let was = listed(id);
    let now = on.unwrap_or(!was);
    if was == now || id == 0 {
        return;
    }
    let f = known_or_brief(id);
    store::remember(id, brief_of(&f));
    store::set_listed("watchlist", id, now, fmt::now());
    marks_changed();
    title::marks_changed(id);
    lists::lists_changed();
    if on.is_none() {
        let undo = move || {
            store::set_listed("watchlist", id, was, fmt::now());
            marks_changed();
            title::marks_changed(id);
            lists::lists_changed();
        };
        toast::offer(if now { "On your watchlist" } else { "Off your watchlist" }, "Undo", undo);
    }
}

// ── your folders ────────────────────────────────────────────────────────────

pub(crate) fn scan_folders(say: bool) {
    prefs::scanning(true);
    pool::bg(library::scan, move |(n, unknown)| {
        prefs::scanning(false);
        prefs::folders_shown();
        // the films found need their facts, for their lengths
        let ids: Vec<i64> = store::read(|d| {
            let mut v: Vec<i64> = d.files.iter().map(|f| f.id).filter(|id| *id > 0).collect();
            v.sort_unstable();
            v.dedup();
            v
        });
        details_for(ids, || {
            marks_changed();
            lists::folder_changed();
        });
        marks_changed();
        lists::folder_changed();
        if say {
            toast::say(&match (n, unknown) {
                (0, _) => "No films in those folders".to_string(),
                (n, 0) => format!("{} found", films_word(n)),
                (n, u) => format!("{n} films found; Wikipedia couldn't place {u}"),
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
    let w: Vec<F> = lists::watchlist_films().into_iter().filter(|f| !store::watched(f.id)).take(12).collect();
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
    let token = with(|d| {
        d.tonight_at = fmt::now();
        d.tonight_token += 1;
        d.tonight_token
    });
    if f.get_features().row_count() == 0 {
        f.set_tonight_loading(true);
    }
    f.set_error("".into());
    f.set_catalogue_error("".into());
    lay_tonight();
    // Catalogue results can be shown while Wikimedia is still loading.
    pool::bg(
        movie_api::trending,
        move |result| {
            if with(|d| d.tonight_token) != token {
                return;
            }
            match result {
                Ok(mut films) => {
                    films.truncate(14);
                    remember_films(&films);
                    if !films.is_empty() {
                        lists::catalogue_ready();
                        fl().set_tonight_loading(false);
                        fl().set_error("".into());
                    }
                    with(|d| d.trending = films);
                    lay_tonight();
                }
                Err(e) => fl().set_catalogue_error(e.into()),
            }
        },
    );
    let country = prefs::region_item(&region());
    pool::bg(
        move || -> Result<(Vec<(F, i64)>, Vec<F>, bool), String> {
            let chart = lookup::most_read()?;
            // what came out these four weeks: here, else anywhere
            let today = chrono::Local::now().date_naive();
            let from = today - chrono::Duration::days(28);
            let mut here = country.is_some();
            let mut lately = match country {
                Some(c) => lookup::coming(from, today, Some(c)).unwrap_or_default(),
                None => Vec::new(),
            };
            if lately.len() < 4 {
                here = false;
                lately = lookup::coming(from, today, None).unwrap_or_default();
            }
            let mut lately: Vec<F> = lately.into_iter().map(|(_, f)| f).filter(|f| !f.poster.is_empty()).collect();
            lately.sort_by(|a, b| b.fame.cmp(&a.fame));
            lately.truncate(14);
            Ok((chart, lately, here))
        },
        move |res| {
            if with(|d| d.tonight_token) != token {
                return;
            }
            let f = fl();
            f.set_tonight_loading(false);
            match res {
                Ok((chart, lately, here)) => {
                    remember_films(&chart.iter().map(|x| x.0.clone()).collect::<Vec<_>>());
                    remember_films(&lately);
                    with(|d| {
                        d.chart = chart;
                        d.lately = lately;
                        d.lately_here = here;
                    });
                    lay_tonight();
                }
                Err(e) => {
                    if with(|d| d.trending.is_empty()) {
                        f.set_error(e.into());
                    }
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
    // then the catalogue, what's free here and the week's most read
    let watchlist = lists::watchlist_films();
    let mut pool_of: Vec<F> = watchlist.iter().filter(|x| !store::watched(x.id) && !x.poster.is_empty()).cloned().collect();
    let from_list = !pool_of.is_empty();
    let trending = with(|d| d.trending.clone());
    f.set_trending(model(rows_of(&trending, |_| String::new())));
    if pool_of.is_empty() {
        pool_of = trending.iter().filter(|x| !store::watched(x.id) && (!x.poster.is_empty() || !x.still.is_empty())).cloned().collect();
    }
    if pool_of.is_empty() {
        pool_of = with(|d| d.free.iter().filter(|x| !store::watched(x.id) && !x.poster.is_empty()).cloned().collect());
    }
    if pool_of.is_empty() {
        pool_of = with(|d| d.chart.iter().map(|x| x.0.clone()).filter(|x| !x.poster.is_empty()).take(10).collect());
    }
    pool_of.sort_by_key(|x| day_hash(x.id));
    pool_of.truncate(5);
    let same = with(|d| d.features == pool_of) && f.get_features().row_count() == pool_of.len();
    if !same {
        with(|d| d.features = pool_of.clone());
        f.set_features(model(rows_of(&pool_of, |_| String::new())));
        if f.get_feature_at() as usize >= pool_of.len() {
            f.set_feature_at(0);
        }
    }
    f.set_feature_why(if from_list { "From your watchlist" } else { "" }.into());
    feature_words();
    // tonight's films in full: who's in them, the start of their articles
    features_in_full(pool_of);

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
    let listed: Vec<F> = watchlist.iter().filter(|x| !store::watched(x.id)).take(14).cloned().collect();
    f.set_listed(model(rows_of(&listed, |_| String::new())));
    let mut seen = HashSet::new();
    let folder: Vec<F> = store::read(|d| d.files.iter().filter(|x| x.id > 0 && seen.insert(x.id)).map(|x| x.id).take(14).collect::<Vec<_>>())
        .into_iter()
        .map(known_or_brief)
        .collect();
    f.set_folder(model(rows_of(&folder, |_| "On this computer".into())));
    let this = this_year();
    let (lately, here) = with(|d| (d.lately.clone(), d.lately_here));
    f.set_lately_title(if here { format!("Out lately in {}", prefs::region_name(&region())) } else { "Out lately".to_string() }.into());
    f.set_lately(model(rows_of(&lately, |x| if x.date.is_empty() { String::new() } else { format!("Out {}", shape::day(&x.date, this)) })));
    let chart: Vec<(F, i64)> = with(|d| d.chart.iter().take(10).cloned().collect());
    let mut chart_rows: Vec<crate::Film> = chart.iter().map(|(x, n)| row(x, format!("{} readings", fmt::count(*n)))).collect();
    for (i, r) in chart_rows.iter_mut().enumerate() {
        r.rank = i as i32 + 1;
    }
    let more = chart_rows.split_off(chart_rows.len().min(5));
    f.set_chart(model(chart_rows));
    f.set_chart_more(model(more));
    side();
    // and the facts of the rest, for the lines under them
    let mut rest: Vec<i64> = going.iter().chain(&free).chain(&listed).chain(&lately).chain(chart.iter().map(|x| &x.0)).chain(&folder).map(|x| x.id).collect();
    rest.sort_unstable();
    rest.dedup();
    details_for(rest, relines);
}

/// Who tonight's films star and how their articles start (a record and an
/// intro each, kept a day).
fn features_in_full(films: Vec<F>) {
    let want: Vec<F> = films.into_iter().filter(|x| x.id > 0 && with(|d| !d.leads.contains_key(&x.id))).collect();
    if want.is_empty() {
        return;
    }
    pool::bg(
        move || {
            let titles: Vec<String> = want.iter().map(|f| f.wiki.clone()).filter(|t| !t.is_empty()).collect();
            let intros = lookup::intros(&titles);
            let mut out = Vec::new();
            for f in &want {
                let intro = intros.get(&f.wiki).cloned().unwrap_or_default();
                let leads: Vec<String> = match lookup::record(f.id) {
                    Ok(e) => {
                        let ids: Vec<i64> = shape::items(&e, "P161").into_iter().take(16).collect();
                        let names = lookup::labels(&ids);
                        let mut cast: Vec<String> = ids.iter().filter_map(|i| names.get(i)).map(|l| l.name.clone()).filter(|n| !n.is_empty()).collect();
                        // as its article bills them
                        shape::by_mention(&mut cast, &intro, |n| n.as_str());
                        cast.truncate(3);
                        cast
                    }
                    Err(_) => Vec::new(),
                };
                out.push((f.id, leads, intro));
            }
            out
        },
        |got| {
            with(|d| {
                for (id, leads, intro) in got {
                    d.leads.insert(id, leads);
                    if !intro.is_empty() {
                        d.intros.insert(id, intro);
                    }
                }
            });
            feature_words();
        },
    );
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
    let fits = lists::watchlist_films()
        .into_iter()
        .filter(|x| !store::watched(x.id))
        .filter(|x| {
            let m = minutes_of(x.id);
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
    let x = with(|d| d.features.get(at).cloned()).unwrap_or_default();
    let fresh = row(&x, String::new());
    if r.note != ends.as_str() || r.minutes != fresh.minutes || r.line != fresh.line {
        r.note = ends.into();
        r.minutes = fresh.minutes;
        r.line = fresh.line;
        m.set_row_data(at, r);
    }
    let intro = with(|d| d.intros.get(&id).cloned()).unwrap_or_else(|| x.overview.clone());
    f.set_feature_overview(first_paragraphs(&intro, 1).into());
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
        "Open it to see where it might be streaming.".to_string()
    };
    f.set_feature_where(where_.into());
}

/// The first `n` paragraphs of a text.
pub(crate) fn first_paragraphs(text: &str, n: usize) -> String {
    text.split("\n").map(str::trim).filter(|p| !p.is_empty()).take(n).collect::<Vec<_>>().join("\n\n")
}

/// Fetch films' facts (a week's copy is fine) for their lengths, directors
/// and years, then `done`.
pub(crate) fn details_for(ids: Vec<i64>, done: impl FnOnce() + 'static) {
    let want: Vec<i64> = ids.into_iter().filter(|id| *id > 0 && with(|d| !d.facts.contains_key(id))).collect();
    if want.is_empty() {
        done();
        return;
    }
    pool::bg(
        move || lookup::facts(&want),
        move |got| {
            with(|x| {
                for (id, f) in got {
                    if let Some(k) = x.known.get_mut(&id) {
                        if k.year.is_empty() {
                            k.year = f.year.clone();
                        }
                        if k.wiki.is_empty() {
                            k.wiki = f.wiki.clone();
                        }
                    }
                    x.facts.insert(id, f);
                }
            });
            // what's kept of the films you've touched, for the diary
            let touched: Vec<i64> = store::read(|d| d.watched.keys().chain(d.places.keys()).copied().chain(d.watchlist.iter().map(|m| m.id)).collect());
            for id in touched {
                if let Some(f) = with(|d| d.known.get(&id).cloned()) {
                    store::remember(id, brief_of(&f));
                }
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
    F { id, title: b.title, year: b.year, poster: b.poster, still: b.still, wiki: b.wiki, maker: b.director, minutes: b.runtime, genres: b.genres, ..Default::default() }
}

/// What's free to watch here: the Archive's most watched free films, each
/// matched to its film (by Wikidata's link to the item, else by its title
/// and year). Asked once a run (each match is kept a month).
fn free_films() {
    if with(|d| d.free_asked) || !store::read(|d| d.archive) {
        return;
    }
    with(|d| d.free_asked = true);
    fl().set_free_loading(true);
    let this = this_year();
    let country = region_item();
    pool::bg(
        move || -> Vec<(F, String)> {
            let mut out = Vec::new();
            let Ok(docs) = wiki::cached("ia:popular:1", wiki::WEEK, || {
                ia::popular(1).map(|d| Value::Array(d.into_iter().map(|x| json!({"id": x.id, "title": x.title, "year": x.year, "minutes": x.minutes, "licence": x.licence})).collect()))
            }) else {
                return out;
            };
            let docs: Vec<Value> = docs
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|d| {
                    let year = d.i("year").unwrap_or(0);
                    // a short isn't the feature-length film wanted here
                    let minutes = d.f("minutes").unwrap_or(0.0);
                    year > 0 && ia::free(d.s("licence"), year as i32, this) && !(minutes > 0.0 && minutes < 40.0)
                })
                .collect();
            let tied = lookup::films_of_archive(&docs.iter().map(|d| d.s("id").to_string()).collect::<Vec<_>>());
            let mut asked = 0;
            let mut found: Vec<(F, String)> = Vec::new();
            for d in docs {
                if found.len() >= 24 {
                    break;
                }
                let iid = d.s("id").to_string();
                let film = match tied.get(&iid) {
                    Some(id) => lookup::films_of_items(&[*id]).ok().and_then(|v| v.into_iter().next()),
                    None if asked < 16 => {
                        asked += 1;
                        let key = format!("ia:place:{iid}");
                        let (title, year) = (d.s("title").to_string(), d.i("year").unwrap_or(0) as i32);
                        let v = wiki::cached(&key, wiki::MONTH, || {
                            Ok(match lookup::place(&title, year)? {
                                Some(f) => json!({ "id": f.id }),
                                None => Value::Null,
                            })
                        })
                        .unwrap_or(Value::Null);
                        v.i("id").and_then(|id| lookup::films_of_items(&[id]).ok()).and_then(|v| v.into_iter().next())
                    }
                    None => None,
                };
                let Some(mut f) = film else { continue };
                if f.poster.is_empty() || found.iter().any(|(x, _): &(F, String)| x.id == f.id) {
                    continue;
                }
                // the Archive knows how long its copy runs
                if f.minutes == 0 {
                    f.minutes = d.f("minutes").unwrap_or(0.0).round() as i64;
                }
                found.push((f, iid));
            }
            // only the films Wikidata says may be shown freely: an upload's
            // own "public domain" proves nothing
            let ids: Vec<i64> = found.iter().map(|(f, _)| f.id).collect();
            let Ok(free) = lookup::free_to_show(&ids, country, this) else { return out };
            out.extend(found.into_iter().filter(|(f, _)| free.contains_key(&f.id)).take(12));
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

pub(crate) fn saved_id(id: i64) -> String {
    if let Some(imdb) = movie_api::imdb(id) {
        return format!("imdb:film:{imdb}");
    }
    format!("wikidata:film:Q{id}")
}

pub(crate) fn film_url(f: &F) -> String {
    if let Some(imdb) = movie_api::imdb(f.id) {
        format!("https://www.imdb.com/title/{imdb}/")
    } else if f.wiki.is_empty() {
        format!("https://www.wikidata.org/wiki/Q{}", f.id)
    } else {
        shape::article_url(&f.wiki)
    }
}

/// A film as Saved keeps it.
pub(crate) fn saved_item(f: &F) -> Value {
    // "1968 · George A. Romero" under its title
    let maker = maker_of(f.id);
    let year = year_of(f);
    let source = match (maker.is_empty(), year.is_empty()) {
        (false, false) => format!("{year} · {maker}"),
        (false, true) => maker,
        _ => year.clone(),
    };
    json!({
        "id": saved_id(f.id),
        "platform": if f.id < 0 { "imdb" } else { "wikidata" },
        "title": f.title,
        "url": film_url(f),
        "thumbnail": f.poster,
        "source": source,
        "published_at": 0,
        "extra": { "kind": "film", "film_id": f.id, "wiki": f.wiki, "year": year, "description": f.overview, "still": f.still }
    })
}

pub fn saved_changed(id: &str) {
    title::saved_changed(id);
}

/// Saved opens a film here (one saved when the room read TMDB is looked up
/// by its TMDB number).
pub fn open_saved(item: &Value) -> bool {
    let extra = item.at("extra");
    if let Some(id) = item.s("id").strip_prefix("imdb:film:").and_then(movie_api::film_id) {
        nav::go(&format!("film:{id}"));
        return true;
    }
    if let Some(id) = extra.i("film_id").filter(|i| *i > 0).or_else(|| item.s("id").strip_prefix("wikidata:film:").map(shape::qid).filter(|i| *i > 0)) {
        nav::go(&format!("film:{id}"));
        return true;
    }
    let tmdb = extra.i("tmdb_id").or_else(|| item.s("id").strip_prefix("tmdb:movie:").and_then(|n| n.parse().ok()));
    match tmdb {
        Some(t) if t > 0 => {
            pool::bg(
                move || lookup::item_for_tmdb(t),
                |res| match res {
                    Some(id) => nav::go(&format!("film:{id}")),
                    None => toast::bad("Wikidata doesn't know which film that is."),
                },
            );
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod catalogue_test;

//! The room's other pages: the release calendar, the decades, your films and
//! search.

use super::shape::{self, Film as F};
use super::watch::{self, Source};
use super::{details_for, fl, known_or_brief, library, minutes_of, model, model_rc, region, remember_films, row, rows_of, store, this_year, tmdb, with};
use crate::images::{self, Size};
use crate::{Choice, DiaryLine, DiaryMonth, FilmBar, FilmDay, FilmPerson, FilmYear, FolderFile, Stat, fmt, nav, pool, ui};
use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Default)]
struct Lists {
    cal_key: String,
    cal_token: u64,
    // the decades
    year_key: String,
    year_page: i64,
    year_pages: i64,
    year_model: Option<Rc<VecModel<crate::Film>>>,
    year_token: u64,
    // search
    find_key: String,
    find_page: i64,
    find_pages: i64,
    find_total: i64,
    found: Option<Rc<VecModel<crate::Film>>>,
    found_people: Option<Rc<VecModel<FilmPerson>>>,
    found_sets: Option<Rc<VecModel<crate::Film>>>,
    find_token: u64,
    genres: Vec<i64>,
}

thread_local! {
    static L: RefCell<Lists> = RefCell::new(Lists::default());
}

fn lw<R>(f: impl FnOnce(&mut Lists) -> R) -> R {
    L.with(|l| f(&mut l.borrow_mut()))
}

fn page() -> String {
    ui().global::<crate::Nav>().get_page().to_string()
}

pub fn init() {
    let f = fl();
    // where you were, last time
    let v = |k: &str, d: &str| {
        let s = store::view(k);
        if s.is_empty() { d.to_string() } else { s }
    };
    f.set_cal_kind(v("cal_kind", "cinema").into());
    f.set_decade(v("decade", "1960").parse().unwrap_or(1960));
    f.set_year(v("year", "0").parse().unwrap_or(0));
    f.set_year_sort(v("year_sort", "popular").into());
    f.set_shelf(v("shelf", "watchlist").into());
    f.set_shelf_sort(v("shelf_sort", "added").into());
    f.set_shelf_view(v("shelf_view", "sleeves").into());
    f.set_find_sort(v("find_sort", "popular").into());
    f.set_find_length(v("find_length", "any").into());
    f.set_find_from(v("find_from", "").into());
    lw(|l| l.genres = store::view("find_genres").split(',').filter_map(|g| g.parse().ok()).collect());

    f.on_set_cal_kind(|k| {
        fl().set_cal_kind(k.clone());
        store::set_view("cal_kind", &k);
        calendar(false);
    });
    f.on_cal_step(cal_step);
    f.on_pick_decade(|y| {
        let f = fl();
        f.set_decade(y);
        f.set_year(0);
        store::set_view("decade", &y.to_string());
        store::set_view("year", "0");
        decades(false);
    });
    f.on_pick_year(|y| {
        fl().set_year(y);
        store::set_view("year", &y.to_string());
        decades(false);
    });
    f.on_set_year_sort(|k| {
        fl().set_year_sort(k.clone());
        store::set_view("year_sort", &k);
        decades(false);
    });
    f.on_more_year(|| {
        let (page, pages) = lw(|l| (l.year_page, l.year_pages));
        if page < pages {
            fetch_year(page + 1);
        }
    });
    f.on_set_shelf(|k| set_shelf(&k));
    f.on_set_shelf_sort(|k| {
        fl().set_shelf_sort(k.clone());
        store::set_view("shelf_sort", &k);
        lay_shelf();
    });
    f.on_set_shelf_view(|k| {
        fl().set_shelf_view(k.clone());
        store::set_view("shelf_view", &k);
    });
    f.on_play_file(play_file);
    f.on_set_find_kind(|k| {
        fl().set_find_kind(k);
        run_search();
    });
    f.on_toggle_genre(|g| {
        let Ok(g) = g.parse::<i64>() else { return };
        let all = lw(|l| {
            if let Some(i) = l.genres.iter().position(|x| *x == g) {
                l.genres.remove(i);
            } else {
                l.genres.push(g);
            }
            l.genres.iter().map(|g| g.to_string()).collect::<Vec<_>>().join(",")
        });
        store::set_view("find_genres", &all);
        lay_genres();
        run_search();
    });
    f.on_set_find_sort(|k| {
        fl().set_find_sort(k.clone());
        store::set_view("find_sort", &k);
        run_search();
    });
    f.on_set_find_length(|k| {
        fl().set_find_length(k.clone());
        store::set_view("find_length", &k);
        run_search();
    });
    f.on_set_find_from(|k| {
        fl().set_find_from(k.clone());
        store::set_view("find_from", &k);
        run_search();
    });
    f.on_more_found(|| {
        let (page, pages) = lw(|l| (l.find_page, l.find_pages));
        if page < pages {
            fetch_found(page + 1);
        }
    });
    lay_shelves();
}

// ── the calendar ────────────────────────────────────────────────────────────

pub fn cal_step(by: i32) {
    let f = fl();
    f.set_cal_offset(if by == 0 { 0 } else { f.get_cal_offset() + by });
    calendar(false);
}

/// "15 – 28 December", "29 December – 11 January".
fn span_words(from: NaiveDate, to: NaiveDate) -> String {
    if from.month() == to.month() {
        format!("{} – {}", from.day(), to.format("%-d %B"))
    } else if from.year() == to.year() {
        format!("{} – {}", from.format("%-d %B"), to.format("%-d %B"))
    } else {
        format!("{} – {}", from.format("%-d %B %Y"), to.format("%-d %B %Y"))
    }
}

pub fn calendar(again: bool) {
    let f = fl();
    let kind = f.get_cal_kind().to_string();
    let offset = f.get_cal_offset();
    let reg = region();
    let key = format!("{kind}:{offset}:{reg}");
    if !again && lw(|l| l.cal_key == key) && (f.get_days().row_count() > 0 || f.get_cal_loading()) {
        return;
    }
    let token = lw(|l| {
        l.cal_key = key;
        l.cal_token += 1;
        l.cal_token
    });
    let today = Local::now().date_naive();
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let from = monday + Duration::weeks(offset as i64 * 2);
    let to = from + Duration::days(13);
    let place = super::prefs::region_name(&reg);
    f.set_cal_label(
        format!("{} · {} {}", span_words(from, to), if kind == "home" { "at home, to stream or buy, in" } else { "in cinemas in" }, place).into(),
    );
    f.set_cal_loading(true);
    f.set_cal_error("".into());
    f.set_days(ModelRc::default());
    let kinds: Vec<i64> = if kind == "home" { vec![4, 5] } else { vec![2, 3] };
    pool::bg(
        move || -> Result<Vec<(NaiveDate, F)>, String> {
            let (a, b) = (from.to_string(), to.to_string());
            let types = kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>().join("|");
            let mut films = Vec::new();
            for page in 1..=3 {
                let p = page.to_string();
                let v = tmdb::get(
                    "/discover/movie",
                    &[
                        ("region", &reg),
                        ("with_release_type", &types),
                        ("release_date.gte", &a),
                        ("release_date.lte", &b),
                        ("sort_by", "popularity.desc"),
                        ("include_adult", "false"),
                        ("page", &p),
                    ],
                    tmdb::DAY,
                )?;
                films.extend(shape::films(&v).into_iter().filter(|f| !f.poster.is_empty() || !f.still.is_empty()));
                let (at, total) = shape::pages(&v);
                if at >= total {
                    break;
                }
            }
            let mut out = Vec::new();
            for f in films {
                // the day it comes out here, from its release dates
                let dates = tmdb::get(&format!("/movie/{}/release_dates", f.id), &[], tmdb::WEEK).unwrap_or_default();
                let day = match shape::regional_dates(&dates, &reg, &kinds) {
                    Some(days) => days.into_iter().find(|d| *d >= from && *d <= to),
                    None => NaiveDate::parse_from_str(&f.date, "%Y-%m-%d").ok().filter(|d| *d >= from && *d <= to),
                };
                if let Some(d) = day {
                    out.push((d, f));
                }
            }
            Ok(out)
        },
        move |res| {
            if lw(|l| l.cal_token) != token {
                return;
            }
            let f = fl();
            f.set_cal_loading(false);
            match res {
                Ok(found) => {
                    let films: Vec<F> = found.iter().map(|(_, f)| f.clone()).collect();
                    remember_films(&films);
                    let mut by_day: Vec<(NaiveDate, Vec<F>)> = Vec::new();
                    for (d, film) in found {
                        match by_day.iter_mut().find(|(x, _)| *x == d) {
                            Some((_, v)) => v.push(film),
                            None => by_day.push((d, vec![film])),
                        }
                    }
                    by_day.sort_by_key(|(d, _)| *d);
                    let today = Local::now().date_naive();
                    let mut last_month = 0;
                    let this = this_year();
                    let days: Vec<FilmDay> = by_day
                        .into_iter()
                        .map(|(d, films)| {
                            let month = if d.month() != last_month {
                                last_month = d.month();
                                if d.year() == this { d.format("%B").to_string() } else { d.format("%B %Y").to_string() }
                            } else {
                                String::new()
                            };
                            FilmDay {
                                day: d.day().to_string().into(),
                                weekday: d.format("%A").to_string().into(),
                                month: month.into(),
                                today: d == today,
                                past: d < today,
                                films: model(rows_of(&films, |_| String::new())),
                            }
                        })
                        .collect();
                    f.set_days(ModelRc::new(VecModel::from(days)));
                }
                Err(e) => f.set_cal_error(e.into()),
            }
        },
    );
}

// ── the decades ─────────────────────────────────────────────────────────────

/// The year of each film you've watched.
fn years_seen() -> Vec<i32> {
    let ids: Vec<i64> = store::read(|d| d.watched.keys().copied().collect());
    ids.into_iter().filter_map(|id| known_or_brief(id).year.parse::<i32>().ok()).collect()
}

fn lay_ruler() {
    let f = fl();
    let seen = years_seen();
    let this = this_year();
    let decade = f.get_decade();
    let first = 1900;
    let decades: Vec<(i32, usize)> = (first..=this).step_by(10).map(|d| (d, seen.iter().filter(|y| **y >= d && **y < d + 10).count())).collect();
    let most = decades.iter().map(|d| d.1).max().unwrap_or(0).max(1);
    f.set_decades(ModelRc::new(VecModel::from(
        decades
            .iter()
            .map(|(d, n)| FilmYear { year: *d, label: format!("{d}s").into(), short: if d % 100 == 0 { format!("{d}s") } else { format!("’{:02}s", d % 100) }.into(), seen: *n as i32, share: *n as f32 / most as f32 })
            .collect::<Vec<_>>(),
    )));
    let mut years = vec![(0, seen.iter().filter(|y| **y >= decade && **y < decade + 10).count())];
    years.extend((decade..(decade + 10).min(this + 1)).map(|y| (y, seen.iter().filter(|x| **x == y).count())));
    let most = years.iter().skip(1).map(|y| y.1).max().unwrap_or(0).max(1);
    f.set_years(ModelRc::new(VecModel::from(
        years
            .iter()
            .map(|(y, n)| FilmYear {
                year: *y,
                label: if *y == 0 { "All ten".into() } else { y.to_string().into() },
                short: if *y == 0 { "All".into() } else { format!("’{:02}", y % 100).into() },
                seen: *n as i32,
                share: if *y == 0 { 0.0 } else { *n as f32 / most as f32 },
            })
            .collect::<Vec<_>>(),
    )));
}

/// h / l on the decades: the year before or after, into the next decade at the ends.
pub fn step_year(by: i32) {
    let f = fl();
    let (decade, year) = (f.get_decade(), f.get_year());
    let this = this_year();
    let (mut d, mut y) = (decade, if year == 0 { if by > 0 { decade - 1 } else { decade + 10 } } else { year });
    y += by;
    if y < d {
        d -= 10;
    } else if y >= d + 10 {
        d += 10;
    }
    if d < 1900 || y > this {
        return;
    }
    f.set_decade(d);
    f.set_year(y);
    store::set_view("decade", &d.to_string());
    store::set_view("year", &y.to_string());
    decades(false);
}

pub fn decades(again: bool) {
    lay_ruler();
    let f = fl();
    let key = format!("{}:{}:{}", f.get_decade(), f.get_year(), f.get_year_sort());
    if !again && lw(|l| l.year_key == key) && f.get_year_films().row_count() > 0 {
        return;
    }
    let m = model_rc(Vec::new());
    lw(|l| {
        l.year_key = key;
        l.year_page = 0;
        l.year_pages = 1;
        l.year_model = Some(m.clone());
    });
    f.set_year_films(ModelRc::from(m));
    let (decade, year, sort) = (f.get_decade(), f.get_year(), f.get_year_sort().to_string());
    let when = if year > 0 { year.to_string() } else { format!("the {decade}s") };
    f.set_year_line(
        match sort.as_str() {
            "rated" => format!("The best rated films of {when}, by people on TMDB. Only films with enough votes to tell are here."),
            "voted" => format!("The films of {when} the most people on TMDB gave a rating to."),
            _ => format!("The films of {when} people look at most on TMDB, today."),
        }
        .into(),
    );
    fetch_year(1);
}

fn fetch_year(page: i64) {
    let f = fl();
    let (decade, year, sort) = (f.get_decade(), f.get_year(), f.get_year_sort().to_string());
    let (from, to) = if year > 0 { (year, year) } else { (decade, decade + 9) };
    let token = lw(|l| {
        l.year_token += 1;
        l.year_token
    });
    f.set_year_loading(true);
    pool::bg(
        move || -> Result<(Vec<F>, i64, i64), String> {
            let (a, b) = (format!("{from}-01-01"), format!("{to}-12-31"));
            let p = page.to_string();
            let mut params: Vec<(&str, &str)> = vec![
                ("primary_release_date.gte", &a),
                ("primary_release_date.lte", &b),
                ("include_adult", "false"),
                ("page", &p),
            ];
            // the old years have fewer votes to go by
            let enough = if from < 1950 { "60" } else if from < 1980 { "150" } else { "300" };
            match sort.as_str() {
                "rated" => {
                    params.push(("sort_by", "vote_average.desc"));
                    params.push(("vote_count.gte", enough));
                }
                "voted" => params.push(("sort_by", "vote_count.desc")),
                _ => {
                    params.push(("sort_by", "popularity.desc"));
                    params.push(("vote_count.gte", "10"));
                }
            }
            let v = tmdb::get("/discover/movie", &params, tmdb::DAY)?;
            let (at, pages) = shape::pages(&v);
            Ok((shape::films(&v), at.max(page), pages.min(30)))
        },
        move |res| {
            if lw(|l| l.year_token) != token {
                return;
            }
            let f = fl();
            f.set_year_loading(false);
            match res {
                Ok((films, at, pages)) => {
                    remember_films(&films);
                    let Some(m) = lw(|l| {
                        l.year_page = at;
                        l.year_pages = pages;
                        l.year_model.clone()
                    }) else {
                        return;
                    };
                    let start = m.row_count();
                    for (i, film) in films.iter().enumerate() {
                        let mut r = row(film, String::new());
                        r.rank = (start + i + 1) as i32;
                        m.push(r);
                    }
                    f.set_year_more(at < pages);
                    year_stats();
                }
                Err(e) => crate::toast::bad(&e),
            }
        },
    );
}

fn year_stats() {
    let f = fl();
    let (decade, year) = (f.get_decade(), f.get_year());
    let (from, to) = if year > 0 { (year, year) } else { (decade, decade + 9) };
    let seen = years_seen().into_iter().filter(|y| *y >= from && *y <= to).count();
    let listed = with(|d| d.watchlist.iter().filter(|x| x.year.parse::<i32>().is_ok_and(|y| y >= from && y <= to)).count());
    let mut stats = vec![Stat { value: seen.to_string().into(), label: "you've watched".into() }];
    if super::tmdb::signed_in() {
        stats.push(Stat { value: listed.to_string().into(), label: "on your watchlist".into() });
    }
    f.set_year_stats(ModelRc::new(VecModel::from(stats)));
}

// ── your films ──────────────────────────────────────────────────────────────

pub fn shelf(again: bool) {
    lay_shelves();
    lay_shelf();
    if again {
        super::load_account(true);
    }
}

pub fn set_shelf(k: &str) {
    let f = fl();
    f.set_shelf(k.into());
    store::set_view("shelf", k);
    lay_shelf();
}

/// Your account's lists came in, or changed.
pub fn account_changed() {
    lay_shelves();
    if page() == "films-list" {
        lay_shelf();
    }
}

/// Your folders were looked through.
pub fn folder_changed() {
    lay_shelves();
    match page().as_str() {
        "films-list" => lay_shelf(),
        "films" => super::lay_tonight(),
        _ => {}
    }
}

fn lay_shelves() {
    let f = fl();
    let (w, r, fav) = with(|d| (d.watchlist.len(), d.rated.len(), d.favourites.len()));
    let diary = store::read(|d| d.watched.values().map(Vec::len).sum::<usize>());
    let files = store::read(|d| d.files.len());
    let folders = store::read(|d| !d.folders.is_empty());
    let n = |x: usize| if x > 0 { x.to_string() } else { String::new() };
    let mut shelves = vec![
        Choice { key: "watchlist".into(), label: "Watchlist".into(), note: n(w).into(), ..Default::default() },
        Choice { key: "diary".into(), label: "Diary".into(), note: n(diary).into(), ..Default::default() },
        Choice { key: "rated".into(), label: "Rated".into(), note: n(r).into(), ..Default::default() },
        Choice { key: "favourites".into(), label: "Favourites".into(), note: n(fav).into(), ..Default::default() },
    ];
    if folders || files > 0 {
        shelves.push(Choice { key: "folder".into(), label: "Your folders".into(), note: n(files).into(), ..Default::default() });
    }
    shelves.push(Choice { key: "numbers".into(), label: "Numbers".into(), ..Default::default() });
    f.set_shelves(ModelRc::new(VecModel::from(shelves)));
    // the figures beside your name
    let year_start = Local.with_ymd_and_hms(this_year(), 1, 1, 0, 0, 0).single().map(|t| t.timestamp()).unwrap_or(0);
    let marks: Vec<(i64, i64)> = store::read(|d| d.watched.iter().flat_map(|(id, ts)| ts.iter().map(move |t| (*id, *t))).collect());
    let this_year_n = marks.iter().filter(|(_, t)| *t >= year_start).count();
    let hours: i64 = marks.iter().filter(|(_, t)| *t >= year_start).map(|(id, _)| minutes_of(*id)).sum::<i64>() / 60;
    let mut figures = vec![
        Stat { value: this_year_n.to_string().into(), label: format!("watched in {}", this_year()).into() },
        Stat { value: hours.to_string().into(), label: "hours of it".into() },
    ];
    if tmdb::signed_in() {
        figures.push(Stat { value: w.to_string().into(), label: "to watch".into() });
    }
    f.set_figures(ModelRc::new(VecModel::from(figures)));
}

fn sorted(mut films: Vec<F>, sort: &str) -> Vec<F> {
    match sort {
        "title" => films.sort_by_key(|f| f.title.to_lowercase()),
        "year" => films.sort_by(|a, b| a.date.cmp(&b.date)),
        "short" => films.sort_by_key(|f| match minutes_of(f.id) {
            0 => i64::MAX,
            m => m,
        }),
        "vote" => films.sort_by(|a, b| b.vote.partial_cmp(&a.vote).unwrap_or(std::cmp::Ordering::Equal)),
        _ => {}
    }
    films
}

pub fn lay_shelf() {
    let f = fl();
    let shelf = f.get_shelf().to_string();
    let (loaded, error) = with(|d| (d.lists_loaded, d.lists_error.clone()));
    let listy = matches!(shelf.as_str(), "watchlist" | "rated" | "favourites");
    f.set_shelf_loading(listy && tmdb::signed_in() && !loaded);
    f.set_shelf_error(if listy { error.into() } else { "".into() });
    match shelf.as_str() {
        "watchlist" | "rated" | "favourites" => {
            let films = with(|d| match shelf.as_str() {
                "rated" => d.rated.clone(),
                "favourites" => d.favourites.clone(),
                _ => d.watchlist.clone(),
            });
            let films = sorted(films, &f.get_shelf_sort());
            let minutes: i64 = films.iter().map(|x| minutes_of(x.id)).sum();
            let known = films.iter().filter(|x| minutes_of(x.id) > 0).count();
            let unseen = films.iter().filter(|x| !store::watched(x.id)).count();
            let line = match shelf.as_str() {
                "watchlist" if !films.is_empty() => {
                    let left = if unseen < films.len() { format!(", {unseen} not watched yet") } else { String::new() };
                    let long = if known * 2 >= films.len() && minutes > 0 { format!(" · {} of watching", fmt::span(minutes as f64 * 60.0)) } else { String::new() };
                    format!("{}{left}{long}", super::films_word(films.len()))
                }
                "rated" if !films.is_empty() => {
                    let mean = films.iter().map(|x| x.mine).sum::<f64>() / films.len() as f64;
                    format!("{} · {mean:.1} out of 10 on average", super::films_word(films.len()))
                }
                "favourites" if !films.is_empty() => super::films_word(films.len()),
                _ => String::new(),
            };
            f.set_shelf_line(line.into());
            let rated = shelf == "rated";
            f.set_shelf_films(model(rows_of(&films, |x| if rated && x.mine > 0.0 { format!("You: {}", shape::stars(x.mine)) } else { String::new() })));
            // their lengths and makers, for the lines and the order by length
            let ids: Vec<i64> = films.iter().take(120).map(|x| x.id).collect();
            details_for(ids, move || {
                if page() == "films-list" && fl().get_shelf() == shelf.as_str() {
                    lay_shelf_quietly();
                }
            });
        }
        "diary" => lay_diary(),
        "folder" => lay_folder(),
        "numbers" => lay_numbers(),
        _ => {}
    }
}

/// The list again once the details came, without asking for them again.
fn lay_shelf_quietly() {
    let f = fl();
    let shelf = f.get_shelf().to_string();
    let films = with(|d| match shelf.as_str() {
        "rated" => d.rated.clone(),
        "favourites" => d.favourites.clone(),
        _ => d.watchlist.clone(),
    });
    let films = sorted(films, &f.get_shelf_sort());
    let rated = shelf == "rated";
    f.set_shelf_films(model(rows_of(&films, |x| if rated && x.mine > 0.0 { format!("You: {}", shape::stars(x.mine)) } else { String::new() })));
}

/// Every time you watched something, newest first.
fn marks() -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = store::read(|d| d.watched.iter().flat_map(|(id, ts)| ts.iter().map(move |t| (*id, *t))).collect());
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

fn lay_diary() {
    let f = fl();
    let all = marks();
    let mut months: Vec<(String, Vec<(i64, i64)>)> = Vec::new();
    let this = this_year();
    for (id, t) in all.iter().copied() {
        let Some(when) = Local.timestamp_opt(t, 0).single() else { continue };
        let label = if when.year() == this { when.format("%B").to_string() } else { when.format("%B %Y").to_string() };
        match months.last_mut() {
            Some((l, v)) if *l == label => v.push((id, t)),
            _ => months.push((label, vec![(id, t)])),
        }
    }
    let rows: Vec<DiaryMonth> = months
        .into_iter()
        .map(|(label, lines)| {
            let minutes: i64 = lines.iter().map(|(id, _)| minutes_of(*id)).sum();
            let n = lines.len();
            let note = if minutes > 0 { format!("{} · {}", super::films_word(n), fmt::span(minutes as f64 * 60.0)) } else { super::films_word(n) };
            let lines: Vec<DiaryLine> = lines
                .iter()
                .map(|(id, t)| {
                    let film = known_or_brief(*id);
                    let when = Local.timestamp_opt(*t, 0).single();
                    let again = store::times_watched(*id).iter().any(|x| x < t);
                    let mine = super::my_rating(*id);
                    let note = match (again, mine > 0.0) {
                        (true, true) => format!("Again · You: {}", shape::stars(mine)),
                        (true, false) => "Again".to_string(),
                        (false, true) => format!("You: {}", shape::stars(mine)),
                        (false, false) => String::new(),
                    };
                    DiaryLine {
                        film: row(&film, note),
                        day: when.map(|w| w.day().to_string()).unwrap_or_default().into(),
                        weekday: when.map(|w| w.format("%a").to_string()).unwrap_or_default().into(),
                        again,
                    }
                })
                .collect();
            let lines = Rc::new(VecModel::from(lines));
            images::watch_model(&lines, |l: &mut DiaryLine, url, img| super::apply_picture(&mut l.film, url, img));
            DiaryMonth { label: label.into(), note: note.into(), lines: ModelRc::from(lines) }
        })
        .collect();
    f.set_diary(ModelRc::new(VecModel::from(rows)));
    let n = all.len();
    f.set_shelf_line(if n > 0 { format!("{} watched on this computer, or marked as watched", super::films_word(n)) } else { String::new() }.into());
    // films that only have a title so far: their details, once a run (asking
    // only for those not read yet, since a film TMDB has no poster for would
    // otherwise be asked for again and again)
    let missing: Vec<i64> = all
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| store::brief(*id).is_none_or(|b| b.poster.is_empty()) && with(|d| !d.runtimes.contains_key(id)))
        .take(60)
        .collect();
    if !missing.is_empty() {
        details_for(missing, || {
            if page() == "films-list" && fl().get_shelf() == "diary" {
                lay_diary();
            }
        });
    }
}

fn lay_folder() {
    let f = fl();
    let files = store::read(|d| d.files.clone());
    let home = crate::local::home().to_string_lossy().to_string();
    let rows: Vec<FolderFile> = files
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let p = std::path::Path::new(&x.path);
            let folder = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
            let folder = match folder.strip_prefix(&home) {
                Some(rest) => format!("~{rest}"),
                None => folder,
            };
            let film = if x.id > 0 { row(&known_or_brief(x.id), library::file_words(x)) } else { crate::Film::default() };
            FolderFile {
                index: i as i32,
                name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default().into(),
                folder: folder.into(),
                note: library::file_words(x).into(),
                film,
            }
        })
        .collect();
    let unknown = files.iter().filter(|x| x.id == 0).count();
    let n = files.len();
    f.set_shelf_line(
        if n == 0 {
            String::new()
        } else if unknown > 0 {
            format!("{} in your folders; TMDB couldn't tell which film {unknown} of them are", super::films_word(n))
        } else {
            format!("{} in your folders", super::films_word(n))
        }
        .into(),
    );
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |r: &mut FolderFile, url, img| {
        let mut hit = false;
        if r.film.poster_url == url {
            r.film.poster = img.clone();
            hit = true;
        }
        hit
    });
    f.set_files(ModelRc::from(m));
}

fn play_file(index: i32) {
    let Some(x) = store::read(|d| d.files.get(index as usize).cloned()) else { return };
    if !std::path::Path::new(&x.path).exists() {
        crate::toast::bad("That file isn't there any more. Settings → Films looks through your folders again.");
        return;
    }
    let film = if x.id > 0 { known_or_brief(x.id) } else { F { title: if x.title.is_empty() { "A film of yours".into() } else { x.title.clone() }, year: if x.year > 0 { x.year.to_string() } else { String::new() }, ..Default::default() } };
    watch::play(&film, minutes_of(x.id), Source::File(x.path.clone()));
}

fn bars(mut v: Vec<(String, usize, String)>, most: usize, keep_order: bool) -> ModelRc<FilmBar> {
    if !keep_order {
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(most);
    }
    let top = v.iter().map(|x| x.1).max().unwrap_or(0).max(1);
    ModelRc::new(VecModel::from(
        v.into_iter().map(|(label, n, link)| FilmBar { label: label.into(), value: n.to_string().into(), share: n as f32 / top as f32, link: link.into() }).collect::<Vec<_>>(),
    ))
}

fn lay_numbers() {
    let f = fl();
    let all = marks();
    let mut unique: Vec<i64> = all.iter().map(|(id, _)| *id).collect();
    unique.sort_unstable();
    unique.dedup();
    let minutes: i64 = all.iter().map(|(id, _)| minutes_of(*id)).sum();
    let rated = with(|d| d.rated.clone());
    let mean = if rated.is_empty() { 0.0 } else { rated.iter().map(|x| x.mine).sum::<f64>() / rated.len() as f64 };
    let mut nums = vec![
        Stat { value: unique.len().to_string().into(), label: "films watched".into() },
        Stat { value: (all.len() - unique.len()).to_string().into(), label: "watched again".into() },
        Stat { value: (minutes / 60).to_string().into(), label: "hours".into() },
    ];
    if !rated.is_empty() {
        nums.push(Stat { value: format!("{mean:.1}").into(), label: "your average rating".into() });
    }
    f.set_numbers(ModelRc::new(VecModel::from(nums)));

    // by decade, in order
    let mut decades: HashMap<i32, usize> = HashMap::new();
    let mut genres: HashMap<String, usize> = HashMap::new();
    let mut makers: HashMap<String, usize> = HashMap::new();
    for id in &unique {
        let b = store::brief(*id).unwrap_or_default();
        let year = if b.year.is_empty() { known_or_brief(*id).year } else { b.year.clone() };
        if let Ok(y) = year.parse::<i32>() {
            *decades.entry(y / 10 * 10).or_default() += 1;
        }
        for g in &b.genres {
            *genres.entry(g.clone()).or_default() += 1;
        }
        let maker = with(|d| d.makers.get(id).cloned()).filter(|m| !m.is_empty()).unwrap_or(b.director);
        if !maker.is_empty() {
            *makers.entry(maker).or_default() += 1;
        }
    }
    let mut ds: Vec<(i32, usize)> = decades.into_iter().collect();
    ds.sort();
    f.set_by_decade(bars(ds.into_iter().map(|(d, n)| (format!("{d}s"), n, String::new())).collect(), 20, true));
    f.set_by_genre(bars(genres.into_iter().map(|(g, n)| (g, n, String::new())).collect(), 8, false));
    f.set_by_maker(bars(makers.into_iter().filter(|(_, n)| *n > 1).map(|(m, n)| (m, n, String::new())).collect(), 8, false));
    let mut by_rating = vec![0usize; 11];
    for x in &rated {
        let r = x.mine.round().clamp(0.0, 10.0) as usize;
        by_rating[r] += 1;
    }
    f.set_by_rating(bars(
        (1..=10).rev().filter(|r| by_rating[*r] > 0).map(|r| (format!("{} ({r})", shape::stars(r as f64)), by_rating[r], String::new())).collect(),
        10,
        true,
    ));
    // the last twelve months
    let now = Local::now();
    let mut months = Vec::new();
    for back in (0..12).rev() {
        let (mut y, mut m) = (now.year(), now.month() as i32 - back);
        while m <= 0 {
            m += 12;
            y -= 1;
        }
        let start = Local.with_ymd_and_hms(y, m as u32, 1, 0, 0, 0).single().map(|t| t.timestamp()).unwrap_or(0);
        let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        let end = Local.with_ymd_and_hms(ny, nm as u32, 1, 0, 0, 0).single().map(|t| t.timestamp()).unwrap_or(0);
        let n = all.iter().filter(|(_, t)| *t >= start && *t < end).count();
        let label = Local.timestamp_opt(start, 0).single().map(|t| t.format("%B").to_string()).unwrap_or_default();
        months.push((label, n, String::new()));
    }
    f.set_by_month(if all.is_empty() { ModelRc::default() } else { bars(months, 12, true) });
    f.set_shelf_line(if all.is_empty() { "Nothing to count yet: the numbers come from your diary.".into() } else { "From your diary, and your ratings on TMDB.".into() });
}

// ── search ──────────────────────────────────────────────────────────────────

fn lay_genres() {
    let chosen = lw(|l| l.genres.clone());
    let rows: Vec<Choice> = shape::GENRES
        .iter()
        .map(|id| Choice { key: id.to_string().into(), label: shape::genre_name(*id).into(), note: if chosen.contains(id) { "on".into() } else { "".into() }, ..Default::default() })
        .collect();
    fl().set_genres(ModelRc::new(VecModel::from(rows)));
}

pub fn find_page(again: bool) {
    lay_genres();
    let key = find_key();
    if again || lw(|l| l.find_key != key) {
        run_search();
    }
}

pub fn search(q: &str) {
    let f = fl();
    f.set_query(q.trim().into());
    if page() != "films-search" {
        nav::go("films-search");
    }
    run_search();
}

fn find_key() -> String {
    let f = fl();
    format!(
        "{}|{}|{}|{}|{}|{:?}",
        f.get_query(),
        f.get_find_kind(),
        f.get_find_sort(),
        f.get_find_length(),
        f.get_find_from(),
        lw(|l| l.genres.clone())
    )
}

fn run_search() {
    let f = fl();
    let films = model_rc(Vec::new());
    let people = Rc::new(VecModel::<FilmPerson>::default());
    images::watch_model(&people, |p: &mut FilmPerson, url, img| {
        if p.face_url == url {
            p.face = img.clone();
            true
        } else {
            false
        }
    });
    let sets = model_rc(Vec::new());
    let key = find_key();
    lw(|l| {
        l.find_key = key;
        l.find_page = 0;
        l.find_pages = 1;
        l.find_total = 0;
        l.found = Some(films.clone());
        l.found_people = Some(people.clone());
        l.found_sets = Some(sets.clone());
    });
    f.set_found(ModelRc::from(films));
    f.set_found_people(ModelRc::from(people));
    f.set_found_sets(ModelRc::from(sets));
    f.set_find_more(false);
    let q = f.get_query().to_string();
    if f.get_find_kind() == "sets" && q.is_empty() {
        f.set_find_line("Type a name: a series of films, like Alien or Toy Story.".into());
        f.set_find_loading(false);
        return;
    }
    f.set_find_line("".into());
    fetch_found(1);
}

enum Found {
    Films(Vec<F>),
    People(Vec<shape::Person>, Vec<String>),
    Sets(Vec<F>),
}

fn fetch_found(page: i64) {
    let f = fl();
    let q = f.get_query().to_string();
    let kind = f.get_find_kind().to_string();
    let (sort, length, from) = (f.get_find_sort().to_string(), f.get_find_length().to_string(), f.get_find_from().to_string());
    let genres = lw(|l| l.genres.clone());
    let token = lw(|l| {
        l.find_token += 1;
        l.find_token
    });
    f.set_find_loading(true);
    let today = Local::now().date_naive().to_string();
    pool::bg(
        move || -> Result<(Found, i64, i64, i64), String> {
            let p = page.to_string();
            let total = |v: &serde_json::Value| crate::api::Get::i(v, "total_results").unwrap_or(0);
            match kind.as_str() {
                "people" => {
                    let v = if q.is_empty() {
                        tmdb::get("/person/popular", &[("page", &p)], tmdb::DAY)?
                    } else {
                        tmdb::get("/search/person", &[("query", &q), ("page", &p), ("include_adult", "false")], tmdb::DAY)?
                    };
                    let (at, pages) = shape::pages(&v);
                    let results = crate::api::Get::list(&v, "results");
                    let people: Vec<shape::Person> = results.iter().map(shape::person).filter(|p| p.id > 0).collect();
                    let known: Vec<String> = results
                        .iter()
                        .map(|r| {
                            crate::api::Get::list(r, "known_for")
                                .iter()
                                .filter_map(|k| {
                                    let t = crate::api::Get::s(k, "title");
                                    (!t.is_empty()).then(|| t.to_string())
                                })
                                .take(2)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .collect();
                    Ok((Found::People(people, known), at, pages, total(&v)))
                }
                "sets" => {
                    let v = tmdb::get("/search/collection", &[("query", &q), ("page", &p)], tmdb::DAY)?;
                    let (at, pages) = shape::pages(&v);
                    let sets: Vec<F> = crate::api::Get::list(&v, "results")
                        .iter()
                        .map(|r| F {
                            id: crate::api::Get::i(r, "id").unwrap_or(0),
                            title: crate::api::Get::s(r, "name").to_string(),
                            poster: crate::api::Get::s(r, "poster_path").to_string(),
                            still: crate::api::Get::s(r, "backdrop_path").to_string(),
                            overview: crate::api::Get::s(r, "overview").to_string(),
                            ..Default::default()
                        })
                        .filter(|s| s.id > 0)
                        .collect();
                    Ok((Found::Sets(sets), at, pages, total(&v)))
                }
                _ if !q.is_empty() => {
                    let v = tmdb::get("/search/movie", &[("query", &q), ("page", &p), ("include_adult", "false")], tmdb::DAY)?;
                    let (at, pages) = shape::pages(&v);
                    Ok((Found::Films(shape::films(&v)), at, pages, total(&v)))
                }
                _ => {
                    let g = genres.iter().map(|g| g.to_string()).collect::<Vec<_>>().join(",");
                    let mut params: Vec<(&str, String)> = vec![("page", p.clone()), ("include_adult", "false".into())];
                    if !g.is_empty() {
                        params.push(("with_genres", g));
                    }
                    match sort.as_str() {
                        "rated" => {
                            params.push(("sort_by", "vote_average.desc".into()));
                            params.push(("vote_count.gte", "400".into()));
                        }
                        "new" => {
                            params.push(("sort_by", "primary_release_date.desc".into()));
                            params.push(("primary_release_date.lte", today.clone()));
                            params.push(("vote_count.gte", "20".into()));
                        }
                        _ => {
                            params.push(("sort_by", "popularity.desc".into()));
                            params.push(("vote_count.gte", "20".into()));
                        }
                    }
                    match length.as_str() {
                        "short" => params.push(("with_runtime.lte", "100".into())),
                        "long" => params.push(("with_runtime.gte", "150".into())),
                        _ => {}
                    }
                    if let Ok(d) = from.parse::<i32>() {
                        params.push(("primary_release_date.gte", format!("{d}-01-01")));
                        if sort != "new" {
                            params.push(("primary_release_date.lte", format!("{}-12-31", d + 9)));
                        } else {
                            params.retain(|(k, _)| *k != "primary_release_date.lte");
                            params.push(("primary_release_date.lte", format!("{}-12-31", d + 9).min(today.clone())));
                        }
                    }
                    let refs: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
                    let v = tmdb::get("/discover/movie", &refs, tmdb::DAY)?;
                    let (at, pages) = shape::pages(&v);
                    Ok((Found::Films(shape::films(&v)), at, pages.min(30), total(&v)))
                }
            }
        },
        move |res| {
            if lw(|l| l.find_token) != token {
                return;
            }
            let f = fl();
            f.set_find_loading(false);
            match res {
                Ok((found, at, pages, total)) => {
                    lw(|l| {
                        l.find_page = at;
                        l.find_pages = pages;
                        l.find_total = total;
                    });
                    f.set_find_more(at < pages);
                    let kind = f.get_find_kind().to_string();
                    let q = f.get_query().to_string();
                    match found {
                        Found::Films(films) => {
                            remember_films(&films);
                            if let Some(m) = lw(|l| l.found.clone()) {
                                for x in &films {
                                    m.push(row(x, String::new()));
                                }
                            }
                        }
                        Found::People(people, known) => {
                            if let Some(m) = lw(|l| l.found_people.clone()) {
                                for (p, k) in people.iter().zip(known.iter()) {
                                    let url = super::face_url(&p.face);
                                    m.push(FilmPerson {
                                        id: p.id as i32,
                                        name: p.name.clone().into(),
                                        role: if k.is_empty() { p.department.clone() } else { k.clone() }.into(),
                                        face: images::get(&url, Size::Face),
                                        face_url: url.into(),
                                        seen: 0,
                                    });
                                }
                            }
                        }
                        Found::Sets(sets) => {
                            if let Some(m) = lw(|l| l.found_sets.clone()) {
                                for s in &sets {
                                    let mut r = row(s, String::new());
                                    r.line = "A collection".into();
                                    r.route = format!("film-set:collection:{}", s.id).into();
                                    r.vote = "".into();
                                    r.watched = false;
                                    r.listed = false;
                                    r.plays = false;
                                    m.push(r);
                                }
                            }
                        }
                    }
                    let what = match kind.as_str() {
                        "people" => "people",
                        "sets" => "collections",
                        _ => "films",
                    };
                    f.set_find_line(
                        if q.is_empty() && kind == "people" {
                            "Who people look up most on TMDB, today.".to_string()
                        } else if q.is_empty() {
                            format!("{} {what}, from TMDB's whole catalogue", fmt::grouped(total))
                        } else if total == 0 {
                            String::new()
                        } else {
                            format!("{} {what} by that name", fmt::grouped(total))
                        }
                        .into(),
                    );
                }
                Err(e) => {
                    f.set_find_line(e.into());
                }
            }
        },
    );
}

/// The half-watched films, the most recent first.
pub fn going_films() -> Vec<F> {
    let mut places: Vec<(i64, store::Place)> = store::read(|d| d.places.iter().map(|(k, v)| (*k, *v)).collect());
    places.sort_by(|a, b| b.1.at.cmp(&a.1.at));
    places.into_iter().filter(|(_, p)| p.dur > 0.0 && p.pos / p.dur < 0.95).take(8).map(|(id, _)| known_or_brief(id)).collect()
}

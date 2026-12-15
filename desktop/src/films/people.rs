//! Someone's page (their films by year, in each part they had), and the pages
//! of films that belong together: a collection, a studio's, a keyword's, a
//! kind's.

use super::shape::{self, Film as F};
use super::watch::{self, Source};
use super::{library, model, model_rc, remember_films, row, store, this_year, tmdb, with};
use crate::api::Get;
use crate::images::{self, Size};
use crate::{Choice, FilmPersonView, SetView, Stat, WorkLine, WorkYear, fmt, pool, toast, ui};
use chrono::Local;
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct People {
    person: i64,
    person_token: u64,
    credits: Vec<(String, F, String)>,
    set_key: String,
    set_token: u64,
    set_page: i64,
    set_pages: i64,
    set_films: Option<Rc<VecModel<crate::Film>>>,
    ordered: Vec<F>,
}

thread_local! {
    static P: RefCell<People> = RefCell::new(People::default());
}

fn pw<R>(f: impl FnOnce(&mut People) -> R) -> R {
    P.with(|p| f(&mut p.borrow_mut()))
}

fn pv() -> FilmPersonView<'static> {
    ui().global::<FilmPersonView>()
}

fn sv() -> SetView<'static> {
    ui().global::<SetView>()
}

pub fn init() {
    let p = pv();
    p.on_set_department(|d| {
        pv().set_department(d);
        lay_work();
    });
    p.on_open_web(|| {
        let id = pw(|p| p.person);
        crate::actions::open_web(&format!("https://www.themoviedb.org/person/{id}"));
    });
    let s = sv();
    s.on_set_sort(|k| {
        sv().set_sort(k);
        let key = pw(|p| p.set_key.clone());
        load_set(&key, true);
    });
    s.on_more_films(|| {
        let (page, pages) = pw(|p| (p.set_page, p.set_pages));
        if page < pages {
            fetch_set(page + 1);
        }
    });
    s.on_play_all(play_all);
}

// ── someone ─────────────────────────────────────────────────────────────────

pub fn person(id: i64, again: bool) {
    if id <= 0 {
        return;
    }
    let p = pv();
    if pw(|x| x.person == id) && !again && !p.get_name().is_empty() {
        return;
    }
    let token = pw(|x| {
        x.person = id;
        x.person_token += 1;
        x.person_token
    });
    p.set_id(id as i32);
    p.set_loading(true);
    p.set_error("".into());
    p.set_name("".into());
    p.set_face(Default::default());
    p.set_bio_open(false);
    p.set_known(ModelRc::default());
    p.set_work(ModelRc::default());
    pool::bg(
        move || tmdb::get(&format!("/person/{id}"), &[("append_to_response", "movie_credits")], tmdb::WEEK),
        move |res| {
            if pw(|x| x.person_token) != token {
                return;
            }
            let p = pv();
            p.set_loading(false);
            match res {
                Ok(v) => lay_person(&v, token),
                Err(e) => p.set_error(e.into()),
            }
        },
    );
}

fn department_words(d: &str) -> &str {
    match d {
        "Acting" => "Acting",
        "Directing" => "Directing",
        "Writing" => "Writing",
        "Production" => "Producing",
        "Camera" => "Camera",
        "Editing" => "Editing",
        "Sound" => "Sound and music",
        "Art" => "Design",
        "Costume & Make-Up" => "Costume and make-up",
        "Visual Effects" => "Visual effects",
        "Crew" => "Crew",
        "Lighting" => "Lighting",
        other => other,
    }
}

/// "22 June 1906" from "1906-06-22".
fn long_day(d: &str) -> String {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|x| x.format("%-d %B %Y").to_string()).unwrap_or_default()
}

fn lay_person(v: &Value, token: u64) {
    let p = pv();
    p.set_name(v.s("name").to_string().into());
    let face = v.s("profile_path");
    if !face.is_empty() {
        let url = tmdb::image(face, "h632");
        images::when(&url, Size::Large, move |img| {
            if pw(|x| x.person_token) == token {
                pv().set_face(img);
            }
        });
    }
    let dept = v.s("known_for_department").to_string();
    // born, died
    let born = long_day(v.s("birthday"));
    let died = long_day(v.s("deathday"));
    let place = v.s("place_of_birth");
    let age = |from: &str, to: Option<&str>| -> Option<i64> {
        let a = chrono::NaiveDate::parse_from_str(from, "%Y-%m-%d").ok()?;
        let b = match to {
            Some(t) => chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").ok()?,
            None => Local::now().date_naive(),
        };
        Some(b.years_since(a)? as i64)
    };
    let mut life = Vec::new();
    if !born.is_empty() {
        let mut s = format!("Born {born}");
        if !place.is_empty() {
            s.push_str(&format!(" in {place}"));
        }
        if died.is_empty() {
            if let Some(a) = age(v.s("birthday"), None) {
                s.push_str(&format!(" ({a})"));
            }
        }
        life.push(s);
    }
    if !died.is_empty() {
        let a = age(v.s("birthday"), Some(v.s("deathday"))).map(|a| format!(", aged {a}")).unwrap_or_default();
        life.push(format!("died {died}{a}"));
    }
    p.set_life(life.join(" · ").into());
    let bio = v.s("biography").trim().to_string();
    p.set_bio_long(bio.len() > 700);
    p.set_bio(bio.into());

    // their films: each part they had in each
    let credits = v.at("movie_credits");
    let mut all: Vec<(String, F, String)> = Vec::new();
    for c in credits.list("cast") {
        let f = shape::film(c);
        if f.id > 0 {
            let role = c.s("character");
            all.push(("Acting".into(), f, if role.is_empty() { String::new() } else { format!("as {role}") }));
        }
    }
    for c in credits.list("crew") {
        let f = shape::film(c);
        if f.id > 0 {
            all.push((c.s("department").to_string(), f, c.s("job").to_string()));
        }
    }
    let films: Vec<F> = all.iter().map(|x| x.1.clone()).collect();
    remember_films(&films);
    // the departments, most films first, theirs first of all
    let mut depts: Vec<(String, usize)> = Vec::new();
    for (d, ..) in &all {
        match depts.iter_mut().find(|x| x.0 == *d) {
            Some(x) => x.1 += 1,
            None => depts.push((d.clone(), 1)),
        }
    }
    depts.sort_by(|a, b| (b.0 == dept).cmp(&(a.0 == dept)).then(b.1.cmp(&a.1)));
    p.set_departments(ModelRc::new(VecModel::from(
        depts.iter().map(|(d, n)| Choice { key: d.clone().into(), label: format!("{} · {n}", department_words(d)).into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    p.set_department(depts.first().map(|d| d.0.clone()).unwrap_or_default().into());
    // known for: their most voted-on films, each once
    let mut uniq: Vec<F> = Vec::new();
    for f in &films {
        if !uniq.iter().any(|u| u.id == f.id) {
            uniq.push(f.clone());
        }
    }
    let n_films = uniq.len();
    let seen = uniq.iter().filter(|f| store::watched(f.id)).count();
    let listed = uniq.iter().filter(|f| super::listed(f.id)).count();
    uniq.retain(|f| !f.poster.is_empty());
    uniq.sort_by(|a, b| b.votes.cmp(&a.votes));
    p.set_known(model(super::rows_of(&uniq.into_iter().take(12).collect::<Vec<_>>(), |_| String::new())));
    let mut figures = vec![Stat { value: n_films.to_string().into(), label: "films".into() }, Stat { value: seen.to_string().into(), label: "you've watched".into() }];
    if tmdb::signed_in() {
        figures.push(Stat { value: listed.to_string().into(), label: "on your watchlist".into() });
    }
    p.set_figures(ModelRc::new(VecModel::from(figures)));
    p.set_known_for(format!("{} · {}", department_words(&dept), super::films_word(n_films).to_lowercase()).into());
    pw(|x| x.credits = all);
    lay_work();
}

/// Their films in the part chosen, by year, newest first.
fn lay_work() {
    let p = pv();
    let dept = p.get_department().to_string();
    let rows: Vec<(String, F, String)> = pw(|x| x.credits.iter().filter(|c| c.0 == dept).cloned().collect());
    // one line a film (a director who also wrote it: "Director, Screenplay")
    let mut lines: Vec<(F, String)> = Vec::new();
    for (_, f, role) in rows {
        match lines.iter_mut().find(|(x, _)| x.id == f.id) {
            Some((_, r)) => {
                if !role.is_empty() && !r.contains(&role) {
                    r.push_str(", ");
                    r.push_str(&role);
                }
            }
            None => lines.push((f, role)),
        }
    }
    lines.sort_by(|a, b| match (a.0.date.is_empty(), b.0.date.is_empty()) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => b.0.date.cmp(&a.0.date),
    });
    let n = lines.len();
    let mut years: Vec<WorkYear> = Vec::new();
    let mut cur: Option<(String, Vec<WorkLine>)> = None;
    for (f, role) in lines {
        let y = if f.year.is_empty() { "To come".to_string() } else { f.year.clone() };
        let line = WorkLine { film: row(&f, role.clone()), role: role.into() };
        match &mut cur {
            Some((cy, v)) if *cy == y => v.push(line),
            _ => {
                if let Some((cy, v)) = cur.take() {
                    years.push(WorkYear { year: cy.into(), lines: ModelRc::new(VecModel::from(v)) });
                }
                cur = Some((y, vec![line]));
            }
        }
    }
    if let Some((cy, v)) = cur {
        years.push(WorkYear { year: cy.into(), lines: ModelRc::new(VecModel::from(v)) });
    }
    // their posters arrive into the rows as they come
    let m = Rc::new(VecModel::from(years));
    watch_work(&m);
    p.set_work(ModelRc::from(m));
    p.set_work_line(format!("{} in {}, newest first.", super::films_word(n), department_words(&dept).to_lowercase()).into());
}

/// Pictures for the films inside each year's lines.
fn watch_work(m: &Rc<VecModel<WorkYear>>) {
    for i in 0..m.row_count() {
        let Some(y) = m.row_data(i) else { continue };
        let lines: Vec<WorkLine> = y.lines.iter().collect();
        let inner = Rc::new(VecModel::from(lines));
        images::watch_model(&inner, |l: &mut WorkLine, url, img| {
            if l.film.poster_url == url {
                l.film.poster = img.clone();
                true
            } else {
                false
            }
        });
        let mut y = y;
        y.lines = ModelRc::from(inner);
        m.set_row_data(i, y);
    }
}

// ── films that belong together ──────────────────────────────────────────────

pub fn set(rest: &str, again: bool) {
    load_set(rest, again);
}

fn load_set(key: &str, again: bool) {
    let s = sv();
    let same = pw(|p| p.set_key == key);
    if same && !again && !s.get_name().is_empty() {
        return;
    }
    let token = pw(|p| {
        p.set_key = key.to_string();
        p.set_token += 1;
        p.set_page = 0;
        p.set_pages = 1;
        p.ordered.clear();
        p.set_token
    });
    if !same {
        s.set_sort("popular".into());
        s.set_name("".into());
        s.set_still(Default::default());
        s.set_logo(Default::default());
        s.set_overview("".into());
        s.set_line("".into());
    }
    s.set_key(key.into());
    s.set_error("".into());
    s.set_loading(true);
    s.set_more(false);
    let m = model_rc(Vec::new());
    pw(|p| p.set_films = Some(m.clone()));
    s.set_films(ModelRc::from(m));
    let (kind, id) = key.split_once(':').unwrap_or(("", ""));
    let (kind, id) = (kind.to_string(), id.parse::<i64>().unwrap_or(0));
    s.set_ordered(kind == "collection");
    s.set_kind(
        match kind.as_str() {
            "collection" => "A COLLECTION",
            "company" => "A STUDIO",
            "keyword" => "FILMS ABOUT",
            _ => "A KIND OF FILM",
        }
        .into(),
    );
    pool::bg(
        move || -> Result<Value, String> {
            match kind.as_str() {
                "collection" => tmdb::get(&format!("/collection/{id}"), &[], tmdb::WEEK),
                "company" => tmdb::get(&format!("/company/{id}"), &[], tmdb::MONTH),
                "keyword" => tmdb::get(&format!("/keyword/{id}"), &[], tmdb::MONTH),
                _ => Ok(serde_json::json!({ "id": id, "name": shape::genre_name(id) })),
            }
        },
        move |res| {
            if pw(|p| p.set_token) != token {
                return;
            }
            let s = sv();
            match res {
                Ok(v) => {
                    let key = pw(|p| p.set_key.clone());
                    let kind = key.split_once(':').map(|k| k.0.to_string()).unwrap_or_default();
                    let name = v.s("name").to_string();
                    s.set_name(if kind == "keyword" { capitalised(&name) } else { name }.into());
                    s.set_overview(if kind == "company" { v.s("description") } else { v.s("overview") }.trim().to_string().into());
                    if kind == "company" {
                        let mut line = Vec::new();
                        if !v.s("headquarters").is_empty() {
                            line.push(v.s("headquarters").to_string());
                        }
                        if !v.s("origin_country").is_empty() {
                            line.push(super::prefs::region_name(v.s("origin_country")));
                        }
                        s.set_line(line.join(" · ").into());
                        let logo = v.s("logo_path");
                        if !logo.is_empty() {
                            images::when(&tmdb::image(logo, "w300"), Size::Thumb, move |img| {
                                if pw(|p| p.set_token) == token {
                                    sv().set_logo(img);
                                }
                            });
                        }
                    }
                    let still = v.s("backdrop_path");
                    if !still.is_empty() {
                        images::when(&super::big_url(still), Size::Large, move |img| {
                            if pw(|p| p.set_token) == token {
                                sv().set_still(img);
                            }
                        });
                    }
                    if kind == "collection" {
                        s.set_loading(false);
                        let mut parts: Vec<F> = v.list("parts").iter().map(shape::film).filter(|f| f.id > 0).collect();
                        parts.sort_by(|a, b| match (a.date.is_empty(), b.date.is_empty()) {
                            (true, false) => std::cmp::Ordering::Greater,
                            (false, true) => std::cmp::Ordering::Less,
                            _ => a.date.cmp(&b.date),
                        });
                        remember_films(&parts);
                        let ids: Vec<i64> = parts.iter().map(|f| f.id).collect();
                        let this = this_year();
                        let rows = super::rows_of(&parts, |f| if f.date.is_empty() { "Its date isn't known yet".into() } else { shape::day(&f.date, this + 100) });
                        if let Some(m) = pw(|p| p.set_films.clone()) {
                            for r in rows {
                                m.push(r);
                            }
                        }
                        let seen = parts.iter().filter(|f| store::watched(f.id)).count();
                        pw(|p| p.ordered = parts.clone());
                        s.set_figures(ModelRc::new(VecModel::from(vec![
                            Stat { value: parts.len().to_string().into(), label: "films".into() },
                            Stat { value: seen.to_string().into(), label: "you've watched".into() },
                        ])));
                        s.set_line(span_of(&parts).into());
                        // their lengths, for the lines
                        super::details_for(ids, || {
                            super::marks_changed();
                            relay_ordered();
                        });
                    } else {
                        fetch_set(1);
                    }
                }
                Err(e) => {
                    s.set_loading(false);
                    s.set_error(e.into());
                }
            }
        },
    );
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// "1979 to 2017".
fn span_of(parts: &[F]) -> String {
    let years: Vec<&str> = parts.iter().map(|f| f.year.as_str()).filter(|y| !y.is_empty()).collect();
    match (years.first(), years.last()) {
        (Some(a), Some(b)) if a != b => format!("{a} to {b}"),
        (Some(a), _) => a.to_string(),
        _ => String::new(),
    }
}

/// A collection's lines again, with their lengths known.
fn relay_ordered() {
    let parts = pw(|p| p.ordered.clone());
    let this = this_year();
    if let Some(m) = pw(|p| p.set_films.clone()) {
        for (i, f) in parts.iter().enumerate() {
            if let Some(old) = m.row_data(i) {
                let mut r = row(f, if f.date.is_empty() { "Its date isn't known yet".into() } else { shape::day(&f.date, this + 100) });
                r.poster = old.poster;
                r.still = old.still;
                m.set_row_data(i, r);
            }
        }
    }
}

fn fetch_set(page: i64) {
    let s = sv();
    let key = pw(|p| p.set_key.clone());
    let (kind, id) = key.split_once(':').map(|(k, i)| (k.to_string(), i.to_string())).unwrap_or_default();
    let sort = s.get_sort().to_string();
    let token = pw(|p| p.set_token);
    if page > 1 {
        s.set_loading_more(true);
    }
    let today = Local::now().date_naive().to_string();
    pool::bg(
        move || -> Result<(Vec<F>, i64, i64, i64), String> {
            let p = page.to_string();
            let with = match kind.as_str() {
                "company" => "with_companies",
                "keyword" => "with_keywords",
                _ => "with_genres",
            };
            let mut params: Vec<(&str, &str)> = vec![(with, &id), ("page", &p), ("include_adult", "false")];
            match sort.as_str() {
                "rated" => {
                    params.push(("sort_by", "vote_average.desc"));
                    params.push(("vote_count.gte", "200"));
                }
                "new" => {
                    params.push(("sort_by", "primary_release_date.desc"));
                    params.push(("primary_release_date.lte", &today));
                }
                "old" => {
                    params.push(("sort_by", "primary_release_date.asc"));
                    params.push(("vote_count.gte", "5"));
                }
                _ => params.push(("sort_by", "popularity.desc")),
            }
            let v = tmdb::get("/discover/movie", &params, tmdb::DAY)?;
            let (at, pages) = shape::pages(&v);
            Ok((shape::films(&v), at, pages.min(40), v.i("total_results").unwrap_or(0)))
        },
        move |res| {
            if pw(|p| p.set_token) != token {
                return;
            }
            let s = sv();
            s.set_loading(false);
            s.set_loading_more(false);
            match res {
                Ok((films, at, pages, total)) => {
                    remember_films(&films);
                    pw(|p| {
                        p.set_page = at;
                        p.set_pages = pages;
                    });
                    s.set_more(at < pages);
                    if let Some(m) = pw(|p| p.set_films.clone()) {
                        for f in &films {
                            m.push(row(f, String::new()));
                        }
                    }
                    if page == 1 {
                        s.set_figures(ModelRc::new(VecModel::from(vec![Stat { value: fmt::grouped(total).into(), label: "films".into() }])));
                    }
                }
                Err(e) => toast::bad(&e),
            }
        },
    );
}

/// A collection, played in order: the films of it that play here.
fn play_all() {
    let parts = pw(|p| p.ordered.clone());
    let playable: Vec<F> = parts.into_iter().filter(|f| super::plays(f.id)).collect();
    if playable.is_empty() {
        toast::say("None of them plays here: they aren't free on the Internet Archive or in your folders.");
        return;
    }
    toast::say(&match playable.len() {
        1 => "Playing the one that plays here".to_string(),
        n => format!("Lining up the {n} that play here"),
    });
    let jobs: Vec<(F, i64, String, String)> = playable
        .iter()
        .map(|f| {
            let file = library::files_for(f.id).into_iter().next().map(|x| x.path).unwrap_or_default();
            let iid = with(|d| d.archive.get(&f.id).cloned()).unwrap_or_default();
            (f.clone(), super::minutes_of(f.id), file, iid)
        })
        .collect();
    pool::bg(
        move || {
            jobs.into_iter()
                .filter_map(|(f, minutes, file, iid)| {
                    if !file.is_empty() {
                        Some(watch::item_for(&f, minutes, Source::File(file)))
                    } else {
                        let item = watch::archive_item(&iid).ok().filter(|i| !i.rungs.is_empty())?;
                        Some(watch::item_for(&f, minutes, Source::Archive(item)))
                    }
                })
                .collect::<Vec<_>>()
        },
        |items| crate::player::play_all(items),
    );
}

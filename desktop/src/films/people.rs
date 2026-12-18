//! Someone's page (their films by year, in each part they had), and the pages
//! of films that belong together: a series, a studio's, a kind's, those
//! about a subject.

use super::lookup;
use super::shape::{self, Film as F};
use super::watch::{self, Source};
use super::wiki::WEEK;
use super::{library, model, model_rc, remember_films, row, store, with};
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
    person_wiki: String,
    person_token: u64,
    credits: Vec<(String, F, String)>,
    set_key: String,
    set_token: u64,
    set_next: Option<i64>,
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
        let (id, wiki) = pw(|p| (p.person, p.person_wiki.clone()));
        crate::actions::open_web(&if wiki.is_empty() { format!("https://www.wikidata.org/wiki/Q{id}") } else { shape::article_url(&wiki) });
    });
    let s = sv();
    s.on_set_sort(|k| {
        sv().set_sort(k);
        let key = pw(|p| p.set_key.clone());
        load_set(&key, true);
    });
    s.on_more_films(|| {
        if let Some(next) = pw(|p| p.set_next) {
            fetch_set(next);
        }
    });
    s.on_play_all(play_all);
}

// ── someone ─────────────────────────────────────────────────────────────────

/// What's read about someone, off the interface thread.
struct Someone {
    record: Value,
    names: std::collections::HashMap<i64, shape::Label>,
    bio: String,
    face: String,
    credits: Vec<lookup::Credit>,
    films: Vec<F>,
}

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
        x.person_wiki.clear();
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
        move || -> Result<Someone, String> {
            let record = lookup::record(id)?;
            let mut want: Vec<i64> = Vec::new();
            for prop in ["P19", "P20", "P106"] {
                want.extend(shape::items(&record, prop));
            }
            let names = lookup::labels(&want);
            let wiki = record.at("sitelinks").at("enwiki").s("title").to_string();
            let (bio, face) = match lookup::article(&wiki) {
                Ok(a) if !wiki.is_empty() => (a.parts.first().map(|p| p.1.clone()).unwrap_or_default(), a.picture),
                _ => (String::new(), String::new()),
            };
            let credits = lookup::filmography(id)?;
            let mut ids: Vec<i64> = credits.iter().map(|c| c.film).collect();
            ids.sort_unstable();
            ids.dedup();
            let films = lookup::films_of_items(&ids)?;
            Ok(Someone { record, names, bio, face, credits, films })
        },
        move |res| {
            if pw(|x| x.person_token) != token {
                return;
            }
            let p = pv();
            p.set_loading(false);
            match res {
                Ok(s) => lay_person(s, token),
                Err(e) => p.set_error(e.into()),
            }
        },
    );
}

/// The part someone had, from the statement that names them.
fn department_of(prop: &str) -> (&'static str, &'static str) {
    match prop {
        "P161" => ("Acting", ""),
        "P2438" => ("Acting", "Narrator"),
        "P57" => ("Directing", "Director"),
        "P58" => ("Writing", "Screenplay"),
        "P162" => ("Producing", "Producer"),
        "P1431" => ("Producing", "Executive producer"),
        "P86" => ("Music", "Music"),
        "P344" => ("Camera", "Director of photography"),
        "P1040" => ("Editing", "Editor"),
        _ => ("Crew", ""),
    }
}

/// "22 June 1906" (or "1906"), from a time and its precision.
fn long_day(t: &(String, i64)) -> String {
    if t.1 >= 11 {
        chrono::NaiveDate::parse_from_str(&t.0, "%Y-%m-%d").map(|x| x.format("%-d %B %Y").to_string()).unwrap_or_default()
    } else {
        t.0.get(..4).unwrap_or("").trim_start_matches('0').to_string()
    }
}

fn lay_person(s: Someone, token: u64) {
    let p = pv();
    let e = &s.record;
    let wiki = e.at("sitelinks").at("enwiki").s("title").to_string();
    let label = e.at("labels").at("en").s("value").to_string();
    p.set_name(if label.is_empty() { shape::plain_title(&wiki) } else { label }.into());
    pw(|x| x.person_wiki = wiki);
    if !s.face.is_empty() {
        images::when(&s.face, Size::Large, move |img| {
            if pw(|x| x.person_token) == token {
                pv().set_face(img);
            }
        });
    }
    let name = |id: i64| s.names.get(&id).map(|l| l.name.clone()).unwrap_or_default();
    let time = |prop: &str| shape::statements(e, prop).first().and_then(|st| shape::time_of(st.at("mainsnak")));
    let place = |prop: &str| shape::items(e, prop).into_iter().map(name).find(|n| !n.is_empty()).unwrap_or_default();
    let (born, died) = (time("P569"), time("P570"));
    let age = |to: Option<&(String, i64)>| -> Option<i64> {
        let b = born.as_ref().filter(|b| b.1 >= 11)?;
        let a = chrono::NaiveDate::parse_from_str(&b.0, "%Y-%m-%d").ok()?;
        let end = match to {
            Some(t) if t.1 >= 11 => chrono::NaiveDate::parse_from_str(&t.0, "%Y-%m-%d").ok()?,
            Some(_) => return None,
            None => Local::now().date_naive(),
        };
        Some(end.years_since(a)? as i64)
    };
    let mut life = Vec::new();
    if let Some(b) = &born {
        let mut line = format!("Born {}", long_day(b));
        let at = place("P19");
        if !at.is_empty() {
            line.push_str(&format!(" in {at}"));
        }
        if died.is_none() {
            if let Some(a) = age(None) {
                line.push_str(&format!(" ({a})"));
            }
        }
        life.push(line);
    }
    if let Some(d) = &died {
        let a = age(Some(d)).map(|a| format!(", aged {a}")).unwrap_or_default();
        let at = place("P20");
        let at = if at.is_empty() { String::new() } else { format!(" in {at}") };
        life.push(format!("{} {}{at}{a}", if born.is_some() { "died" } else { "Died" }, long_day(d)));
    }
    p.set_life(life.join(" · ").into());
    let bio = if s.bio.is_empty() { capitalised(e.at("descriptions").at("en").s("value")) } else { s.bio.clone() };
    p.set_bio_long(bio.len() > 700);
    p.set_bio(bio.into());

    // their films: each part they had in each
    let by_id: std::collections::HashMap<i64, F> = s.films.iter().map(|f| (f.id, f.clone())).collect();
    let mut all: Vec<(String, F, String)> = Vec::new();
    for c in &s.credits {
        let Some(mut f) = by_id.get(&c.film).cloned() else { continue };
        if c.date.len() >= 4 {
            f.year = c.date[..4].to_string();
            f.date = c.date.clone();
        }
        f.fame = c.fame;
        let (dept, job) = department_of(&c.job);
        let role = if dept == "Acting" && job.is_empty() {
            if c.character.is_empty() { String::new() } else { format!("as {}", c.character) }
        } else {
            job.to_string()
        };
        all.push((dept.to_string(), f, role));
    }
    let films: Vec<F> = all.iter().map(|x| x.1.clone()).collect();
    remember_films(&films);
    // the parts, most films first
    let mut depts: Vec<(String, usize)> = Vec::new();
    let mut counted = std::collections::HashSet::new();
    for (d, f, _) in &all {
        if !counted.insert((d.clone(), f.id)) {
            continue;
        }
        match depts.iter_mut().find(|x| x.0 == *d) {
            Some(x) => x.1 += 1,
            None => depts.push((d.clone(), 1)),
        }
    }
    depts.sort_by(|a, b| b.1.cmp(&a.1));
    let dept = depts.first().map(|d| d.0.clone()).unwrap_or_default();
    p.set_departments(ModelRc::new(VecModel::from(
        depts.iter().map(|(d, n)| Choice { key: d.clone().into(), label: format!("{d} · {n}").into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    p.set_department(dept.clone().into());
    // known for: their best-known films, each once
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
    uniq.sort_by(|a, b| b.fame.cmp(&a.fame));
    p.set_known(model(super::rows_of(&uniq.into_iter().take(12).collect::<Vec<_>>(), |_| String::new())));
    let figures = vec![
        Stat { value: n_films.to_string().into(), label: "films".into() },
        Stat { value: seen.to_string().into(), label: "you've watched".into() },
        Stat { value: listed.to_string().into(), label: "on your watchlist".into() },
    ];
    p.set_figures(ModelRc::new(VecModel::from(figures)));
    let jobs: Vec<String> = shape::items(e, "P106").into_iter().map(name).filter(|n| !n.is_empty()).take(3).collect();
    p.set_known_for(
        if jobs.is_empty() { format!("{dept} · {}", super::films_word(n_films).to_lowercase()) } else { format!("{} · {}", capitalised(&shape::names(&jobs)), super::films_word(n_films).to_lowercase()) }
            .into(),
    );
    pw(|x| x.credits = all);
    lay_work();
    // their lengths and makers, for the lines
    super::details_for(films.iter().map(|f| f.id).collect(), || {
        if pv().get_name().is_empty() {
            return;
        }
        lay_work();
    });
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
    p.set_work_line(format!("{} in {}, newest first.", super::films_word(n), dept.to_lowercase()).into());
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

/// A set's item number from its address, with or without its Q.
fn set_item(id: &str) -> i64 {
    id.trim_start_matches('Q').parse().unwrap_or(0)
}

/// What's read about a set: its name, its line, its words, its logo.
struct SetHead {
    name: String,
    line: String,
    overview: String,
    logo: String,
}

fn load_set(key: &str, again: bool) {
    let s = sv();
    let key = key.to_string();
    let same = pw(|p| p.set_key == key);
    if same && !again && !s.get_name().is_empty() {
        return;
    }
    let token = pw(|p| {
        p.set_key = key.clone();
        p.set_token += 1;
        p.set_next = None;
        p.ordered.clear();
        p.set_token
    });
    if !same {
        s.set_sort("known".into());
        s.set_name("".into());
        s.set_still(Default::default());
        s.set_logo(Default::default());
        s.set_overview("".into());
        s.set_line("".into());
        s.set_figures(ModelRc::default());
    }
    s.set_key(key.clone().into());
    s.set_error("".into());
    s.set_loading(true);
    s.set_more(false);
    let m = model_rc(Vec::new());
    pw(|p| p.set_films = Some(m.clone()));
    s.set_films(ModelRc::from(m));
    let (kind, id) = key.split_once(':').unwrap_or(("", ""));
    let (kind, id) = (kind.to_string(), set_item(id));
    s.set_ordered(kind == "series");
    s.set_kind(
        match kind.as_str() {
            "series" => "A SERIES",
            "company" => "A STUDIO",
            "about" => "FILMS ABOUT",
            _ => "A KIND OF FILM",
        }
        .into(),
    );
    pool::bg(
        move || -> Result<SetHead, String> {
            let e = lookup::record(id)?;
            let wiki = e.at("sitelinks").at("enwiki").s("title").to_string();
            let label = e.at("labels").at("en").s("value").to_string();
            let description = e.at("descriptions").at("en").s("value").to_string();
            let mut line = Vec::new();
            if kind == "company" {
                let founded = shape::statements(&e, "P571").first().and_then(|st| shape::time_of(st.at("mainsnak"))).map(|t| t.0[..4].trim_start_matches('0').to_string());
                let mut want = shape::items(&e, "P159");
                want.extend(shape::items(&e, "P17"));
                let names = lookup::labels(&want);
                let place = |p: &str| shape::items(&e, p).into_iter().filter_map(|i| names.get(&i)).map(|l| l.name.clone()).find(|n| !n.is_empty());
                if let Some(y) = founded.filter(|y| !y.is_empty()) {
                    line.push(format!("Founded {y}"));
                }
                if let Some(h) = place("P159").or_else(|| place("P17")) {
                    line.push(h);
                }
            }
            let overview = if wiki.is_empty() {
                capitalised(&description)
            } else {
                lookup::intros(std::slice::from_ref(&wiki)).get(&wiki).cloned().map(|t| super::first_paragraphs(&t, 2)).unwrap_or_else(|| capitalised(&description))
            };
            let logo = shape::texts(&e, "P154")
                .into_iter()
                .next()
                .map(|f| {
                    let name: String = url::form_urlencoded::byte_serialize(f.replace(' ', "_").as_bytes()).collect();
                    format!("https://commons.wikimedia.org/wiki/Special:FilePath/{name}?width=300")
                })
                .unwrap_or_default();
            let name = if kind == "genre" { capitalised(&shape::genre_word(&label)) } else if kind == "about" { capitalised(&label) } else { label };
            if line.is_empty() && kind != "series" && !description.is_empty() && !overview.contains(&description) {
                line.push(capitalised(&description));
            }
            Ok(SetHead { name, line: line.join(" · "), overview, logo })
        },
        move |res| {
            if pw(|p| p.set_token) != token {
                return;
            }
            let s = sv();
            match res {
                Ok(h) => {
                    let key = pw(|p| p.set_key.clone());
                    let kind = key.split_once(':').map(|k| k.0.to_string()).unwrap_or_default();
                    s.set_name(h.name.into());
                    s.set_overview(h.overview.into());
                    s.set_line(h.line.into());
                    if !h.logo.is_empty() {
                        images::when(&h.logo, Size::Thumb, move |img| {
                            if pw(|p| p.set_token) == token {
                                sv().set_logo(img);
                            }
                        });
                    }
                    if kind == "series" {
                        series(id, token);
                    } else {
                        fetch_set(0);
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

/// A series' films, in order.
fn series(id: i64, token: u64) {
    pool::bg(
        move || -> Result<Vec<F>, String> {
            let parts = lookup::series(id)?;
            let titles: Vec<String> = parts.iter().map(|p| p.2.clone()).filter(|t| !t.is_empty()).collect();
            let found = lookup::films_titled(&titles, false, WEEK)?;
            let by: std::collections::HashMap<String, F> = found.into_iter().map(|f| (f.wiki.clone(), f)).collect();
            let mut out = Vec::new();
            let without: Vec<i64> = parts.iter().filter(|p| p.2.is_empty()).map(|p| p.0).collect();
            let named = lookup::labels(&without);
            for (fid, date, article) in parts {
                let mut f = match by.get(&article) {
                    Some(f) if !article.is_empty() => f.clone(),
                    _ => match named.get(&fid) {
                        Some(l) if !l.name.is_empty() => F { id: fid, title: l.name.clone(), ..Default::default() },
                        _ => continue,
                    },
                };
                if date.len() >= 10 {
                    f.date = date.clone();
                }
                if date.len() >= 4 {
                    f.year = date[..4].to_string();
                }
                out.push(f);
            }
            Ok(out)
        },
        move |res| {
            if pw(|p| p.set_token) != token {
                return;
            }
            let s = sv();
            s.set_loading(false);
            match res {
                Ok(parts) => {
                    remember_films(&parts);
                    let ids: Vec<i64> = parts.iter().map(|f| f.id).collect();
                    if let Some(m) = pw(|p| p.set_films.clone()) {
                        for r in super::rows_of(&parts, date_note) {
                            m.push(r);
                        }
                    }
                    let seen = parts.iter().filter(|f| store::watched(f.id)).count();
                    pw(|p| p.ordered = parts.clone());
                    s.set_figures(ModelRc::new(VecModel::from(vec![
                        Stat { value: parts.len().to_string().into(), label: "films".into() },
                        Stat { value: seen.to_string().into(), label: "you've watched".into() },
                    ])));
                    if s.get_line().is_empty() {
                        s.set_line(span_of(&parts).into());
                    }
                    set_still(&parts, token);
                    super::details_for(ids, || {
                        super::marks_changed();
                        relay_ordered();
                    });
                }
                Err(e) => s.set_error(e.into()),
            }
        },
    );
}

/// The set's screen: the first of its films with a picture, made wide.
fn set_still(films: &[F], token: u64) {
    if let Some(f) = films.iter().find(|f| !f.still.is_empty() || !f.poster.is_empty()) {
        let url = super::still_of(f);
        images::when(&url, Size::Large, move |img| {
            if pw(|p| p.set_token) == token && sv().get_still().size().width == 0 {
                sv().set_still(img);
            }
        });
    }
}

fn date_note(f: &F) -> String {
    if !f.date.is_empty() {
        shape::day(&f.date, super::this_year() + 100)
    } else if !f.year.is_empty() {
        f.year.clone()
    } else {
        "Its date isn't known yet".into()
    }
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

/// A series' lines again, with their lengths known.
fn relay_ordered() {
    let parts = pw(|p| p.ordered.clone());
    if let Some(m) = pw(|p| p.set_films.clone()) {
        for (i, f) in parts.iter().enumerate() {
            if let Some(old) = m.row_data(i) {
                let mut r = row(f, date_note(f));
                r.poster = old.poster;
                r.still = old.still;
                m.set_row_data(i, r);
            }
        }
    }
}

fn fetch_set(offset: i64) {
    let s = sv();
    let key = pw(|p| p.set_key.clone());
    let (kind, id) = key.split_once(':').map(|(k, i)| (k.to_string(), set_item(i))).unwrap_or_default();
    let sort = s.get_sort().to_string();
    let token = pw(|p| p.set_token);
    if offset > 0 {
        s.set_loading_more(true);
    }
    pool::bg(
        move || {
            let prop = match kind.as_str() {
                "company" => "P272",
                "about" => "P921",
                _ => "P136",
            };
            let how = if sort == "random" { "random" } else { "incoming_links_desc" };
            lookup::films_with(prop, id, how, offset)
        },
        move |res| {
            if pw(|p| p.set_token) != token {
                return;
            }
            let s = sv();
            s.set_loading(false);
            s.set_loading_more(false);
            match res {
                Ok((films, next, total)) => {
                    remember_films(&films);
                    let random = s.get_sort() == "random";
                    let next = if random { Some(offset + 40) } else { next };
                    pw(|p| p.set_next = next.filter(|n| *n < 10_000 && *n < total.max(1)));
                    s.set_more(pw(|p| p.set_next.is_some()));
                    if let Some(m) = pw(|p| p.set_films.clone()) {
                        let have: std::collections::HashSet<i32> = (0..m.row_count()).filter_map(|i| m.row_data(i)).map(|r| r.id).collect();
                        for f in films.iter().filter(|f| !have.contains(&(f.id as i32))) {
                            m.push(row(f, String::new()));
                        }
                    }
                    if offset == 0 {
                        s.set_figures(ModelRc::new(VecModel::from(vec![Stat { value: fmt::grouped(total).into(), label: "films".into() }])));
                        set_still(&films, token);
                    }
                    super::details_for(films.iter().map(|f| f.id).collect(), super::relines);
                }
                Err(e) => toast::bad(&e),
            }
        },
    );
}

/// A series, played in order: the films of it that play here.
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

//! A film's own page: its Wikidata record and its Wikipedia article, the
//! ways to watch it here, and you and it (your rating, your lists, when you
//! watched it).

use super::lookup::{self, Article};
use super::shape::{self, Details, Film as F};
use super::watch::{self, Source};
use super::wiki::{self, MONTH};
use super::{fl, ia, library, minutes_of, model, region, row, store, this_year, with};
use crate::api::Get;
use crate::images::{self, Size};
use crate::{Choice, CreditLine, FilmFact, FilmPerson, FilmSource, FilmView, fmt, nav, pool, toast, ui};
use chrono::{Local, TimeZone};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// A way to play it here.
#[derive(Clone)]
enum Src {
    File(store::Local),
    Archive(ia::Item, String),
    Trailer(String, String),
}

#[derive(Default)]
struct Page {
    id: i64,
    token: u64,
    details: Option<Details>,
    sources: Vec<(String, Src)>,
    best: String,
    loaded: bool,
}

thread_local! {
    static T: RefCell<Page> = RefCell::new(Page::default());
}

fn tw<R>(f: impl FnOnce(&mut Page) -> R) -> R {
    T.with(|t| f(&mut t.borrow_mut()))
}

fn v() -> FilmView<'static> {
    ui().global::<FilmView>()
}

pub fn init() {
    let fv = v();
    fv.on_play(|k| play(&k));
    fv.on_pick_size(|_, size| {
        // a size chosen here is the size films play at, as in the player's menu
        if let Ok(h) = size.trim_end_matches('p').parse::<i64>() {
            crate::local::set("film_quality", json!(h));
        }
        lay_sources();
    });
    fv.on_toggle_list(|| {
        let id = tw(|t| t.id);
        super::toggle_watchlist(id, None);
    });
    fv.on_toggle_favourite(toggle_favourite);
    fv.on_rate(|r| rate(r as f64));
    fv.on_mark_seen(mark_seen);
    fv.on_unmark_seen(|| {
        let id = tw(|t| t.id);
        store::unmark_watched(id, false);
        super::marks_changed();
        marks_changed(id);
        toast::say("Taken out of the diary");
    });
    fv.on_toggle_save(|| {
        let Some(f) = film() else { return };
        let item = super::saved_item(&f);
        crate::store::remember(&item);
        crate::actions::toggle_save(item.s("id"));
    });
    fv.on_trailer(|| {
        let key = tw(|t| t.sources.iter().find(|(k, _)| k.starts_with("trailer:")).map(|(k, _)| k.clone()));
        if let Some(k) = key {
            play(&k);
        }
    });
    fv.on_open_link(|l| open_link(&l));
    fv.on_copy_link(|| {
        let Some(f) = film() else { return };
        let url = if f.wiki.is_empty() { format!("https://www.wikidata.org/wiki/Q{}", f.id) } else { shape::article_url(&f.wiki) };
        crate::actions::copy(&url);
        toast::say("Link copied");
    });
}

pub(crate) fn open_link(l: &str) {
    if l.starts_with("film") {
        fl().invoke_go_to(l.into());
    } else if l.starts_with("https://") || l.starts_with("http://") {
        crate::actions::open_web(l);
    }
}

fn film() -> Option<F> {
    let (id, d) = tw(|t| (t.id, t.details.as_ref().map(|d| d.film.clone())));
    d.or_else(|| (id > 0).then(|| super::known_or_brief(id)))
}

pub fn show(id: i64, again: bool) {
    if id <= 0 {
        return;
    }
    let fv = v();
    let same = tw(|t| t.id == id && t.loaded);
    if same && !again {
        you();
        return;
    }
    let token = tw(|t| {
        if t.id != id {
            t.details = None;
            t.sources.clear();
            t.best.clear();
            t.loaded = false;
        }
        t.id = id;
        t.token += 1;
        t.token
    });
    fv.set_id(id as i32);
    fv.set_error("".into());
    fv.set_loading(true);
    if !same {
        fv.set_tab("watch".into());
        // what's known already, while the rest comes
        let known = super::known_or_brief(id);
        fv.set_film(row(&known, String::new()));
        fv.set_overview(known.overview.clone().into());
        fv.set_still(Default::default());
        fv.set_original("".into());
        fv.set_credit("".into());
        fv.set_starring("".into());
        fv.set_kicker(super::year_of(&known).into());
        fv.set_sources(ModelRc::default());
        fv.set_best("".into());
        fv.set_sources_loading(true);
        fv.set_elsewhere("".into());
        fv.set_credits(ModelRc::default());
        fv.set_cast(ModelRc::default());
        fv.set_like(ModelRc::default());
        fv.set_like_loading(true);
        fv.set_set_films(ModelRc::default());
        fv.set_facts(ModelRc::default());
        fv.set_keywords(ModelRc::default());
        fv.set_links(ModelRc::default());
        fv.set_stills(ModelRc::default());
        fv.set_posters(ModelRc::default());
        fv.set_scores(ModelRc::default());
        fv.set_reception("".into());
        fv.set_story("".into());
        fv.set_source_note("".into());
        fv.set_releases(ModelRc::default());
        let wide = super::still_of(&known);
        if !wide.is_empty() {
            images::when(&wide, Size::Large, move |img| {
                if tw(|t| t.token) == token && v().get_still().size().width == 0 {
                    v().set_still(img);
                }
            });
        }
    }
    you();
    let country = super::region_item();
    pool::bg(
        move || -> Result<(Details, Option<Article>), String> {
            let e = lookup::record(id)?;
            let names = lookup::labels(&shape::names_needed(&e));
            let mut d = shape::details(id, &e, &names);
            d.free = shape::free_words(&e, &names, country, this_year()).unwrap_or_default();
            let art = if d.film.wiki.is_empty() { None } else { lookup::article(&d.film.wiki).ok() };
            if let Some(a) = &art {
                d.film.poster = a.picture.clone();
            }
            d.film.overview = match &art {
                Some(a) => a.parts.first().map(|p| p.1.clone()).unwrap_or_default(),
                None => e.at("descriptions").at("en").s("value").to_string(),
            };
            Ok((d, art))
        },
        move |res| {
            if tw(|t| t.token) != token {
                return;
            }
            let fv = v();
            fv.set_loading(false);
            match res {
                Ok((d, art)) => {
                    super::remember_films(std::slice::from_ref(&d.film));
                    with(|x| {
                        let f = x.facts.entry(id).or_default();
                        if d.film.minutes > 0 {
                            f.minutes = d.film.minutes;
                        }
                        if !d.film.maker.is_empty() {
                            f.directors = d.crew.iter().find(|c| c.0 == "Directed by").map(|c| c.1.iter().map(|p| p.name.clone()).collect()).unwrap_or_default();
                        }
                        f.year = d.film.year.clone();
                        f.genres = d.film.genres.clone();
                        if let Some(k) = x.known.get_mut(&id) {
                            k.poster = if d.film.poster.is_empty() { k.poster.clone() } else { d.film.poster.clone() };
                            k.year = d.film.year.clone();
                            if d.film.minutes > 0 {
                                k.minutes = d.film.minutes;
                            }
                            k.maker = d.film.maker.clone();
                            k.genres = d.film.genres.clone();
                            k.overview = d.film.overview.clone();
                        }
                    });
                    store::remember(id, super::brief_of(&super::known_or_brief(id)));
                    tw(|t| {
                        t.details = Some(d.clone());
                        t.loaded = true;
                    });
                    lay(&d, art.as_ref(), token);
                    find_sources(id, token);
                    more(&d, token);
                    super::relines();
                }
                Err(e) => fv.set_error(e.into()),
            }
        },
    );
}

/// The parts that take longer: faces, pictures, films like it, its series.
fn more(d: &Details, token: u64) {
    let id = d.film.id;
    let (wiki, poster) = (d.film.wiki.clone(), d.film.poster.clone());
    let mut people: Vec<String> = d.cast.iter().map(|p| p.wiki.clone()).collect();
    people.extend(d.crew.iter().flat_map(|c| c.1.iter().map(|p| p.wiki.clone())));
    people.retain(|t| !t.is_empty());
    people.sort();
    people.dedup();
    let series = d.series.first().map(|s| s.0);
    pool::bg(
        move || (lookup::faces(&people), if wiki.is_empty() { Vec::new() } else { lookup::stills(&wiki, &poster) }),
        move |(faces, stills)| {
            if tw(|t| t.token) != token {
                return;
            }
            let fv = v();
            let put = |m: ModelRc<FilmPerson>| {
                for i in 0..m.row_count() {
                    let Some(mut p) = m.row_data(i) else { continue };
                    if let Some(url) = faces.get(p.wiki.as_str()) {
                        p.face_url = url.clone().into();
                        p.face = images::get(url, Size::Face);
                        m.set_row_data(i, p);
                    }
                }
            };
            put(fv.get_cast());
            for l in fv.get_credits().iter() {
                put(l.people);
            }
            // the screen: a still from the article, if it has one
            if let Some(first) = stills.first() {
                let url = first.clone();
                images::when(&url, Size::Large, move |img| {
                    if tw(|t| t.token) == token {
                        v().set_still(img);
                    }
                });
            }
            fv.set_stills(model(
                stills
                    .iter()
                    .take(24)
                    .map(|u| crate::Film { still: images::get(u, Size::Large), still_url: u.clone().into(), ..Default::default() })
                    .collect(),
            ));
        },
    );
    pool::bg(
        move || {
            let like = lookup::films_titled(&lookup::like_it(id), false, MONTH).unwrap_or_default();
            let set = series.map(|s| (s, lookup::series(s).unwrap_or_default()));
            (like, set)
        },
        move |(like, set)| {
            if tw(|t| t.token) != token {
                return;
            }
            let fv = v();
            fv.set_like_loading(false);
            super::remember_films(&like);
            let like: Vec<F> = like.into_iter().filter(|f| f.id != id).take(18).collect();
            fv.set_like(model(super::rows_of(&like, |_| String::new())));
            let mut ids: Vec<i64> = like.iter().map(|f| f.id).collect();
            if let Some((sid, parts)) = set {
                if parts.len() > 1 {
                    let name = tw(|t| t.details.as_ref().and_then(|d| d.series.first().map(|s| s.1.clone()))).unwrap_or_default();
                    let titles: Vec<String> = parts.iter().map(|p| p.2.clone()).filter(|t| !t.is_empty()).collect();
                    let at = parts.iter().position(|p| p.0 == id).map(|i| i + 1).unwrap_or(0);
                    fv.set_set_name(name.into());
                    fv.set_set_id(sid as i32);
                    fv.set_set_at(at as i32);
                    fv.set_set_count(parts.len() as i32);
                    let dates: std::collections::HashMap<String, String> = parts.iter().map(|p| (p.2.clone(), p.1.clone())).collect();
                    pool::bg(
                        move || lookup::films_titled(&titles, false, MONTH).unwrap_or_default(),
                        move |films| {
                            if tw(|t| t.token) != token {
                                return;
                            }
                            let mut films = films;
                            for f in &mut films {
                                if let Some(d) = dates.get(&f.wiki).filter(|d| d.len() >= 4) {
                                    f.year = d[..4].to_string();
                                }
                            }
                            super::remember_films(&films);
                            v().set_set_films(model(super::rows_of(&films, |_| String::new())));
                        },
                    );
                }
            }
            ids.sort_unstable();
            super::details_for(ids, super::relines);
        },
    );
}

/// The page from the record and the article.
fn lay(d: &Details, art: Option<&Article>, token: u64) {
    let fv = v();
    let f = &d.film;
    let id = f.id;
    let reg = region();
    let country = super::prefs::region_item(&reg);
    let this = this_year();
    fv.set_film(row(&super::known_or_brief(id), String::new()));
    fv.set_overview(super::first_paragraphs(&f.overview, 2).into());
    fv.set_original(if d.original.is_empty() { String::new() } else { format!("{} · its original title", d.original) }.into());
    fv.set_credit(if f.maker.is_empty() { String::new() } else { format!("Directed by {}", f.maker) }.into());
    let cert = country.and_then(|c| d.certificates.iter().find(|x| x.0 == c)).map(|x| x.1.clone()).unwrap_or_default();
    let mut kicker = vec![f.year.clone()];
    // its kinds, those its article names first
    let mut kinds_named: Vec<String> = f.genres.clone();
    let lead = f.overview.to_lowercase();
    kinds_named.sort_by_key(|g| lead.find(&shape::genre_word(g).to_lowercase()).unwrap_or(usize::MAX));
    let kinds = super::genre_words(id, &kinds_named, 3);
    if !kinds.is_empty() {
        kicker.push(kinds);
    }
    if !cert.is_empty() {
        kicker.push(cert.clone());
    }
    fv.set_kicker(kicker.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ").to_uppercase().into());
    // the screen: its poster made wide, until a still comes
    let wide = super::still_of(f);
    if !wide.is_empty() && fv.get_still().size().width == 0 {
        images::when(&wide, Size::Large, move |img| {
            if tw(|t| t.token) == token && v().get_still().size().width == 0 {
                v().set_still(img);
            }
        });
    }

    // the credits: the roles behind the camera, then the cast
    let lines: Vec<CreditLine> = d
        .crew
        .iter()
        .map(|(role, people)| CreditLine { role: role.clone().into(), people: people_model(people.iter().map(|p| person_row(p, "")).collect()) })
        .collect();
    fv.set_credits(ModelRc::new(VecModel::from(lines)));
    // the stars as the article bills them
    let mut cast = d.cast.clone();
    shape::by_mention(&mut cast, &f.overview, |p| p.name.as_str());
    let leads: Vec<String> = cast.iter().take(4).map(|p| p.name.clone()).collect();
    fv.set_starring(if leads.is_empty() { String::new() } else { format!("With {}", shape::names(&leads)) }.into());
    fv.set_cast(people_model(cast.iter().take(40).map(|p| person_row(p, &p.role)).collect()));

    // the article: the story, and how it was received
    let parts = art.map(|a| a.parts.clone()).unwrap_or_default();
    fv.set_story(shape::section(&parts, &["Plot", "Synopsis", "Plot summary", "Premise", "Summary", "Story"], &["plot"]).unwrap_or("").to_string().into());
    fv.set_reception(shape::section(&parts, &["Reception", "Critical reception", "Critical response", "Release and reception"], &["reception", "critical"]).unwrap_or("").to_string().into());
    fv.set_scores(ModelRc::new(VecModel::from(
        d.scores.iter().map(|(site, score)| FilmFact { label: site.clone().into(), value: score.clone().into(), link: "".into() }).collect::<Vec<_>>(),
    )));
    fv.set_source_note(
        if f.wiki.is_empty() {
            "From Wikidata. English Wikipedia has no article on it yet.".to_string()
        } else {
            format!("From Wikipedia's article “{}”, under the Creative Commons Attribution-ShareAlike licence (CC BY-SA 4.0), and from Wikidata.", f.wiki)
        }
        .into(),
    );
    fv.set_article_link(if f.wiki.is_empty() { String::new() } else { shape::article_url(&f.wiki) }.into());

    // the facts
    let mut facts: Vec<FilmFact> = Vec::new();
    let fact = |label: &str, value: String, link: String| FilmFact { label: label.into(), value: value.into(), link: link.into() };
    let here = country.and_then(|c| d.releases.iter().find(|r| r.places.contains(&c) && r.precision >= 11));
    let first = shape::first_release(&d.releases);
    if let Some(r) = here {
        facts.push(fact("Out here", format!("{} in {}", shape::day(&r.date, this + 100), super::prefs::region_name(&reg)), String::new()));
    }
    if let Some(r) = first.filter(|r| here.is_none_or(|h| h.date != r.date)) {
        let when = if r.precision >= 11 { shape::day(&r.date, this + 100) } else { r.date[..4].to_string() };
        facts.push(fact(if here.is_some() { "First out" } else { "Released" }, when, String::new()));
    }
    if f.minutes > 0 {
        facts.push(fact("Runs", format!("{} ({} minutes)", shape::runtime(f.minutes), f.minutes), String::new()));
    }
    if !cert.is_empty() {
        facts.push(fact("Certificate", format!("{cert} in {}", super::prefs::region_name(&reg)), String::new()));
    }
    // a label once, over the facts it heads
    fn under(facts: &mut Vec<FilmFact>, label: &str, value: String, link: String) {
        let shown = if facts.iter().any(|x| x.label == label) { "" } else { label };
        facts.push(FilmFact { label: shown.into(), value: value.into(), link: link.into() });
    }
    for (gid, name) in &d.genres {
        under(&mut facts, "Kind", capital(&shape::genre_word(name)), format!("film-set:genre:{gid}"));
    }
    for (cid, name) in &d.companies {
        under(&mut facts, "Made by", name.clone(), format!("film-set:company:{cid}"));
    }
    for (sid, name) in &d.series {
        under(&mut facts, "Part of", name.clone(), format!("film-set:series:{sid}"));
    }
    if let Some((pid, name)) = &d.follows {
        facts.push(fact("Follows", name.clone(), format!("film:{pid}")));
    }
    if let Some((nid, name)) = &d.followed_by {
        facts.push(fact("Followed by", name.clone(), format!("film:{nid}")));
    }
    for (bid, name, desc) in &d.based_on {
        let what = if desc.is_empty() { name.clone() } else { format!("{name}, {desc}") };
        let link = if desc.contains("film") { format!("film:{bid}") } else { String::new() };
        under(&mut facts, "Based on", what, link);
    }
    let mut join = |label: &str, many: &str, v: &[String]| {
        if !v.is_empty() {
            facts.push(fact(if v.len() > 1 { many } else { label }, v.join(", "), String::new()));
        }
    };
    join("Country", "Countries", &d.countries);
    join("Language", "Languages", &d.languages);
    join("Set in", "Set in", &d.set_in);
    join("Filmed in", "Filmed in", &d.filmed_in);
    join("Distributed by", "Distributed by", &d.distributors);
    if !d.colour.is_empty() {
        facts.push(fact("Colour", capital(&d.colour), String::new()));
    }
    if !d.budget.is_empty() {
        facts.push(fact("Budget", d.budget.clone(), String::new()));
    }
    if !d.box_office.is_empty() {
        facts.push(fact("Box office", d.box_office.clone(), String::new()));
    }
    for a in &d.awards {
        let shown = if facts.iter().any(|x| x.label == "Won") { "" } else { "Won" };
        facts.push(fact(shown, a.clone(), String::new()));
    }
    if d.nominations > d.awards.len() {
        facts.push(fact(if d.awards.is_empty() { "Awards" } else { "" }, format!("Nominated {} times in all", d.nominations), String::new()));
    }
    fv.set_facts(ModelRc::new(VecModel::from(facts)));
    fv.set_keywords(ModelRc::new(VecModel::from(
        d.subjects.iter().map(|(k, n)| Choice { key: k.to_string().into(), label: capital(n).into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    let mut links = Vec::new();
    if !f.wiki.is_empty() {
        links.push(fact("Wikipedia", String::new(), shape::article_url(&f.wiki)));
    }
    links.push(fact("Wikidata", String::new(), format!("https://www.wikidata.org/wiki/Q{id}")));
    if !d.imdb.is_empty() {
        links.push(fact("IMDb", String::new(), format!("https://www.imdb.com/title/{}/", d.imdb)));
    }
    if !d.letterboxd.is_empty() {
        links.push(fact("Letterboxd", String::new(), format!("https://letterboxd.com/film/{}/", d.letterboxd)));
    }
    if !d.rotten.is_empty() {
        links.push(fact("Rotten Tomatoes", String::new(), format!("https://www.rottentomatoes.com/{}", d.rotten)));
    }
    if !d.metacritic.is_empty() {
        links.push(fact("Metacritic", String::new(), format!("https://www.metacritic.com/{}", d.metacritic)));
    }
    if !d.tmdb.is_empty() {
        links.push(fact("TMDB", String::new(), format!("https://www.themoviedb.org/movie/{}", d.tmdb)));
    }
    if d.homepage.starts_with("https://") || d.homepage.starts_with("http://") {
        links.push(fact("Its own site", String::new(), d.homepage.clone()));
    }
    fv.set_links(ModelRc::new(VecModel::from(links)));
    fv.set_elsewhere(justwatch(&f.title, &reg).into());
    // how it came out, by country
    fv.set_releases(ModelRc::new(VecModel::from(
        d.releases
            .iter()
            .filter(|r| r.precision >= 11)
            .take(24)
            .map(|r| {
                let places: Vec<String> = r.places.iter().filter_map(|p| if *p == 13780930 { Some("Worldwide".to_string()) } else { d.places.get(p).cloned() }).collect();
                Choice { label: if places.is_empty() { "Anywhere".into() } else { places.join(", ").into() }, note: shape::day(&r.date, this + 100).into(), ..Default::default() }
            })
            .collect::<Vec<_>>(),
    )));

    // pictures: its poster (the article's stills come after)
    let posters: Vec<crate::Film> =
        if f.poster.is_empty() { Vec::new() } else { vec![crate::Film { poster: images::get(&f.poster, Size::Thumb), poster_url: f.poster.clone().into(), ..Default::default() }] };
    fv.set_posters(model(posters));
    you();
}

/// Where to look for it streaming: JustWatch's search, in your country.
fn justwatch(title: &str, region: &str) -> String {
    let cc = match region.to_ascii_lowercase().as_str() {
        "gb" => "uk".to_string(),
        c => c.to_string(),
    };
    let q: String = url::form_urlencoded::byte_serialize(title.as_bytes()).collect();
    format!("https://www.justwatch.com/{cc}/search?q={q}")
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

pub(crate) fn person_row(p: &shape::Person, role: &str) -> FilmPerson {
    let url = p.face.clone();
    FilmPerson {
        id: p.id as i32,
        name: p.name.clone().into(),
        role: role.into(),
        face: if url.is_empty() { Default::default() } else { images::get(&url, Size::Face) },
        face_url: url.into(),
        wiki: p.wiki.clone().into(),
        seen: 0,
    }
}

pub(crate) fn people_model(rows: Vec<FilmPerson>) -> ModelRc<FilmPerson> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |p: &mut FilmPerson, url, img| {
        if p.face_url == url {
            p.face = img.clone();
            true
        } else {
            false
        }
    });
    ModelRc::from(m)
}

// ── ways to watch it ────────────────────────────────────────────────────────

/// Your files, then the Internet Archive (if it has a free copy), then the trailer.
fn find_sources(id: i64, token: u64) {
    let Some(d) = tw(|t| t.details.clone()) else { return };
    let mut sources: Vec<(String, Src)> = library::files_for(id).into_iter().enumerate().map(|(i, f)| (format!("file:{i}"), Src::File(f))).collect();
    if !d.trailer.is_empty() {
        sources.push((format!("trailer:{}", d.trailer), Src::Trailer(d.trailer.clone(), "Its trailer".into())));
    }
    tw(|t| t.sources = sources);
    lay_sources();
    // the Archive is asked only for a film Wikidata says may be shown freely
    let archive_on = store::read(|x| x.archive);
    let why = if !archive_on {
        "It isn't in your folders, and looking on the Internet Archive is switched off in Settings → Films."
    } else if d.free.is_empty() {
        "It isn't in your folders. Wikidata doesn't record it as public domain or under an open licence, so Tubcal doesn't look for it on the Internet Archive."
    } else {
        "It isn't in your folders, and the Internet Archive has no copy of it that says it's free to show."
    };
    v().set_not_here(format!("{why} Wikidata knows of no trailer either.").into());
    if !archive_on || d.free.is_empty() {
        v().set_sources_loading(false);
        return;
    }
    let free = d.free.clone();
    let (title, original) = (d.film.title.clone(), d.original.clone());
    let year: i32 = d.film.year.parse().unwrap_or(0);
    let minutes = d.film.minutes as f64;
    let named = d.archive.clone();
    let this = this_year();
    pool::bg(
        move || -> Option<(ia::Item, String)> {
            // (not "ia:find:<id>": 1.8.0 kept TMDB's numbers under that)
            let found = wiki::cached(&format!("ia:found:Q{id}"), MONTH, || {
                // the Archive's copy Wikidata names, when it says so of itself too
                for iid in &named {
                    if let Ok(item) = watch::archive_item(iid) {
                        if !item.rungs.is_empty() && ia::free(&item.licence, year, this) {
                            return Ok(json!({ "id": item.id, "licence": item.licence, "year": year }));
                        }
                    }
                }
                let mut doc = ia::find(&title, year, minutes, this)?;
                if doc.is_none() && !original.is_empty() {
                    doc = ia::find(&original, year, minutes, this)?;
                }
                Ok(match doc {
                    Some(d) => json!({ "id": d.id, "licence": d.licence, "year": d.year }),
                    None => Value::Null,
                })
            })
            .ok()?;
            let iid = found.s("id").to_string();
            if iid.is_empty() {
                return None;
            }
            let item = watch::archive_item(&iid).ok()?;
            if item.rungs.is_empty() {
                return None;
            }
            // in Wikidata's words, not the upload's
            Some((item, free))
        },
        move |res| {
            with(|x| {
                x.archive.insert(id, res.as_ref().map(|(it, _)| it.id.clone()).unwrap_or_default());
            });
            if tw(|t| t.token) != token {
                return;
            }
            v().set_sources_loading(false);
            if let Some((item, words)) = res {
                tw(|t| {
                    let at = t.sources.iter().position(|(k, _)| k.starts_with("trailer:")).unwrap_or(t.sources.len());
                    t.sources.insert(at, (format!("archive:{}", item.id), Src::Archive(item.clone(), words)));
                });
                // its page there, beside the other places on the web
                let fv = v();
                let mut links: Vec<FilmFact> = fv.get_links().iter().collect();
                links.push(FilmFact { label: "The Internet Archive".into(), value: "".into(), link: item.page.clone().into() });
                fv.set_links(ModelRc::new(VecModel::from(links)));
                lay_sources();
                super::marks_changed();
            }
        },
    );
}

/// The size films play at: Settings → Films, or the last one picked.
fn wanted_height() -> i64 {
    crate::local::get("film_quality").as_i64().unwrap_or(0)
}

fn lay_sources() {
    let fv = v();
    let (sources, id) = tw(|t| (t.sources.clone(), t.id));
    let want = wanted_height();
    let rows: Vec<FilmSource> = sources
        .iter()
        .map(|(key, s)| match s {
            Src::File(f) => {
                let name = std::path::Path::new(&f.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                FilmSource {
                    key: key.clone().into(),
                    kind: "file".into(),
                    title: "From your folders".into(),
                    note: format!("{name} · {}", library::file_words(f)).into(),
                    sizes: ModelRc::default(),
                    size: "".into(),
                }
            }
            Src::Archive(item, words) => {
                let sizes: Vec<Choice> = item.rungs.iter().map(|r| Choice { key: r.label().into(), label: r.label().into(), note: r.note().into(), ..Default::default() }).collect();
                let pick = item.rungs.iter().find(|r| want == 0 || r.height <= want).or(item.rungs.last());
                let size = pick.map(|r| r.label()).unwrap_or_default();
                let detail = pick.map(|r| r.note()).filter(|n| !n.is_empty()).map(|n| format!(" · {n}")).unwrap_or_default();
                FilmSource {
                    key: key.clone().into(),
                    kind: "archive".into(),
                    title: "Free from the Internet Archive".into(),
                    note: format!("{words}{detail}").into(),
                    sizes: ModelRc::new(VecModel::from(sizes)),
                    size: size.into(),
                }
            }
            Src::Trailer(_, name) => FilmSource {
                key: key.clone().into(),
                kind: "trailer".into(),
                title: "Trailer".into(),
                note: format!("{name} · on YouTube, in Tubcal's player").into(),
                sizes: ModelRc::default(),
                size: "".into(),
            },
        })
        .collect();
    let best = sources.iter().find(|(_, s)| !matches!(s, Src::Trailer(..))).map(|(k, _)| k.clone()).unwrap_or_default();
    let note = match sources.iter().find(|(k, _)| *k == best).map(|(_, s)| s) {
        Some(Src::File(f)) => format!("From your folders · {}", library::file_words(f)),
        Some(Src::Archive(item, _)) => {
            let h = item.rungs.iter().find(|r| want == 0 || r.height <= want).or(item.rungs.last()).map(|r| r.label()).unwrap_or_default();
            format!("Free from the Internet Archive · {h}")
        }
        _ => String::new(),
    };
    tw(|t| t.best = best.clone());
    fv.set_sources(ModelRc::new(VecModel::from(rows)));
    fv.set_best(best.into());
    fv.set_play_note(note.into());
    let _ = id;
    you();
}

/// Play a way of watching it ("" the best).
fn play(key: &str) {
    let (id, best, sources) = tw(|t| (t.id, t.best.clone(), t.sources.clone()));
    let key = if key.is_empty() { best } else { key.to_string() };
    let Some(src) = sources.into_iter().find(|(k, _)| *k == key).map(|(_, s)| s) else { return };
    let Some(f) = film() else { return };
    let minutes = minutes_of(id);
    match src {
        Src::File(x) => {
            if !std::path::Path::new(&x.path).exists() {
                toast::bad("That file isn't there any more.");
                return;
            }
            watch::play(&f, minutes, Source::File(x.path));
        }
        Src::Archive(item, _) => watch::play(&f, minutes, Source::Archive(item)),
        Src::Trailer(k, _) => crate::player::open_video(&k, None),
    }
}

/// Play a film from wherever it plays best, from a list (not its page).
pub fn play_best(id: i64) {
    if let Some(x) = library::files_for(id).into_iter().next() {
        watch::play(&super::known_or_brief(id), minutes_of(id), Source::File(x.path));
        return;
    }
    let iid = with(|d| d.archive.get(&id).cloned()).unwrap_or_default();
    if iid.is_empty() {
        nav::go(&format!("film:{id}"));
        return;
    }
    let f = super::known_or_brief(id);
    toast::say("Opening it from the Internet Archive");
    pool::bg(
        move || watch::archive_item(&iid),
        move |res| match res {
            Ok(item) if !item.rungs.is_empty() => watch::play(&f, minutes_of(id), Source::Archive(item)),
            Ok(_) => toast::bad("The Internet Archive has no copy of it to play."),
            Err(e) => toast::bad(&e),
        },
    );
}

// ── you and it ──────────────────────────────────────────────────────────────

/// The parts of the page about you: the ticket's play button, where you
/// stopped, your rating, your lists, when you watched it.
fn you() {
    let fv = v();
    let id = tw(|t| t.id);
    if id <= 0 {
        return;
    }
    let minutes = minutes_of(id);
    fv.set_listed(super::listed(id));
    fv.set_favourite(store::favourite(id));
    fv.set_rating(super::my_rating(id).round() as i32);
    fv.set_saved(crate::store::is_saved(&super::saved_id(id)));
    fv.set_runtime(shape::runtime(minutes).into());
    let place = store::place(id).filter(|p| p.dur > 0.0 && p.pos / p.dur < 0.95 && p.pos > 30.0);
    let now = fmt::now();
    match place {
        Some(p) => {
            let left = (p.dur - p.pos).max(0.0);
            fv.set_place((p.pos / p.dur) as f32);
            fv.set_place_note(format!("Stopped {} in, {} · {} left", fmt::length(p.pos), fmt::ago(p.at), fmt::span(left)).into());
            fv.set_ends(shape::ends_at(left / 60.0, now).into());
        }
        None => {
            fv.set_place(0.0);
            fv.set_place_note("".into());
            fv.set_ends(if minutes > 0 { shape::ends_at(minutes as f64, now) } else { String::new() }.into());
        }
    }
    let times = store::times_watched(id);
    fv.set_seen(!times.is_empty());
    fv.set_seen_note(seen_words(&times).into());
    fv.set_play_label(
        if place.is_some() {
            "Resume"
        } else if !times.is_empty() {
            "Play again"
        } else {
            "Play"
        }
        .into(),
    );
    let mut r = fv.get_film();
    if r.id as i64 == id {
        r.watched = !times.is_empty();
        r.listed = super::listed(id);
        r.minutes = minutes as i32;
        r.progress = place.map(|p| (p.pos / p.dur) as f32).unwrap_or(0.0);
        fv.set_film(r);
    }
}

/// "Watched on 3 March 2025", "Watched twice, last on 3 March 2025".
fn seen_words(times: &[i64]) -> String {
    let Some(last) = times.last() else { return String::new() };
    let when = Local.timestamp_opt(*last, 0).single();
    let day = when.map(|w| w.date_naive());
    let today = Local::now().date_naive();
    let on = match day {
        Some(d) if d == today => "today".to_string(),
        Some(d) if Some(d) == today.pred_opt() => "yesterday".to_string(),
        Some(d) => format!("on {}", shape::day(&d.to_string(), this_year())),
        None => String::new(),
    };
    match times.len() {
        1 => format!("Watched {on}"),
        2 => format!("Watched twice, last {on}"),
        n => format!("Watched {n} times, last {on}"),
    }
}

fn mark_seen() {
    let id = tw(|t| t.id);
    if id <= 0 {
        return;
    }
    if !store::mark_watched(id, fmt::now()) {
        toast::say("It's in today's diary already");
        return;
    }
    store::change(|d| {
        d.places.remove(&id);
    });
    let off = store::read(|d| d.off_watchlist);
    if off && super::listed(id) {
        super::toggle_watchlist(id, Some(false));
    }
    super::marks_changed();
    marks_changed(id);
    toast::say("In your diary, for today");
}

fn toggle_favourite() {
    let id = tw(|t| t.id);
    if id <= 0 {
        return;
    }
    let now = !store::favourite(id);
    store::remember(id, super::brief_of(&super::known_or_brief(id)));
    store::set_listed("favourites", id, now, fmt::now());
    v().set_favourite(now);
    super::lists::lists_changed();
    toast::offer(if now { "One of your favourites" } else { "Not a favourite any more" }, "Undo", move || {
        store::set_listed("favourites", id, !now, fmt::now());
        v().set_favourite(!now);
        super::lists::lists_changed();
    });
}

/// Your rating, 1–10 (0 takes it off).
fn rate(r: f64) {
    let id = tw(|t| t.id);
    if id <= 0 {
        return;
    }
    let before = super::my_rating(id);
    store::remember(id, super::brief_of(&super::known_or_brief(id)));
    store::rate(id, r, fmt::now());
    super::marks_changed();
    marks_changed(id);
    super::lists::lists_changed();
    let undo = move || {
        store::rate(id, before, fmt::now());
        super::marks_changed();
        marks_changed(id);
        super::lists::lists_changed();
    };
    toast::offer(&if r > 0.0 { format!("Rated {}", shape::stars(r)) } else { "Rating taken off".to_string() }, "Undo", undo);
}

/// Something about you and this film changed elsewhere.
pub fn marks_changed(id: i64) {
    if tw(|t| t.id) == id {
        you();
    }
}

pub fn saved_changed(id: &str) {
    let cur = tw(|t| t.id);
    if id == super::saved_id(cur) {
        v().set_saved(crate::store::is_saved(id));
    }
}

/// Keys on a film's page: p plays, w the watchlist, m watched, t the trailer.
pub fn key(text: &str) -> bool {
    match text {
        "p" => {
            if !tw(|t| t.best.is_empty()) {
                play("");
            } else {
                toast::say("It doesn't play here");
            }
            true
        }
        "w" => {
            let id = tw(|t| t.id);
            super::toggle_watchlist(id, None);
            true
        }
        "m" => {
            mark_seen();
            true
        }
        // (t is the colours everywhere)
        "T" => {
            v().invoke_trailer();
            true
        }
        _ => false,
    }
}

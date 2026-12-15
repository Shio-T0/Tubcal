//! A film's own page: everything TMDB has on it, the ways to watch it here,
//! where it streams elsewhere, and you and it (your rating, your lists, when
//! you watched it).

use super::shape::{self, Details, Film as F};
use super::watch::{self, Source};
use super::{face_url, fl, ia, library, minutes_of, model, region, row, store, this_year, tmdb, with};
use crate::api::Get;
use crate::images::{self, Size};
use crate::{Choice, CreditLine, FilmFact, FilmPerson, FilmReview, FilmSource, FilmView, Provider, fmt, nav, pool, toast, ui};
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
    favourite: bool,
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
        let id = tw(|t| t.id);
        crate::actions::copy(&format!("https://www.themoviedb.org/movie/{id}"));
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
        fv.set_tagline("".into());
        fv.set_original("".into());
        fv.set_credit("".into());
        fv.set_starring("".into());
        fv.set_kicker(known.year.clone().into());
        fv.set_sources(ModelRc::default());
        fv.set_best("".into());
        fv.set_sources_loading(true);
        fv.set_providers(ModelRc::default());
        fv.set_providers_note("".into());
        fv.set_credits(ModelRc::default());
        fv.set_cast(ModelRc::default());
        fv.set_like(ModelRc::default());
        fv.set_set_films(ModelRc::default());
        fv.set_facts(ModelRc::default());
        fv.set_keywords(ModelRc::default());
        fv.set_links(ModelRc::default());
        fv.set_stills(ModelRc::default());
        fv.set_posters(ModelRc::default());
        fv.set_reviews(ModelRc::default());
        fv.set_releases(ModelRc::default());
        if !known.still.is_empty() {
            let url = super::big_url(&known.still);
            images::when(&url, Size::Large, move |img| {
                if tw(|t| t.token) == token && v().get_still().size().width == 0 {
                    v().set_still(img);
                }
            });
        }
    }
    you();
    let signed = tmdb::signed_in();
    pool::bg(
        move || -> Result<(Value, Option<Value>), String> {
            let d = tmdb::get(
                &format!("/movie/{id}"),
                &[
                    ("append_to_response", "credits,videos,images,recommendations,similar,release_dates,keywords,watch/providers,external_ids,reviews"),
                    ("include_image_language", "en,null"),
                    ("include_video_language", "en,null"),
                ],
                tmdb::DAY,
            )?;
            let states = if signed { tmdb::mine(&format!("/movie/{id}/account_states"), &[]).ok() } else { None };
            Ok((d, states))
        },
        move |res| {
            if tw(|t| t.token) != token {
                return;
            }
            let fv = v();
            fv.set_loading(false);
            match res {
                Ok((raw, states)) => {
                    let d = shape::details(&raw);
                    store::remember(id, library::brief_of(&raw));
                    with(|x| {
                        x.runtimes.insert(id, d.runtime);
                        x.makers.insert(id, shape::directors(&d.crew));
                        x.known.insert(id, d.film.clone());
                    });
                    if let Some(s) = states {
                        account_states(id, &s);
                    }
                    tw(|t| {
                        t.details = Some(d.clone());
                        t.loaded = true;
                    });
                    lay(&d, token);
                    find_sources(id, token);
                    if let Some((cid, ..)) = d.collection.clone() {
                        collection(cid, id, token);
                    }
                }
                Err(e) => fv.set_error(e.into()),
            }
        },
    );
}

/// What TMDB says about you and it, into the lists here.
fn account_states(id: i64, s: &Value) {
    let listed = s.b("watchlist");
    let fav = s.b("favorite");
    let rating = s.at("rated").f("value").unwrap_or(0.0);
    let film = super::known_or_brief(id);
    with(|d| {
        if listed && !d.watchlist.iter().any(|f| f.id == id) {
            d.watchlist.insert(0, film.clone());
        } else if !listed {
            d.watchlist.retain(|f| f.id != id);
        }
        if fav && !d.favourites.iter().any(|f| f.id == id) {
            d.favourites.insert(0, film.clone());
        } else if !fav {
            d.favourites.retain(|f| f.id != id);
        }
        d.rated.retain(|f| f.id != id);
        if rating > 0.0 {
            let mut f = film.clone();
            f.mine = rating;
            d.rated.insert(0, f);
        }
    });
    tw(|t| t.favourite = fav);
}

/// The page from TMDB's answer.
fn lay(d: &Details, token: u64) {
    let fv = v();
    let f = &d.film;
    let id = f.id;
    let reg = region();
    let this = this_year();
    fv.set_film(row(f, String::new()));
    fv.set_overview(f.overview.clone().into());
    fv.set_tagline(d.tagline.clone().into());
    fv.set_original(if f.original.is_empty() { String::new() } else { format!("{} · its original title", f.original) }.into());
    let directors = shape::directors(&d.crew);
    fv.set_credit(if directors.is_empty() { String::new() } else { format!("Directed by {directors}") }.into());
    let (cert, local_date) = shape::certificate(&d.releases, &reg);
    let mut kicker = vec![f.year.clone()];
    let kinds = d.genres.iter().map(|g| g.1.clone()).take(3).collect::<Vec<_>>().join(", ");
    if !kinds.is_empty() {
        kicker.push(kinds);
    }
    if !cert.is_empty() {
        kicker.push(cert.clone());
    }
    fv.set_kicker(kicker.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ").to_uppercase().into());
    let big = super::big_url(&f.still);
    if !f.still.is_empty() {
        images::when(&big, Size::Large, move |img| {
            if tw(|t| t.token) == token {
                v().set_still(img);
            }
        });
    }

    // the credits: the roles behind the camera, then the cast
    let lines: Vec<CreditLine> = shape::credit_lines(&d.crew)
        .into_iter()
        .map(|(role, people)| CreditLine {
            role: role.into(),
            people: ModelRc::new(VecModel::from(people.iter().map(|p| person_row(p, "")).collect::<Vec<_>>())),
        })
        .collect();
    fv.set_credits(ModelRc::new(VecModel::from(lines)));
    let mut cast = d.cast.clone();
    cast.sort_by_key(|c| c.order);
    let leads: Vec<&str> = cast.iter().take(4).map(|p| p.name.as_str()).collect();
    fv.set_starring(match leads.as_slice() {
        [] => String::new(),
        [a] => format!("With {a}"),
        [rest @ .., last] => format!("With {} and {last}", rest.join(", ")),
    }.into());
    fv.set_cast(people_model(cast.iter().take(30).map(|p| person_row(p, &p.role)).collect()));

    // films like it
    let like: Vec<F> = d.like_this.iter().take(18).cloned().collect();
    super::remember_films(&like);
    fv.set_like(model(super::rows_of(&like, |_| String::new())));

    // the facts
    let mut facts: Vec<FilmFact> = Vec::new();
    let fact = |label: &str, value: String, link: String| FilmFact { label: label.into(), value: value.into(), link: link.into() };
    let date = if local_date.is_empty() { f.date.clone() } else { local_date };
    if !date.is_empty() {
        let place = if d.releases.list("results").iter().any(|r| r.s("iso_3166_1") == reg) { format!(" in {}", super::prefs::region_name(&reg)) } else { String::new() };
        facts.push(fact("Released", format!("{}{place}", shape::day(&date, this + 100)), String::new()));
    }
    if d.status != "Released" && !d.status.is_empty() {
        facts.push(fact("Where it is", status_words(&d.status).into(), String::new()));
    }
    if d.runtime > 0 {
        facts.push(fact("Runs", format!("{} ({} minutes)", shape::runtime(d.runtime), d.runtime), String::new()));
    }
    if !cert.is_empty() {
        facts.push(fact("Certificate", format!("{cert} in {}", super::prefs::region_name(&reg)), String::new()));
    }
    for (gid, name) in &d.genres {
        facts.push(fact(if facts.iter().any(|x| x.label == "Kind") { "" } else { "Kind" }, name.clone(), format!("film-set:genre:{gid}")));
    }
    for (cid, name, _) in d.companies.iter().take(6) {
        facts.push(fact(if facts.iter().any(|x| x.label == "Made by") { "" } else { "Made by" }, name.clone(), format!("film-set:company:{cid}")));
    }
    if let Some((cid, name, ..)) = &d.collection {
        facts.push(fact("Part of", name.clone(), format!("film-set:collection:{cid}")));
    }
    if !d.countries.is_empty() {
        facts.push(fact(if d.countries.len() > 1 { "Countries" } else { "Country" }, d.countries.join(", "), String::new()));
    }
    if !d.languages.is_empty() {
        facts.push(fact(if d.languages.len() > 1 { "Languages" } else { "Language" }, d.languages.join(", "), String::new()));
    }
    if d.budget > 0 {
        facts.push(fact("Budget", shape::money(d.budget), String::new()));
    }
    if d.revenue > 0 {
        facts.push(fact("Box office", shape::money(d.revenue), String::new()));
    }
    if f.votes > 0 {
        facts.push(fact("On TMDB", format!("{:.1} out of 10, from {} ratings", f.vote, fmt::grouped(f.votes)), String::new()));
    }
    fv.set_facts(ModelRc::new(VecModel::from(facts)));
    fv.set_keywords(ModelRc::new(VecModel::from(
        d.keywords.iter().take(24).map(|(k, n)| Choice { key: k.to_string().into(), label: n.clone().into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    let mut links = vec![fact("TMDB", String::new(), format!("https://www.themoviedb.org/movie/{id}"))];
    if !d.imdb.is_empty() {
        links.push(fact("IMDb", String::new(), format!("https://www.imdb.com/title/{}/", d.imdb)));
    }
    links.push(fact("Letterboxd", String::new(), format!("https://letterboxd.com/tmdb/{id}/")));
    if !d.wikidata.is_empty() {
        links.push(fact("Wikidata", String::new(), format!("https://www.wikidata.org/wiki/{}", d.wikidata)));
    }
    if d.homepage.starts_with("https://") || d.homepage.starts_with("http://") {
        links.push(fact("Its own site", String::new(), d.homepage.clone()));
    }
    fv.set_links(ModelRc::new(VecModel::from(links)));
    fv.set_releases(ModelRc::new(VecModel::from(
        shape::release_kinds(&d.releases, &reg)
            .into_iter()
            .map(|(how, when)| Choice { label: how.into(), note: shape::day(&when, this + 100).into(), ..Default::default() })
            .collect::<Vec<_>>(),
    )));

    // pictures
    let stills: Vec<crate::Film> = d
        .stills
        .iter()
        .take(24)
        .map(|p| {
            let url = super::still_url(p);
            crate::Film { still: images::get(&url, Size::Large), still_url: url.into(), ..Default::default() }
        })
        .collect();
    fv.set_stills(model(stills));
    let posters: Vec<crate::Film> = d
        .posters
        .iter()
        .take(12)
        .map(|p| {
            let url = super::poster_url(p);
            crate::Film { poster: images::get(&url, Size::Thumb), poster_url: url.into(), ..Default::default() }
        })
        .collect();
    fv.set_posters(model(posters));

    // reviews
    let reviews: Vec<FilmReview> = d
        .reviews
        .iter()
        .map(|r| FilmReview {
            author: r.author.clone().into(),
            stars: if r.rating > 0.0 { shape::stars(r.rating).into() } else { "".into() },
            when: shape::day(&r.at, this).into(),
            text: plain(&r.text).into(),
            url: r.url.clone().into(),
        })
        .collect();
    fv.set_reviews_note(
        if d.reviews_total > d.reviews.len() as i64 {
            format!("{} of the {} reviews on TMDB.", d.reviews.len(), d.reviews_total)
        } else if d.reviews.is_empty() {
            "Nobody has written a review of it on TMDB yet.".to_string()
        } else {
            String::new()
        }
        .into(),
    );
    fv.set_reviews(ModelRc::new(VecModel::from(reviews)));

    // where it streams
    let (provs, link) = shape::providers(&d.providers, &reg);
    let rows: Vec<Provider> = provs
        .into_iter()
        .map(|(how, name, logo)| {
            let url = tmdb::image(&logo, "w92");
            Provider { how: how.into(), name: name.into(), logo: images::get(&url, Size::Face), logo_url: url.into() }
        })
        .collect();
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |p: &mut Provider, url, img| {
        if p.logo_url == url {
            p.logo = img.clone();
            true
        } else {
            false
        }
    });
    fv.set_providers_note(
        if m.row_count() > 0 {
            format!("Where it's streaming, for rent or for sale in {}.", super::prefs::region_name(&reg))
        } else {
            format!("No service in {} has it, as far as TMDB knows. Settings → Films says where you are.", super::prefs::region_name(&reg))
        }
        .into(),
    );
    fv.set_providers_link(link.into());
    fv.set_providers(ModelRc::from(m));
    you();
}

fn status_words(s: &str) -> &'static str {
    match s {
        "Rumored" => "Only a rumour so far",
        "Planned" => "Planned",
        "In Production" => "Being filmed",
        "Post Production" => "Being finished",
        "Canceled" => "Cancelled",
        _ => "On its way",
    }
}

/// A review's text without its Markdown marks and stray HTML.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            '*' | '_' | '#' if !in_tag => {}
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let mut lines: Vec<&str> = out.lines().map(str::trim).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

pub(crate) fn person_row(p: &shape::Person, role: &str) -> FilmPerson {
    let url = if p.face.is_empty() { String::new() } else { face_url(&p.face) };
    FilmPerson {
        id: p.id as i32,
        name: p.name.clone().into(),
        role: role.into(),
        face: if url.is_empty() { Default::default() } else { images::get(&url, Size::Face) },
        face_url: url.into(),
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

/// The collection it belongs to, in order.
fn collection(cid: i64, id: i64, token: u64) {
    pool::bg(
        move || tmdb::get(&format!("/collection/{cid}"), &[], tmdb::WEEK),
        move |res| {
            if tw(|t| t.token) != token {
                return;
            }
            let Ok(answer) = res else { return };
            let mut parts: Vec<F> = answer.list("parts").iter().map(shape::film).filter(|f| f.id > 0).collect();
            parts.sort_by(|a, b| match (a.date.is_empty(), b.date.is_empty()) {
                (true, false) => std::cmp::Ordering::Greater,
                (false, true) => std::cmp::Ordering::Less,
                _ => a.date.cmp(&b.date),
            });
            super::remember_films(&parts);
            let at = parts.iter().position(|f| f.id == id).map(|i| i + 1).unwrap_or(0);
            let fv = v();
            fv.set_set_name(answer.s("name").to_string().into());
            fv.set_set_id(cid as i32);
            fv.set_set_at(at as i32);
            fv.set_set_films(model(super::rows_of(&parts, |_| String::new())));
        },
    );
}

// ── ways to watch it ────────────────────────────────────────────────────────

/// Your files, then the Internet Archive (if it has a free copy), then the trailer.
fn find_sources(id: i64, token: u64) {
    let Some(d) = tw(|t| t.details.clone()) else { return };
    let mut sources: Vec<(String, Src)> = library::files_for(id).into_iter().enumerate().map(|(i, f)| (format!("file:{i}"), Src::File(f))).collect();
    if let Some((key, name)) = d.trailer.clone() {
        sources.push((format!("trailer:{key}"), Src::Trailer(key, name)));
    }
    tw(|t| t.sources = sources);
    lay_sources();
    let archive_on = store::read(|x| x.archive);
    if !archive_on {
        v().set_sources_loading(false);
        return;
    }
    let (title, original) = (d.film.title.clone(), d.film.original.clone());
    let year: i32 = d.film.year.parse().unwrap_or(0);
    let minutes = d.runtime as f64;
    let this = this_year();
    pool::bg(
        move || -> Option<(ia::Item, String)> {
            let found = tmdb::cached(&format!("ia:find:{id}"), tmdb::MONTH, || {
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
            let licence = if item.licence.is_empty() { found.s("licence").to_string() } else { item.licence.clone() };
            let made = if item.year > 0 { item.year } else { found.i("year").unwrap_or(year as i64) as i32 };
            let words = ia::licence_words(&licence, made, this);
            Some((item, words))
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
    fv.set_account(tmdb::signed_in());
    fv.set_listed(super::listed(id));
    fv.set_favourite(tw(|t| t.favourite) || with(|d| d.favourites.iter().any(|f| f.id == id)));
    fv.set_rating(super::my_rating(id).round() as i32);
    fv.set_saved(crate::store::is_saved(&format!("tmdb:movie:{id}")));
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
    if off && tmdb::signed_in() && super::listed(id) {
        super::toggle_watchlist(id, Some(false));
    }
    super::marks_changed();
    marks_changed(id);
    toast::say("In your diary, for today");
}

fn toggle_favourite() {
    let id = tw(|t| t.id);
    if !tmdb::signed_in() {
        toast::offer("Sign in to TMDB to keep favourites", "Settings", || nav::go("settings:films"));
        return;
    }
    let now = !v().get_favourite();
    let film = super::known_or_brief(id);
    let flip = move |on: bool| {
        tw(|t| t.favourite = on);
        with(|d| {
            d.favourites.retain(|f| f.id != id);
            if on {
                d.favourites.insert(0, film.clone());
            }
        });
        v().set_favourite(on);
    };
    flip(now);
    let account = store::account().account;
    let undo = flip.clone();
    pool::bg(
        move || tmdb::send("POST", &format!("/account/{account}/favorite"), &json!({ "media_type": "movie", "media_id": id, "favorite": now })),
        move |res| match res {
            Ok(_) => {
                toast::say(if now { "One of your favourites" } else { "Not a favourite any more" });
                super::lists::account_changed();
            }
            Err(e) => {
                undo(!now);
                toast::bad(&e);
            }
        },
    );
}

/// Your rating, 1–10 (0 takes it off).
fn rate(r: f64) {
    let id = tw(|t| t.id);
    if !tmdb::signed_in() {
        toast::offer("Sign in to TMDB to rate films", "Settings", || nav::go("settings:films"));
        return;
    }
    let before = super::my_rating(id);
    let film = super::known_or_brief(id);
    let set = move |val: f64| {
        with(|d| {
            d.rated.retain(|f| f.id != id);
            if val > 0.0 {
                let mut f = film.clone();
                f.mine = val;
                d.rated.insert(0, f);
            }
        });
        super::marks_changed();
        marks_changed(id);
    };
    set(r);
    let undo = set.clone();
    pool::bg(
        move || {
            if r > 0.0 {
                tmdb::send("POST", &format!("/movie/{id}/rating"), &json!({ "value": r }))
            } else {
                tmdb::send("DELETE", &format!("/movie/{id}/rating"), &json!({}))
            }
        },
        move |res| match res {
            Ok(_) => {
                toast::say(&if r > 0.0 { format!("Rated {}", shape::stars(r)) } else { "Rating taken off".to_string() });
                super::lists::account_changed();
            }
            Err(e) => {
                undo(before);
                toast::bad(&e);
            }
        },
    );
}

/// Something about you and this film changed elsewhere.
pub fn marks_changed(id: i64) {
    if tw(|t| t.id) == id {
        you();
    }
}

pub fn saved_changed(id: &str) {
    let cur = tw(|t| t.id);
    if id == format!("tmdb:movie:{cur}") {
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

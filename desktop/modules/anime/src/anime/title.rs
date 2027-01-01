//! A title's page: what it is, where you are with it, its episodes, its cast
//! and what's around it. It opens at once from what the room already knows of
//! the title, and fills in when AniList's full record arrives.

use super::shape::{self, Ep};
use super::{ss, with_cast};
use crate::api::{Get, api};
use crate::images::{self, Size};
use crate::{Cast, Choice, Episode, Stat, TitleView, fmt, pool, store, toast, ui};
use serde_json::Value;
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

mod community;
mod seasons;

const PAGE: i64 = 50;

#[derive(Default)]
struct T {
    id: i64,
    token: u64,
    page: i64, // the first episode of the page shown; 0 = the page you're on
    spoilers: bool,
    episodes_error: String,
    epoch: u64,
    series: seasons::Series,
    discussions: community::Discussions,
}

thread_local! {
    static S: RefCell<T> = RefCell::new(T::default());
}

fn tv() -> TitleView<'static> {
    ui().global::<TitleView>()
}

pub fn here() -> i64 {
    S.with(|s| s.borrow().id)
}

pub fn init() {
    let t = tv();
    t.on_select_section(|section| {
        tv().set_section(section);
        show_section();
    });
    t.on_retry_seasons(seasons::show);
    community::init();
    t.on_toggle_save(|| {
        let id = here();
        let Some(m) = super::media(id) else { return };
        store::remember(&shape::title_item(&m));
        crate::actions::toggle_save(&format!("anime:{id}"));
    });
    t.on_toggle_favourite(|| {
        let id = here();
        super::people::favourite("anime", id, move |on, n| {
            super::favourite_changed(id, on, n);
            if here() == id {
                let t = tv();
                t.set_favourite(on);
                if let Some(m) = super::media(id) {
                    t.set_facts(ModelRc::new(VecModel::from(facts(&m))));
                }
            }
        });
    });
    t.on_set_status(|s| super::set_status(here(), &s));
    t.on_step(|by| super::bump_from_title(here(), by as i64));
    t.on_set_score(|marks| super::set_score(here(), marks));
    t.on_remove(|| super::remove(here()));
    t.on_play(|n| super::play_episode(here(), n as i64));
    t.on_set_page(|p| {
        S.with(|s| s.borrow_mut().page = p.parse().unwrap_or(0));
        build_episodes();
    });
    t.on_toggle_spoilers(|| {
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.spoilers = !s.spoilers;
        });
        build_episodes();
    });
    t.on_set_audio(|a| {
        super::set_audio(here(), &a);
        tv().set_audio(a);
    });
}

fn show_section() {
    match tv().get_section().as_str() {
        "community" => community::show(),
        "seasons" => seasons::show(),
        _ => {}
    }
}

/// One of the page's parts: "episodes", "seasons", "community".
pub(super) fn go(section: &str) {
    if tv().get_section() != section {
        tv().set_section(section.into());
        show_section();
    }
}

pub(super) fn refresh_section() {
    match tv().get_section().as_str() {
        "community" => community::first_page(),
        "seasons" if !tv().get_seasons_loading() => {
            S.with(|s| s.borrow_mut().series = seasons::Series::default());
            seasons::show();
        }
        _ => {}
    }
}

pub(super) fn account_changed() {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.epoch += 1;
        s.series = seasons::Series::default();
    });
    tv().set_seasons_loading(false);
    community::reset();
    tv().set_signed_in(false);
}

/// Open a title's page.
pub fn open(id: i64, again: bool) {
    let same = here() == id;
    if !same {
        S.with(|s| {
            let mut s = s.borrow_mut();
            *s = T { id, epoch: s.epoch + 1, token: s.token, ..T::default() };
        });
        community::reset();
        let t = tv();
        t.set_seasons(ModelRc::default());
        t.set_seasons_loading(false);
        t.set_seasons_error("".into());
        t.set_loading(false);
        t.set_id(id as i32);
        t.set_error("".into());
        t.set_banner(Image::default());
        t.set_cover(Image::default());
        t.set_description(crate::rich::styled(""));
        t.set_cast(ModelRc::default());
        t.set_related(ModelRc::default());
        t.set_recommended(ModelRc::default());
        t.set_episodes(ModelRc::default());
        t.set_pages(ModelRc::default());
        t.set_facts(ModelRc::default());
        t.set_genres(ModelRc::default());
        t.set_tags(ModelRc::default());
        t.set_show(Default::default());
        t.set_episodes_note("".into());
        t.set_meta("".into());
        t.set_desc("".into());
        t.set_section("episodes".into());
        t.set_fav_known(false);
        t.set_favourite(false);
        t.set_fav_busy(false);
    }
    tv().set_audio(super::audio_of(id).into());
    // what's known already, at once
    if let Some(m) = super::media(id) {
        fill(&m);
    }
    let full = super::detail_of(id).is_some();
    if !full || again {
        load(id);
    } else {
        super::ask_episodes(id);
    }
    show_section();
}

fn load(id: i64) {
    let token = S.with(|s| {
        let mut s = s.borrow_mut();
        s.token += 1;
        s.token
    });
    tv().set_loading(true);
    pool::bg(
        move || api().get(&format!("/anime/media/{id}")),
        move |res| {
            if S.with(|s| s.borrow().token) != token || here() != id {
                return;
            }
            let t = tv();
            t.set_loading(false);
            match res {
                Ok(m) => {
                    super::remember_media(&m);
                    fill(&m);
                    super::ask_episodes(id);
                }
                Err(e) => {
                    if super::media(id).is_none() {
                        t.set_error(e.into());
                    } else {
                        toast::bad(&e);
                        super::ask_episodes(id);
                    }
                }
            }
        },
    );
}

/// Everything on the page from one media record (as full as it is).
fn fill(m: &Value) {
    let t = tv();
    let id = m.i("id").unwrap_or(0);
    let show = super::show_for(m, false);
    t.set_show(show);

    let cover = if m.s("cover_xl").is_empty() { m.s("cover") } else { m.s("cover_xl") }.to_string();
    images::when(&cover, Size::Thumb, move |img| {
        if here() == id {
            tv().set_cover(img);
        }
    });
    let banner = m.s("banner").to_string();
    images::when(&banner, Size::Large, move |img| {
        if here() == id {
            tv().set_banner(img);
        }
    });

    // Autumn 2026 · Finished, over the title; what it is under it
    let when = match (m.s("season"), m.i("year").or(m.i("start_year"))) {
        (s, Some(y)) if !s.is_empty() => format!("{} {y}", shape::season_word(s)),
        (_, Some(y)) => y.to_string(),
        _ => String::new(),
    };
    let kicker = [when, shape::status_word(m.s("status")).to_string()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ");
    t.set_kicker(kicker.into());
    t.set_meta(meta(m).into());
    let desc = shape::plain(m.s("description"));
    t.set_desc(super::first_sentences(&desc, 330).into());
    t.set_description(crate::rich::styled(&escape_md(&desc)));
    t.set_saved(store::is_saved(&format!("anime:{id}")));
    t.set_web(format!("https://anilist.co/anime/{id}").into());
    // only AniList's full record knows whether it's among your favourites
    if let Some(on) = m.get("is_favourite").and_then(Value::as_bool) {
        t.set_favourite(on);
        t.set_fav_known(true);
    }
    t.set_genres(ModelRc::new(VecModel::from(m.list("genres").iter().filter_map(|g| g.as_str().map(ss)).collect::<Vec<_>>())));
    let tags: Vec<_> = m.list("tags").iter().filter(|g| g.i("rank").unwrap_or(0) >= 60).take(8).map(|g| ss(g.s("name"))).collect();
    t.set_tags(ModelRc::new(VecModel::from(tags)));
    t.set_facts(ModelRc::new(VecModel::from(facts(m))));
    let studios: Vec<Choice> = m
        .list("studio_refs")
        .iter()
        .filter_map(|r| Some(Choice { key: ss(r.i("id")?.to_string()), label: ss(r.s("name")), ..Default::default() }))
        .collect();
    t.set_studios(ModelRc::new(VecModel::from(studios)));
    fill_record(m);
    fill_cast(m);
    fill_around(m);
    build_episodes();
}

/// What it is, in a line: "TV · 25 episodes · 24 min · ufotable · Action, Drama".
fn meta(m: &Value) -> String {
    let eps = match m.i("episodes").unwrap_or(0) {
        0 | 1 => String::new(),
        n => format!("{n} episodes"),
    };
    let dur = match m.i("duration").unwrap_or(0) {
        0 => String::new(),
        d if d < 60 => format!("{d} min"),
        d => format!("{} h {:02} min", d / 60, d % 60),
    };
    let studio = m.list("studios").first().and_then(Value::as_str).unwrap_or("").to_string();
    let genres = m.list("genres").iter().filter_map(Value::as_str).take(3).collect::<Vec<_>>().join(", ");
    [shape::format_word(m.s("format")), eps, dur, studio, genres].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Markdown would read a description's "*" or "#" as markup.
fn escape_md(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '*' | '_' | '#' | '[' | ']' | '`' | '<' | '>' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn facts(m: &Value) -> Vec<Stat> {
    let mut out = Vec::new();
    let mut add = |label: &str, value: String| {
        if !value.is_empty() {
            out.push(Stat { value: value.into(), label: label.into() });
        }
    };
    add("Format", shape::format_word(m.s("format")));
    let eps = m.i("episodes").unwrap_or(0);
    let dur = m.i("duration").unwrap_or(0);
    add(
        "Episodes",
        match (eps, dur) {
            (0, 0) => String::new(),
            (0, d) => format!("{d} min each"),
            (e, 0) => e.to_string(),
            (1, d) => format!("{d} min"),
            (e, d) => format!("{e}, {d} min each"),
        },
    );
    let mut status = shape::status_word(m.s("status")).to_string();
    if let (Some(at), Some(ep)) = (m.at("next_airing").i("airing_at"), m.at("next_airing").i("episode")) {
        if at > fmt::now() {
            status = format!("{status} · episode {ep} {}", super::short_when(at).to_lowercase());
        }
    }
    add("Status", status);
    let span = match (m.s("start_date"), m.s("end_date")) {
        ("", _) => String::new(),
        (a, "") => format!("From {}", super::date(a)),
        (a, b) if a == b => super::date(a),
        (a, b) => format!("{} to {}", super::date(a), super::date(b)),
    };
    add("Aired", span);
    add("Studio", m.list("studios").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "));
    add("Source", shape::source_word(m.s("source")));
    if let Some(s) = m.i("score").filter(|s| *s > 0) {
        add("Mean score", format!("{s}%"));
    }
    if let Some(p) = m.i("popularity").filter(|p| *p > 0) {
        add("On lists", fmt::grouped(p));
    }
    if let Some(f) = m.i("favourites").filter(|f| *f > 0) {
        add("Favourites", format!("{} people", fmt::grouped(f)));
    }
    if !m.s("title_romaji").is_empty() && m.s("title_romaji") != m.s("title") {
        add("Romaji", m.s("title_romaji").to_string());
    }
    out
}

fn fill_record(m: &Value) {
    let t = tv();
    let id = m.i("id").unwrap_or(0);
    t.set_signed_in(super::connected());
    let (status, _, entry) = super::watch_for(m);
    t.set_on_list(!status.is_empty());
    t.set_status(status.clone().into());
    let mut statuses: Vec<Choice> = shape::SHELVES
        .iter()
        .filter(|(k, _)| *k != "REPEATING" || matches!(status.as_str(), "COMPLETED" | "REPEATING"))
        .map(|(k, v)| Choice { key: ss(k), label: ss(if *k == "REPEATING" { "Again" } else { v }), ..Default::default() })
        .collect();
    if !status.is_empty() {
        statuses.push(Choice { key: ss("REMOVE"), label: ss("Remove from your list"), ..Default::default() });
    }
    t.set_statuses(ModelRc::new(VecModel::from(statuses)));
    t.set_status_label(shape::shelf_name(&status).into());
    let format = super::score_fmt();
    let score = entry.f("score").unwrap_or(0.0);
    t.set_score_cells(shape::score_marks(&format));
    t.set_score_at(shape::score_lit(&format, score));
    let text = shape::score_text(&format, score);
    t.set_score_text(if text.is_empty() { "—".into() } else { text.into() });
    let mut dates = Vec::new();
    if !entry.s("started_at").is_empty() {
        dates.push(format!("Started {}", super::date(entry.s("started_at"))));
    }
    if !entry.s("completed_at").is_empty() {
        dates.push(format!("finished {}", super::date(entry.s("completed_at"))));
    }
    if let Some(r) = entry.i("repeat").filter(|r| *r > 0) {
        dates.push(if r == 1 { "seen twice".into() } else { format!("seen {} times", r + 1) });
    }
    if dates.is_empty() {
        if let Some(u) = entry.i("updated_at").filter(|u| *u > 0) {
            dates.push(format!("Last changed {}", super::ago_words(u)));
        }
    }
    t.set_dates(dates.join(" · ").into());
    let _ = id;
}

fn fill_cast(m: &Value) {
    let dub = super::audio_of(m.i("id").unwrap_or(0)) == "dub";
    let mut rows: Vec<&Value> = m.list("characters").iter().collect();
    rows.sort_by_key(|c| if c.s("role") == "MAIN" { 0 } else { 1 });
    let cast: Vec<Cast> = rows
        .into_iter()
        .take(12)
        .map(|c| {
            let lang = if dub { "English" } else { "Japanese" };
            let voice = c.list("voices").iter().find(|v| v.s("language") == lang).or_else(|| c.list("voices").first());
            let face = c.s("image").to_string();
            let vface = voice.map(|v| v.s("image").to_string()).unwrap_or_default();
            Cast {
                id: c.i("id").unwrap_or(0) as i32,
                voice_id: voice.and_then(|v| v.i("id")).unwrap_or(0) as i32,
                name: ss(c.s("name")),
                role: ss(match c.s("role") {
                    "MAIN" => "Main",
                    "SUPPORTING" => "Supporting",
                    _ => "Background",
                }),
                face: images::get(&face, Size::Face),
                face_url: face.into(),
                voice: ss(voice.map(|v| v.s("name")).unwrap_or("")),
                voice_face: images::get(&vface, Size::Face),
                voice_face_url: vface.into(),
            }
        })
        .collect();
    tv().set_cast(with_cast(cast));
}

fn relation_word(r: &str) -> &'static str {
    match r {
        "SEQUEL" => "Sequel",
        "PREQUEL" => "Prequel",
        "SIDE_STORY" => "Side story",
        "PARENT" => "Main story",
        "SPIN_OFF" => "Spin-off",
        "ALTERNATIVE" => "Alternative version",
        "SUMMARY" => "Recap",
        "COMPILATION" => "Compilation",
        "CHARACTER" => "Same characters",
        _ => "Related",
    }
}

fn fill_around(m: &Value) {
    let order = |r: &str| match r {
        "PREQUEL" => 0,
        "SEQUEL" => 1,
        "PARENT" => 2,
        "SIDE_STORY" => 3,
        "SPIN_OFF" => 4,
        _ => 5,
    };
    let mut rel: Vec<&Value> = m
        .list("relations")
        .iter()
        .filter(|r| {
            let x = r.at("media");
            x.s("type") == "ANIME" && x.s("format") != "MUSIC" && !matches!(r.s("relation"), "ADAPTATION" | "SOURCE" | "OTHER")
        })
        .collect();
    rel.sort_by_key(|r| order(r.s("relation")));
    let related: Vec<_> = rel
        .iter()
        .take(12)
        .map(|r| {
            let x = r.at("media");
            super::remember_known(x);
            let mut s = super::show_for(x, true);
            let year = x.i("year").or(x.i("start_year")).map(|y| y.to_string()).unwrap_or_default();
            s.kicker = ss(relation_word(r.s("relation")).to_uppercase());
            s.line = ss([shape::format_word(x.s("format")), year].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "));
            s
        })
        .collect();
    tv().set_related(super::shows(related));
    let recs: Vec<_> = m
        .list("recommendations")
        .iter()
        .map(|r| r.at("media"))
        .filter(|x| x.i("id").is_some())
        .take(12)
        .map(|x| {
            super::remember_known(x);
            super::show_for(x, true)
        })
        .collect();
    tv().set_recommended(super::shows(recs));
}

// ── the episodes ────────────────────────────────────────────────────────────

fn build_episodes() {
    let id = here();
    if id == 0 {
        return;
    }
    let t = tv();
    let Some(m) = super::media(id) else { return };
    let (_, w, _) = super::watch_for(&m);
    let eps: Vec<Ep> = super::episodes_of(id).unwrap_or_default();
    let err = S.with(|s| s.borrow().episodes_error.clone());
    let count = eps.len() as i64;
    let total_known = w.total.max(count);
    // the next airing, as one more (unplayable) row
    let airing = m.at("next_airing");
    let next_air = (airing.i("episode").unwrap_or(0), airing.i("airing_at").unwrap_or(0));
    let rows_total = if next_air.0 > count && next_air.1 > fmt::now() { next_air.0 } else { count };

    // pages of fifty for the long ones, opening on yours
    let (page, spoilers) = S.with(|s| {
        let s = s.borrow();
        (s.page, s.spoilers)
    });
    let pages: Vec<Choice> = if rows_total > PAGE {
        (0..rows_total.div_euclid(PAGE) + if rows_total % PAGE > 0 { 1 } else { 0 })
            .map(|i| {
                let a = i * PAGE + 1;
                let b = ((i + 1) * PAGE).min(rows_total);
                Choice { key: ss(a.to_string()), label: ss(format!("{a}–{b}")), ..Default::default() }
            })
            .collect()
    } else {
        Vec::new()
    };
    let mine = if w.next_n > 0 { w.next_n } else { w.watched.max(1) };
    let first = if pages.is_empty() {
        1
    } else if page > 0 {
        page
    } else {
        ((mine - 1).div_euclid(PAGE)) * PAGE + 1
    };
    t.set_page(ss(first.to_string()));
    t.set_pages(ModelRc::new(VecModel::from(pages)));
    t.set_spoilers(spoilers);

    let playing = crate::player::current_id().unwrap_or_default();
    let last = if rows_total > 0 { (first + PAGE - 1).min(rows_total) } else { 0 };
    let mut rows = Vec::new();
    for n in first..=last {
        let e = eps.iter().find(|e| e.number == n);
        let watched = n <= w.watched;
        let aired = n <= w.aired || (w.aired == 0 && e.is_some_and(|e| !e.key.is_empty()));
        let key = format!("anime:{id}:{n}");
        let (progress, left) = match store::progress(&key) {
            Some((pos, dur)) if dur > 0.0 && !watched && pos / dur > 0.02 && pos / dur < shape::COMPLETE => ((pos / dur) as f32, dur - pos),
            _ => (0.0, 0.0),
        };
        let title = e.map(|e| e.title.clone()).unwrap_or_default();
        // titles past the one you're on can say too much
        let veiled = !spoilers && !title.is_empty() && n > mine;
        let when = if !aired && n == next_air.0 && next_air.1 > 0 {
            format!("Airs {}", super::short_when(next_air.1))
        } else if !aired {
            "Not out yet".into()
        } else if progress > 0.0 {
            fmt::left(left)
        } else {
            String::new()
        };
        let still = e.map(|e| e.still.clone()).unwrap_or_default();
        rows.push(Episode {
            n: n as i32,
            title: if veiled { "".into() } else { title.into() },
            still: if veiled { Image::default() } else { images::get(&still, Size::Thumb) },
            still_url: if veiled { "".into() } else { still.into() },
            when: when.into(),
            watched,
            next: n == w.next_n,
            progress,
            aired,
            playable: e.is_some_and(|e| !e.key.is_empty()),
            veiled,
            playing: playing == key,
        });
    }
    let model = Rc::new(VecModel::from(rows));
    images::watch_model(&model, |e: &mut Episode, url, img| {
        if e.still_url == url {
            e.still = img.clone();
            true
        } else {
            false
        }
    });
    t.set_episodes(ModelRc::from(model));
    let note = if !err.is_empty() {
        format!("No source answered: {err}")
    } else if count == 0 && !t.get_episodes_loading() && w.aired > 0 {
        "No source has its episodes yet.".to_string()
    } else if w.left > 0 {
        let per = m.i("duration").filter(|d| *d > 0).unwrap_or(24);
        let mins = w.left * per;
        if w.left == 1 { format!("One episode you haven't seen, about {}.", span(mins)) } else { format!("{} episodes you haven't seen, about {}.", w.left, span(mins)) }
    } else {
        String::new()
    };
    t.set_episodes_note(note.into());
    let _ = total_known;
}

fn span(mins: i64) -> String {
    if mins < 60 {
        format!("{mins} minutes")
    } else {
        let h = mins as f64 / 60.0;
        if h < 10.0 { format!("{:.1} hours", h).replace(".0 hours", " hours") } else { format!("{} hours", h.round() as i64) }
    }
}

// ── told by the room ────────────────────────────────────────────────────────

pub fn list_changed() {
    let id = here();
    if id == 0 || crate::nav::current() != format!("title:{id}") {
        return;
    }
    if let Some(m) = super::media(id) {
        tv().set_show(super::show_for(&m, false));
        fill_record(&m);
        build_episodes();
        if tv().get_section() == "seasons" && tv().get_seasons_error().is_empty() {
            seasons::show();
        }
    }
}

pub fn fav_busy(on: bool) {
    tv().set_fav_busy(on);
}

pub fn busy(id: i64, on: bool) {
    if here() == id {
        tv().set_busy(on);
    }
}

pub fn episodes_loading(id: i64, on: bool) {
    if here() == id {
        tv().set_episodes_loading(on);
    }
}

pub fn episodes_failed(id: i64, e: &str) {
    if here() == id {
        S.with(|s| s.borrow_mut().episodes_error = e.to_string());
    }
}

pub fn episodes_arrived(id: i64) {
    if here() == id {
        build_episodes();
    }
}

pub fn saved_changed(id: i64) {
    if here() == id {
        tv().set_saved(store::is_saved(&format!("anime:{id}")));
    }
}

/// The player moved on: the row that's playing.
pub fn playing_changed() {
    if here() != 0 && crate::nav::current().starts_with("title:") {
        build_episodes();
    }
}

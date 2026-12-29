//! The page of a film or a series: what it is, Play, its streams by where they're
//! from, and a series' episodes.

use super::gather;
use super::meta::{self, Kind, Title};
use super::ways::{self, Line, Ways};
use super::{addons, find, free, home, store, watch};
use crate::images::{self, Size};
use crate::{Choice, FilmEpisode, FilmFact, FilmTitle, WayLine, actions, fmt, nav, player, pool, toast, ui};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// How many streams of one place are listed before "Show more".
pub const SHOWN: usize = 8;
pub const PEERS: &str = "P2P shares your IP with peers.";

#[derive(Default)]
struct T {
    key: String,
    title: Option<Title>,
    token: u64,
    season: Option<i64>,
    /// The open episode's id.
    episode: String,
    /// What the streams on the page are of.
    plays: String,
    ways: Option<Rc<Ways>>,
    /// The open place (None: the first; "": all closed).
    source: Option<String>,
    all: bool,
}

thread_local! {
    static S: RefCell<T> = RefCell::new(T::default());
}

fn with<R>(f: impl FnOnce(&mut T) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn v() -> FilmTitle<'static> {
    ui().global::<FilmTitle>()
}

pub fn init() {
    let p = v();
    p.on_play(|| {
        let Some((key, plays)) = with(|s| Some((s.key.clone(), gather::play_next(s.title.as_ref()?)))) else { return };
        let said = !v().get_warning().is_empty();
        play(&key, &plays, said);
    });
    p.on_play_trailer(|| {
        if let Some(id) = with(|s| s.title.as_ref().map(|t| t.trailer.clone())).filter(|t| !t.is_empty()) {
            player::open_video(&id, None);
        }
    });
    p.on_toggle_list(|| {
        remember();
        super::toggle_list(&with(|s| s.key.clone()), None);
    });
    p.on_toggle_favourite(|| {
        remember();
        let key = with(|s| s.key.clone());
        store::set_listed("favourites", &key, !store::favourite(&key), fmt::now());
        super::list::changed();
        marks_changed();
    });
    p.on_toggle_saved(|| {
        remember();
        let key = with(|s| s.key.clone());
        if let Some(t) = with(|s| s.title.clone()) {
            crate::store::remember(&gather::saved_item(&key, &gather::brief_of(&t)));
        }
        actions::toggle_save(&gather::saved_id(&key));
    });
    p.on_toggle_watched(|| {
        remember();
        set_watched(&[with(|s| s.key.clone())], None);
    });
    p.on_rate(|n| {
        remember();
        store::rate(&with(|s| s.key.clone()), f64::from(n), fmt::now());
        super::list::changed();
        marks_changed();
    });
    p.on_pick_source(|k| {
        with(|s| {
            s.source = Some(k.to_string());
            s.all = false;
        });
        lay_ways();
    });
    p.on_show_more(|| {
        with(|s| s.all = true);
        lay_ways();
    });
    p.on_pick_way(|k| {
        if let Some((t, plays, way)) = with(|s| Some((s.title.clone()?, s.plays.clone(), s.ways.as_ref()?.way(&k)?))) {
            watch::play(&t, &plays, way, None);
        }
    });
    p.on_look_again(|| {
        find::drop(&with(|s| s.plays.clone()));
        look();
    });
    p.on_fix(|| match v().get_why_action().as_str() {
        "Modules" => nav::go("settings:modules"),
        "Settings" => nav::go("settings:films"),
        _ => super::go_to("films-addons"),
    });
    p.on_open_link(|l| actions::open_web(&l));
    p.on_pick_season(|k| {
        with(|s| {
            s.season = k.parse().ok();
            s.episode.clear();
        });
        open_episode("");
    });
    p.on_open_episode(|id| open_episode(&id));
    p.on_play_episode(|id| {
        let key = with(|s| s.key.clone());
        let plays = store::episode_key(&key, &id);
        let said = with(|s| s.plays == plays) && has_peers();
        play(&key, &plays, said);
    });
    p.on_toggle_episode(|id| {
        remember();
        set_watched(&[store::episode_key(&with(|s| s.key.clone()), &id)], None);
    });
    p.on_toggle_season(|| {
        remember();
        let now = fmt::now();
        let on = !v().get_season_watched();
        let all: Vec<String> = with(|s| {
            let season = s.season;
            s.title.iter().flat_map(|t| &t.episodes).filter(|e| Some(e.season) == season && meta::out(e, now)).map(|e| store::episode_key(&s.key, &e.id)).collect()
        });
        set_watched(&all, Some(on));
    });
}

/// It's yours in some way now: what it is stays known when its add-on is away.
fn remember() {
    if let Some(t) = with(|s| s.title.clone()) {
        ways::remember(&t);
    }
}

fn set_watched(plays: &[String], on: Option<bool>) {
    for p in plays {
        let was = store::watched(p);
        let now = on.unwrap_or(!was);
        if now && !was {
            store::mark_watched(p, fmt::now());
            store::change(|d| d.places.remove(p));
            super::seen_now(p);
        } else if !now && was {
            store::unmark_watched(p, true);
        }
    }
    super::list::changed();
    super::marks_changed();
}

// ── showing one ─────────────────────────────────────────────────────────────

pub fn show(rest: &str, again: bool) {
    if meta::parts(rest).is_none() {
        // a link from before the add-ons, by Wikidata's or IMDb's number
        match rest.parse().ok().and_then(store::key_of_number) {
            Some(key) => nav::replace(&format!("film:{key}")),
            None => v().set_error("That page doesn’t exist.".into()),
        }
        return;
    }
    if let Some(q) = rest.strip_prefix("movie:Q") {
        settle(format!("Q{q}"));
        return;
    }
    let same = with(|s| s.key == rest);
    if same && !again && with(|s| s.title.is_some()) {
        lay();
        return;
    }
    let key = rest.to_string();
    let token = with(|s| {
        let token = s.token + 1;
        *s = if same { T { token, title: None, ways: None, ..std::mem::take(s) } } else { T { token, key: key.clone(), ..Default::default() } };
        s.token
    });
    let p = v();
    p.set_key(rest.into());
    p.set_error("".into());
    if !same {
        p.set_name("".into());
        p.set_still(Image::default());
        p.set_episodes(ModelRc::default());
        p.set_ways(ModelRc::default());
        p.set_sources(ModelRc::default());
        p.set_elsewhere(ModelRc::default());
        p.set_why("".into());
        p.set_why_action("".into());
        p.set_warning("".into());
    }
    p.set_loading(!same);
    if let Some(t) = gather::known(rest).filter(|t| !t.name.is_empty()) {
        arrived(t);
    }
    pool::interactive(
        move || addons::title(&key),
        move |got| {
            if with(|s| s.token) != token {
                return;
            }
            v().set_loading(false);
            match got {
                Ok(t) => arrived(t),
                Err(e) if with(|s| s.title.is_none()) => v().set_error(e.into()),
                Err(_) => {}
            }
            if with(|s| s.ways.is_none()) {
                look();
            }
        },
    );
}

/// A film known by Wikidata's number: its page is under IMDb's.
fn settle(q: String) {
    let p = v();
    p.set_name("".into());
    p.set_error("".into());
    p.set_loading(true);
    pool::bg(
        move || free::numbers(std::slice::from_ref(&q)).ok().and_then(|m| m.get(&q).map(|tt| (q, tt.clone()))),
        |found| match found {
            Some((q, tt)) => {
                store::settle(&[(q, tt.clone())].into());
                nav::replace(&format!("film:{}", meta::key(Kind::Movie, &tt)));
            }
            None => {
                v().set_loading(false);
                v().set_error("Your add-ons can’t find this film.".into());
            }
        },
    );
}

fn arrived(t: Title) {
    v().set_loading(false);
    let still = gather::wide(&t.still, &t.poster);
    let key = t.key();
    let of = key.clone();
    images::when(&still, Size::Large, move |img| {
        if with(|s| s.key == of) {
            v().set_still(img);
        }
    });
    with(|s| {
        if s.season.is_none() && t.kind == Kind::Series {
            s.season = store::read(|d| gather::up_next(d, &key, &t.episodes, fmt::now()).map(|e| e.season)).or_else(|| t.seasons().last().copied());
        }
        if t.kind == Kind::Movie {
            s.plays = key.clone();
        }
        s.title = Some(t);
    });
    lay();
}

fn lay() {
    let Some(t) = with(|s| s.title.clone()) else { return };
    let p = v();
    p.set_series(t.kind == Kind::Series);
    p.set_name(t.name.as_str().into());
    p.set_overview(t.overview.as_str().into());
    p.set_band(home::band(&t));
    p.set_trailer(!t.trailer.is_empty() && player::here());
    let facts = gather::facts(&t).into_iter().map(|f| FilmFact { label: f.label.into(), search: f.search, values: ModelRc::new(VecModel::from(f.values.into_iter().map(SharedString::from).collect::<Vec<_>>())) });
    p.set_facts(ModelRc::new(VecModel::from(facts.collect::<Vec<_>>())));
    lay_marks();
    lay_ways();
}

/// What's yours about it: the button's words, the marks, the episodes.
fn lay_marks() {
    let Some((t, season)) = with(|s| Some((s.title.clone()?, s.season))) else { return };
    let (p, key, now) = (v(), t.key(), fmt::now());
    p.set_listed(store::listed(&key));
    p.set_favourite(store::favourite(&key));
    p.set_watched(store::watched(&key));
    p.set_saved(crate::store::is_saved(&gather::saved_id(&key)));
    p.set_rating(store::rating(&key).round() as i32);
    let plays = gather::play_next(&t);
    let left = gather::left_of(&plays);
    p.set_can_play(!plays.is_empty());
    p.set_play_note(if plays.is_empty() { String::new() } else { gather::when_words(&t, left, now) }.into());
    let next = plays.split_once(' ').and_then(|(_, id)| t.episodes.iter().find(|e| e.id == id));
    let verb = if left > 0.0 { "Continue" } else { "Play" };
    p.set_play_label(match next {
        Some(e) => format!("{verb} {}", meta::place(e)).into(),
        None => verb.into(),
    });
    if t.kind == Kind::Movie {
        return;
    }
    let name = |s: i64| if s == 0 { "Specials".to_string() } else { format!("Season {s}") };
    let seasons: Vec<Choice> = t.seasons().into_iter().map(|s| Choice { key: s.to_string().into(), label: name(s).into(), ..Default::default() }).collect();
    let season = season.unwrap_or(1);
    p.set_seasons(ModelRc::new(VecModel::from(seasons)));
    p.set_season(season.to_string().into());
    p.set_season_label(name(season).into());
    let up_next = next.map(|e| e.id.clone()).unwrap_or_default();
    let rows: Vec<FilmEpisode> = t
        .episodes
        .iter()
        .filter(|e| e.season == season)
        .map(|e| {
            let plays = store::episode_key(&key, &e.id);
            let (watched, left, out) = (store::watched(&plays), gather::left_of(&plays), meta::out(e, now));
            let when = if left > 0.0 { fmt::left(left) } else if out { gather::date_words(e.released) } else { gather::day_words(e.released, now) };
            FilmEpisode {
                number: e.number.to_string().into(),
                title: if e.name.is_empty() { format!("Episode {}", e.number).into() } else { e.name.as_str().into() },
                when: when.into(),
                overview: e.overview.as_str().into(),
                still: images::get(&e.still, Size::Thumb),
                still_url: e.still.as_str().into(),
                watched,
                next: e.id == up_next,
                out,
                progress: super::progress_of(&plays),
                id: e.id.as_str().into(),
            }
        })
        .collect();
    let due: Vec<bool> = rows.iter().filter(|e| e.out).map(|e| e.watched).collect();
    p.set_season_watched(!due.is_empty() && due.iter().all(|w| *w));
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |e: &mut FilmEpisode, url, img| {
        let hit = e.still_url == url;
        if hit {
            e.still = img.clone();
        }
        hit
    });
    p.set_episodes(ModelRc::from(m));
}

/// Seen, your place, your lists: something may have changed.
pub fn marks_changed() {
    if nav::current().starts_with("film:") {
        lay_marks();
    }
}

pub fn saved_changed(id: &str) {
    if with(|s| gather::saved_id(&s.key)) == id {
        v().set_saved(crate::store::is_saved(id));
    }
}

/// The minute turned: when it would end.
pub fn clock() {
    if let Some(t) = with(|s| s.title.clone()) {
        let plays = gather::play_next(&t);
        if !plays.is_empty() {
            v().set_play_note(gather::when_words(&t, gather::left_of(&plays), fmt::now()).into());
        }
    }
}

// ── its streams ─────────────────────────────────────────────────────────────

fn open_episode(id: &str) {
    with(|s| {
        s.episode = id.to_string();
        s.plays = if id.is_empty() { String::new() } else { store::episode_key(&s.key, id) };
        s.ways = None;
        s.source = None;
        s.all = false;
    });
    v().set_episode(id.into());
    lay_marks();
    look();
}

/// The add-ons or their settings changed.
pub fn ways_changed() {
    with(|s| s.ways = None);
    if nav::current().starts_with("film:") {
        look();
    }
}

/// Ask for what's open: the film, or the episode.
fn look() {
    let (plays, title) = with(|s| (s.plays.clone(), s.title.clone()));
    let out = with(|s| s.title.as_ref().and_then(|t| t.episodes.iter().find(|e| e.id == s.episode)).is_none_or(|e| meta::out(e, fmt::now())));
    if plays.is_empty() || title.is_none() || !out {
        lay_ways();
        return;
    }
    with(|s| s.ways = None);
    v().set_looking(true);
    lay_ways();
    let of = plays.clone();
    find::ways(&plays, title, move |found| {
        if with(|s| s.plays != of) {
            return;
        }
        with(|s| s.ways = Some(found));
        v().set_looking(false);
        lay_ways();
    });
}

/// The rows of a list by where they come from: the places, the open one's key, its
/// lines, and how many more it has. `current`: a line that's always among them.
pub fn lines(w: &Ways, open: Option<&str>, all: bool, current: &str) -> (Vec<Choice>, String, Vec<Line>, usize) {
    let sources = w.sources();
    let open = open.map(String::from).unwrap_or_else(|| sources.first().map(|s| s.key.clone()).unwrap_or_default());
    let mut lines = w.lines(&open);
    let most = if all { lines.len() } else { SHOWN.max(lines.iter().position(|l| l.key == current).map_or(0, |i| i + 1)) };
    let more = lines.len().saturating_sub(most);
    lines.truncate(most);
    let sources = sources.into_iter().map(|s| Choice { key: s.key.into(), label: s.name.into(), note: s.count.to_string().into(), ..Default::default() }).collect();
    (sources, open, lines, more)
}

pub fn way_line(l: Line) -> WayLine {
    WayLine { key: l.key.into(), quality: l.quality.into(), words: l.words.into(), facts: l.facts.into(), p2p: l.p2p }
}

fn has_peers() -> bool {
    with(|s| s.ways.as_ref().and_then(|w| w.best(None)).is_some_and(|w| w.p2p()))
}

fn lay_ways() {
    let p = v();
    let Some((w, open, all, name)) = with(|s| Some((s.ways.clone()?, s.source.clone(), s.all, s.title.as_ref()?.name.clone()))) else {
        p.set_sources(ModelRc::default());
        p.set_ways(ModelRc::default());
        p.set_more(0);
        p.set_why("".into());
        p.set_why_action("".into());
        p.set_warning("".into());
        p.set_elsewhere(ModelRc::default());
        return;
    };
    let (sources, open, lines, more) = lines(&w, open.as_deref(), all, "");
    let peers = lines.iter().any(|l| l.p2p);
    p.set_sources(ModelRc::new(VecModel::from(sources)));
    p.set_source(open.into());
    p.set_ways(ModelRc::new(VecModel::from(lines.into_iter().map(way_line).collect::<Vec<_>>())));
    p.set_more(more as i32);
    let film = !p.get_series();
    p.set_warning(if film && has_peers() { PEERS } else { "" }.into());
    let (why, action) = if w.is_empty() { (w.why(), fix(&w)) } else if peers && !film { (PEERS.into(), "") } else { (String::new(), "") };
    p.set_why(why.into());
    p.set_why_action(action.into());
    let mut links: Vec<Choice> = w.streams.elsewhere.iter().take(6).map(|e| Choice { key: e.url.as_str().into(), label: e.name.as_str().into(), ..Default::default() }).collect();
    links.push(Choice { key: gather::justwatch(&name, &super::region()).into(), label: "JustWatch".into(), ..Default::default() });
    p.set_elsewhere(ModelRc::new(VecModel::from(links)));
}

/// Where to go when there's nothing to play.
fn fix(w: &Ways) -> &'static str {
    if w.streams.went.iter().any(|x| x.1 == addons::Outcome::Peers) {
        if crate::backend::movie::peers().is_none() { "Modules" } else { "Settings" }
    } else {
        "Add-ons"
    }
}

// ── playing ─────────────────────────────────────────────────────────────────

/// Play a title or an episode by the best way there is. `said`: it was in sight
/// that P2P shows your address. When it wasn't and there's no other way, its page
/// opens to choose there.
pub fn play(key: &str, plays: &str, said: bool) {
    if plays.is_empty() || meta::parts(key).is_none() {
        return;
    }
    let (key, plays) = (key.to_string(), plays.to_string());
    let known = with(|s| s.title.clone().filter(|t| t.key() == key)).or_else(|| addons::known(&key));
    match known {
        Some(t) => play_title(t, plays, said),
        None => {
            toast::say("Finding a stream");
            pool::interactive(
                move || addons::title(&key).ok().or_else(|| gather::known(&key)),
                move |t| match t {
                    Some(t) => play_title(t, plays, said),
                    None => toast::bad("Your add-ons have nothing on this title just now."),
                },
            );
        }
    }
}

fn play_title(t: Title, plays: String, said: bool) {
    // a series from a list: the episode you're at
    let plays = if t.kind == Kind::Series && !plays.contains(' ') { gather::play_next(&t) } else { plays };
    if plays.is_empty() {
        toast::bad("There’s no episode to play yet.");
        return;
    }
    if find::now(&plays).is_none() {
        toast::say("Finding a stream");
    }
    let asked = nav::current();
    find::ways(&plays.clone(), Some(t.clone()), move |w| {
        // you went on to something else meanwhile
        if nav::current() != asked {
            return;
        }
        match w.best(watch::last_of(&t.key()).as_ref()) {
            Some(way) if !way.p2p() || said || watch::peers_known(&t.key()) => watch::play(&t, &plays, way, None),
            found => {
                if let Some(way) = w.follows(None) {
                    watch::play(&t, &plays, way, None);
                    return;
                }
                let route = format!("film:{}", t.key());
                if asked != route {
                    super::go_to(&route);
                }
                if let Some((_, id)) = plays.split_once(' ') {
                    with(|s| s.season = t.episodes.iter().find(|e| e.id == id).map(|e| e.season));
                    open_episode(id);
                }
                match found {
                    Some(_) => toast::say("Only P2P streams. Choose one to play it."),
                    None => toast::bad(&w.why()),
                }
            }
        }
    });
}

pub fn key(text: &str) -> bool {
    let p = v();
    match text {
        "p" => p.invoke_play(),
        "T" => p.invoke_play_trailer(),
        "w" => p.invoke_toggle_list(),
        "s" => p.invoke_toggle_saved(),
        "m" if !p.get_series() => p.invoke_toggle_watched(),
        _ => return false,
    }
    true
}

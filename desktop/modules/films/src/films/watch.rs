//! What plays: a film or an episode by one of its ways, what the player shows
//! beside it (its episodes, every stream by add-on), your place in it, and the
//! episode after it.

use super::gather;
use super::meta::{self, Kind, Title};
use super::title::{PEERS, lines, way_line};
use super::ways::{self, Way, Ways};
use super::{addons, find, store};
use crate::api::Get;
use crate::images::{self, Size};
use crate::player::{self, Captions, Found};
use crate::{Choice, Choosing, Episode, Player, Watching, fmt, nav, pool, toast};
use serde_json::Value;
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Seconds between one episode's end and the next one's start.
const COUNTDOWN: i32 = 8;

#[derive(Default)]
struct W {
    item: Value,
    title: Option<Title>,
    plays: String,
    way: Option<Way>,
    ways: Option<Rc<Ways>>,
    /// The open place in the column (None: where it plays from).
    source: Option<String>,
    all: bool,
    season: i64,
    /// The next episode's streams were asked for ahead.
    ahead: bool,
    timer: Option<slint::Timer>,
}

thread_local! {
    static S: RefCell<W> = RefCell::new(W::default());
}

fn with<R>(f: impl FnOnce(&mut W) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn w() -> Watching<'static> {
    tubcal_core::ui().global::<Watching>()
}

fn c() -> Choosing<'static> {
    tubcal_core::ui().global::<Choosing>()
}

fn pl() -> Player<'static> {
    tubcal_core::ui().global::<Player>()
}

/// The room's side of the player's column. The Anime uses the same one, so it's
/// taken each time something of ours starts.
fn answer() {
    let g = w();
    g.on_play(|n| {
        let Some((t, season)) = with(|s| Some((s.title.clone()?, s.season))) else { return };
        let Some(e) = t.episodes.iter().find(|e| e.season == season && e.number == i64::from(n)) else { return };
        let plays = store::episode_key(&t.key(), &e.id);
        if with(|s| s.plays != plays) {
            player::play(ways::item(&t, &plays), Some(gather::start_at(&plays)));
        }
    });
    g.on_open_show(open_title);
    g.on_pick_season(|k| {
        with(|s| s.season = k.parse().unwrap_or(1));
        lay_episodes();
    });
    g.on_next_now(|| {
        stop_countdown();
        player::next();
    });
    g.on_stay(stop_countdown);
    g.on_skip_now(|| {});
    g.on_set_audio(|_| {});
}

pub fn init() {
    let g = c();
    g.on_look(look);
    g.on_pick_source(|k| {
        with(|s| {
            s.source = Some(k.to_string());
            s.all = false;
        });
        lay_ways();
    });
    g.on_show_more(|| {
        with(|s| s.all = true);
        lay_ways();
    });
    g.on_pick_stream(|k| {
        let Some((t, plays, way)) = with(|s| Some((s.title.clone()?, s.plays.clone(), s.ways.as_ref()?.way(&k)?))) else { return };
        if with(|s| s.way.as_ref().is_some_and(|w| w.key() == way.key())) && pl().get_error().is_empty() {
            return;
        }
        // from where you are
        let at = f64::from(pl().get_position());
        play(&t, &plays, way, (at > 5.0).then_some((at - 2.0).max(0.0)));
    });
}

// ── starting ────────────────────────────────────────────────────────────────

/// Play by this way, from `start` or where you stopped.
pub fn play(t: &Title, plays: &str, way: Way, start: Option<f64>) {
    if way.p2p() {
        if store::p2p_disabled() {
            toast::bad("P2P is turned off in Settings.");
            return;
        }
        know_peers(&t.key());
    }
    let item = item(t, plays, &way);
    let from = start.unwrap_or_else(|| gather::start_at(plays));
    with(|s| s.way = Some(way.clone()));
    match way {
        Way::Stream(s) => player::play_movie(item, from, s.source),
        _ => player::play(item, Some(from)),
    }
}

fn item(t: &Title, plays: &str, way: &Way) -> Value {
    let mut item = ways::item(t, plays);
    if let (Some(x), Value::Object(more)) = (item["extra"].as_object_mut(), way.extra()) {
        x.extend(more);
    }
    crate::store::remember(&gather::saved_item(&t.key(), &gather::brief_of(t)));
    item
}

/// How this title played last, for the next episode to be of the same kind.
pub fn last_of(key: &str) -> Option<Way> {
    with(|s| s.title.as_ref().filter(|t| t.key() == key).and(s.way.clone()))
}

// Titles you chose a P2P stream for yourself. For those, "Continue" may take one again.
const KNOWN: &str = "peers";

pub fn peers_known(key: &str) -> bool {
    store::view(KNOWN).split(' ').any(|k| k == key)
}

fn know_peers(key: &str) {
    if !peers_known(key) && !crate::local::private() {
        let kept = store::view(KNOWN);
        let list: Vec<&str> = std::iter::once(key).chain(kept.split(' ').filter(|k| !k.is_empty())).take(100).collect();
        store::set_view(KNOWN, &list.join(" "));
    }
}

pub struct Watch;

impl player::Watcher for Watch {
    fn is_mine(&self, item: &Value) -> bool {
        !item.at("extra").s("plays").is_empty()
    }
    fn started(&self, item: &Value) {
        started(item);
    }
    fn stopped(&self) {
        stopped();
    }
    fn find(&self, item: &Value) -> bool {
        find_way(item.clone());
        true
    }
    fn tick(&self, pos: f64, dur: f64) {
        // the next episode's streams are asked for a little before it's needed
        if dur > 0.0 && pos / dur > 0.9 && !with(|s| std::mem::replace(&mut s.ahead, true)) {
            if let Some((t, plays)) = with(|s| Some((s.title.clone()?, next_of(s.title.as_ref()?, &s.plays)?))).filter(|_| player::has_next()) {
                find::ways(&plays, Some(t), |_| {});
            }
        }
    }
    fn ended(&self) -> bool {
        ended()
    }
    fn progress(&self, item: &Value, pos: f64, dur: f64) -> bool {
        progress(item, pos, dur);
        true
    }
    fn open_place(&self, place: &str) -> bool {
        let mine = place.starts_with("film:");
        if mine {
            super::go_to(place);
        }
        mine
    }
}

/// The player has an item and no way to play it: an episode chosen in its column,
/// the next one, or one from a list elsewhere.
fn find_way(item: Value) {
    let x = item.at("extra");
    let (id, key, plays) = (item.s("id").to_string(), x.s("key").to_string(), x.s("plays").to_string());
    let known = addons::known(&key);
    let was = last_of(&key);
    let go = move |t: Title| {
        find::ways(&plays.clone(), Some(t.clone()), move |found| {
            let answer = match found.follows(was.as_ref()).or_else(|| found.best(None).filter(|_| peers_known(&key))) {
                Some(way) => {
                    let movie = match &way {
                        Way::Stream(s) => Some(s.source.clone()),
                        _ => None,
                    };
                    let item = self::item(&t, &plays, &way);
                    if player::current_id().as_deref() == Some(id.as_str()) {
                        with(|s| s.way = Some(way));
                    }
                    Ok(Found { item, start: gather::start_at(&plays), movie })
                }
                None if found.is_empty() => Err(found.why()),
                None => Err(format!("There are only P2P streams for this. {PEERS} Choose one under Streams.")),
            };
            player::found(&id, answer);
        });
    };
    match known {
        Some(t) => go(t),
        None => {
            let key = x.s("key").to_string();
            let id = item.s("id").to_string();
            pool::interactive(
                move || addons::title(&key),
                move |t| match t {
                    Ok(t) => {
                        with(|s| {
                            s.title.get_or_insert_with(|| t.clone());
                        });
                        go(t);
                    }
                    Err(e) => player::found(&id, Err(e)),
                },
            );
        }
    }
}

/// It starts, or another stream of it does.
fn started(item: &Value) {
    stop_countdown();
    player::take_column(answer);
    let x = item.at("extra");
    let (key, plays) = (x.s("key").to_string(), x.s("plays").to_string());
    let known = with(|s| s.title.clone().filter(|t| t.key() == key)).filter(|t| !t.episodes.is_empty() || t.kind == Kind::Movie).or_else(|| gather::known(&key));
    let (same, same_title) = with(|s| (s.plays == plays, s.title.as_ref().is_some_and(|t| t.key() == key)));
    with(|s| {
        s.item = item.clone();
        s.title = known.clone();
        s.season = x.i("season").unwrap_or(1);
        if !same {
            s.ways = None;
            s.source = None;
            s.all = false;
            s.ahead = false;
        }
        s.plays.clone_from(&plays);
    });
    let g = w();
    g.set_skip("".into());
    g.set_audios(ModelRc::default());
    let series = x.s("kind") == "episode";
    let show = if series { x.s("show") } else { "" };
    g.set_show_title(show.into());
    g.set_line(if series { ways::place_words(x.i("season").unwrap_or(1), x.i("episode").unwrap_or(0)) } else { String::new() }.into());
    let p = pl();
    p.set_channel(if series { show } else { x.s("year") }.into());
    if !same_title {
        g.set_cover(Image::default());
        g.set_episodes(ModelRc::default());
    }
    let genres: Vec<slint::SharedString> = known.iter().flat_map(|t| &t.genres).take(6).map(|g| g.as_str().into()).collect();
    p.set_tags(ModelRc::new(VecModel::from(genres)));
    let poster = known.as_ref().map(|t| t.poster.clone()).unwrap_or_default();
    let of = key.clone();
    images::when(&poster, Size::Thumb, move |img| {
        if with(|s| s.item.at("extra").s("key") == of) {
            w().set_cover(img);
        }
    });
    lay_episodes();
    lay_ways();
    if let Some(t) = &known {
        if !crate::local::private() {
            ways::remember(t);
        }
        line_up(t, &plays);
    }
    // it's still being found: its subtitles are looked for once it is
    if x.s("from").is_empty() {
        return;
    }
    let (id, file) = (item.s("id").to_string(), with(|s| s.way.as_ref().map(Way::file)).unwrap_or_default());
    let locale = std::env::var("LC_ALL").ok().filter(|s| !s.is_empty()).or_else(|| std::env::var("LANG").ok()).unwrap_or_default();
    let yours = ways::yours(crate::store::settings().at("subtitle_style").s("lang"), &locale);
    pool::interactive(
        move || addons::subtitles(&plays, &file, &yours).into_iter().map(|s| Captions { from: s.addon, url: s.url, lang: s.lang, label: s.label }).collect::<Vec<_>>(),
        move |subs| player::offer_subtitles(&id, subs),
    );
}

fn stopped() {
    stop_countdown();
    with(|s| *s = W::default());
}

fn open_title() {
    let key = with(|s| s.item.at("extra").s("key").to_string());
    if !key.is_empty() {
        super::go_to(&format!("film:{key}"));
    }
}

// ── the episodes ────────────────────────────────────────────────────────────

fn next_of(t: &Title, plays: &str) -> Option<String> {
    let id = plays.split_once(' ')?.1;
    meta::after(&t.episodes, id, fmt::now()).map(|e| store::episode_key(&t.key(), &e.id))
}

fn line_up(t: &Title, plays: &str) {
    if !store::read(|d| d.follow_on) || player::has_next() {
        return;
    }
    if let Some(next) = next_of(t, plays) {
        player::line_up(ways::item(t, &next));
    }
}

fn lay_episodes() {
    let Some((t, season, plays)) = with(|s| Some((s.title.clone().filter(|t| t.kind == Kind::Series)?, s.season, s.plays.clone()))) else { return };
    let (g, key, now) = (w(), t.key(), fmt::now());
    let next = store::read(|d| gather::up_next(d, &key, &t.episodes, now).map(|e| e.id.clone()));
    let rows: Vec<Episode> = t
        .episodes
        .iter()
        .filter(|e| e.season == season)
        .map(|e| {
            let of = store::episode_key(&key, &e.id);
            let out = meta::out(e, now);
            Episode {
                n: e.number as i32,
                title: e.name.as_str().into(),
                when: match (out, next.as_deref() == Some(&e.id)) {
                    (true, true) => Default::default(),
                    (true, false) => gather::date_words(e.released).into(),
                    _ => gather::day_words(e.released, now).into(),
                },
                watched: store::watched(&of),
                next: next.as_deref() == Some(&e.id),
                progress: super::progress_of(&of),
                aired: out,
                playable: out,
                playing: of == plays,
                ..Default::default()
            }
        })
        .collect();
    let seasons: Vec<Choice> = t.seasons().into_iter().map(|s| Choice { key: s.to_string().into(), label: if s == 0 { "Specials".into() } else { format!("Season {s}").into() }, ..Default::default() }).collect();
    g.set_seasons(ModelRc::new(VecModel::from(seasons)));
    g.set_season(season.to_string().into());
    g.set_playing_index(rows.iter().position(|e| e.playing).unwrap_or(0) as i32);
    g.set_watched(rows.iter().filter(|e| e.watched).count() as i32);
    g.set_episodes_loading(false);
    g.set_episodes(ModelRc::new(VecModel::from(rows)));
}

/// True while the next episode counts down.
fn ended() -> bool {
    let Some(next) = player::queued_first() else { return false };
    let x = next.at("extra");
    if x.s("kind") != "episode" || with(|s| s.item.at("extra").s("key") != x.s("key")) {
        return false;
    }
    let g = w();
    g.set_next_label(format!("Episode {}", x.i("episode").unwrap_or(0)).into());
    g.set_next_title(next.s("title").into());
    g.set_next_still(Image::default());
    images::when(x.s("still"), Size::Large, |img| w().set_next_still(img));
    g.set_next_in(COUNTDOWN);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
        let left = w().get_next_in() - 1;
        if left <= 0 {
            stop_countdown();
            player::next();
        } else {
            w().set_next_in(left);
        }
    });
    with(|s| s.timer = Some(t));
    true
}

fn stop_countdown() {
    let had = with(|s| s.timer.take()).is_some();
    if had {
        w().set_next_in(0);
    }
}

// ── the streams, in the player's column ─────────────────────────────────────

pub fn ways_changed() {
    with(|s| s.ways = None);
    lay_ways();
}

/// The list came in sight. `again`: ask anew.
fn look(again: bool) {
    let Some((t, plays)) = with(|s| Some((s.title.clone()?, s.plays.clone()))) else { return };
    if again {
        find::drop(&plays);
        with(|s| s.ways = None);
    }
    if with(|s| s.ways.is_some()) {
        return;
    }
    c().set_looking(true);
    lay_ways();
    let of = plays.clone();
    find::ways(&plays, Some(t), move |found| {
        if with(|s| s.plays != of) {
            return;
        }
        c().set_looking(false);
        with(|s| s.ways = Some(found));
        lay_ways();
    });
}

fn lay_ways() {
    let g = c();
    let (found, source, all, way) = with(|s| (s.ways.clone(), s.source.clone(), s.all, s.way.clone()));
    let (current, from) = way.map(|w| (w.key(), w.source())).unwrap_or_default();
    g.set_stream(current.as_str().into());
    g.set_stream_source(from.as_str().into());
    let Some(found) = found else {
        g.set_sources(ModelRc::default());
        g.set_streams(ModelRc::default());
        g.set_more(0);
        g.set_note("".into());
        return;
    };
    // it opens where it plays from
    let open = source.or_else(|| found.sources().iter().any(|s| s.key == from).then(|| from.clone()));
    let (sources, open, lines, more) = lines(&found, open.as_deref(), all, &current);
    let note = if found.is_empty() { found.why() } else if lines.iter().any(|l| l.p2p) { PEERS.into() } else { String::new() };
    g.set_sources(ModelRc::new(VecModel::from(sources)));
    g.set_source(open.into());
    g.set_streams(ModelRc::new(VecModel::from(lines.into_iter().map(way_line).collect::<Vec<_>>())));
    g.set_more(more as i32);
    g.set_note(note.into());
}

// ── your place ──────────────────────────────────────────────────────────────

/// Every few seconds, on a pause and at the end. A private session keeps nothing.
fn progress(item: &Value, pos: f64, dur: f64) {
    if crate::local::private() {
        return;
    }
    let x = item.at("extra");
    let plays = x.s("plays");
    if gather::progress(plays, pos, dur, x.s("label"), fmt::now()) {
        super::seen_now(plays);
        super::list::changed();
    } else {
        super::marks_changed();
    }
    lay_episodes();
    if nav::current() == "films" {
        super::home::clock();
    }
}

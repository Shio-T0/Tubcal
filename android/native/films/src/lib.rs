//! Films & Series on Android: the desktop room's add-ons, lists and streams, and the
//! calls Kotlin makes to them (rooms/films). An add-on's link can hold a sign-in, so
//! none leaves this library but to that add-on, or to the browser when its own page
//! is asked for.
#![allow(dead_code)]

use tubcal_core::*;

#[path = "../../../../desktop/modules/films/src/films"]
mod films {
    pub mod addons;
    pub mod free;
    pub mod gather;
    pub mod ia;
    pub mod kept;
    pub mod library;
    pub mod meta;
    pub mod shape;
    pub mod share;
    pub mod store;
    pub mod streams;
    pub mod ways;
    pub mod wiki;
}

/// JSON, read by name (the desktop's `api.rs`).
mod api {
    pub use tubcal_core::backend::kit::*;
}

use bridge::{Answer, n, s, yes};
use films::addons::{self, Shelf};
use films::gather::{self, Going, Saved};
use films::meta::{self, Episode, Kind, Title};
use films::ways::{self, Look, Way, Ways};
use films::{free, library, shape, share, store};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tubcal_core::backend::{Backend, MoviePlayback, MovieSubtitle, movie};

phone!("tubcal/films/Lib", open, call);

/// How long what was found to play is good for: some addresses don't last longer.
const KEPT: i64 = 600;
/// The view that keeps the titles you chose a P2P stream for (the desktop's too).
const KNOWN: &str = "peers";
const DAY: i64 = 86400;

static BACKEND: OnceLock<Backend> = OnceLock::new();
/// The add-on removed last, for its Undo.
static GONE: Mutex<Option<(usize, store::Addon)>> = Mutex::new(None);
/// The stream that plays: dropped, its local address stops answering.
static PLAYING: Mutex<Option<MoviePlayback>> = Mutex::new(None);
/// What there is to play, by what plays.
static WAYS: Mutex<Option<HashMap<String, (i64, Arc<Ways>)>>> = Mutex::new(None);
/// How each title played last, for the next episode to be of the same kind.
static LAST: Mutex<Option<HashMap<String, Way>>> = Mutex::new(None);
/// The subtitles found last, and for what. Kotlin knows each by its place.
static WORDS: Mutex<(String, Vec<films::streams::Subtitle>)> = Mutex::new((String::new(), Vec::new()));
/// The titles the lists have shown, as far as a list describes them.
static SEEN: Mutex<Option<HashMap<String, Title>>> = Mutex::new(None);
static SHELVES: Mutex<Vec<Shelf>> = Mutex::new(Vec::new());

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A debug build can be given made-up add-ons to try the room with, as the desktop's
/// can: `https://stand-in.example/…` is then asked of this address.
#[cfg(debug_assertions)]
fn stand_in() {
    if let Ok(at) = std::fs::read_to_string(local::state_dir().join("addon-at")) {
        // SAFETY: nothing here has asked for it yet
        unsafe { std::env::set_var("TUBCAL_ADDON_AT", at.trim()) };
    }
}

fn open() -> Result<(), String> {
    #[cfg(debug_assertions)]
    stand_in();
    let b = Backend::open(&local::state_dir(), local::private())?;
    let _ = BACKEND.set(b);
    Ok(())
}

/// The P2P module is a library of its own here: this one only writes down what's
/// asked for, and Kotlin takes it there.
struct Elsewhere;

struct Nothing;

impl movie::Transfer for Nothing {
    fn captions(&self) -> Vec<MovieSubtitle> {
        Vec::new()
    }
    fn close(&self) {}
}

impl movie::Peers for Elsewhere {
    fn content_id(&self, hash: &str) -> Option<String> {
        (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) || hash.len() == 32).then(|| hash.to_ascii_lowercase())
    }
    fn open(&self, _: &Backend, source: movie::PeerSource) -> (Arc<dyn movie::Transfer>, movie::Opener) {
        let words = match source {
            movie::PeerSource::Content(id, file) => json!({ "id": id, "file": file }),
            movie::PeerSource::Described(url) => json!({ "at": url }),
        };
        (Arc::new(Nothing), Box::new(move || Ok(format!("p2p:{words}"))))
    }
    fn set_off(&self, _: bool) {}
}

// ── what a title is on a list ───────────────────────────────────────────────

fn card(t: &Title) -> Value {
    json!({ "key": t.key(), "saved": gather::saved_id(&t.key()), "title": t.name, "year": t.year, "poster": t.poster, "still": gather::wide(&t.still, &t.poster), "series": t.kind == Kind::Series })
}

fn cards(all: &[Title]) -> Vec<Value> {
    let mut seen = lock(&SEEN);
    let seen = seen.get_or_insert_default();
    if seen.len() > 2000 {
        seen.clear();
    }
    for t in all {
        seen.insert(t.key(), t.clone());
    }
    all.iter().map(card).collect()
}

/// What's known of a title: from its page, your lists, or a list it was just seen on.
fn known(key: &str) -> Option<Title> {
    gather::known(key).filter(|t| !t.name.is_empty()).or_else(|| lock(&SEEN).as_ref()?.get(key).cloned())
}

/// The titles of keys, as far as they're known here.
fn titles(keys: &[String]) -> Vec<Title> {
    keys.iter().filter_map(|k| gather::known(k)).filter(|t| !t.name.is_empty()).collect()
}

fn going_on(g: &Going) -> Option<Value> {
    let t = gather::known(&g.key).filter(|t| !t.name.is_empty())?;
    let mut c = card(&t);
    // an episode's own still, where it has one
    let id = g.plays.split_once(' ').map(|x| x.1).unwrap_or_default();
    if let Some(e) = t.episodes.iter().find(|e| e.id == id && !e.still.is_empty()) {
        c["still"] = json!(e.still);
    }
    c["plays"] = json!(g.plays);
    c["label"] = json!(g.label);
    c["left"] = json!(g.left);
    c["at"] = json!(g.at);
    Some(c)
}

fn region(a: &Value) -> String {
    let own = store::read(|d| d.region.clone());
    if own.is_empty() { s(a, "country").to_ascii_uppercase() } else { own }
}

fn country(a: &Value) -> i64 {
    regions::region_item(&region(a)).unwrap_or(0)
}

// ── home ────────────────────────────────────────────────────────────────────

/// The first page, from what's kept here: what you go on with, your list, and the
/// one it opens with. `first`: the keys of the first catalogue, for when there's
/// nothing of yours yet.
fn home(a: &Value) -> Value {
    let now = fmt::now();
    let going: Vec<Going> = gather::going(now).into_iter().filter(|g| gather::known(&g.key).is_some_and(|t| !t.name.is_empty())).collect();
    let listed = titles(&keys_of("watchlist", None).into_iter().take(24).collect::<Vec<_>>());
    let pick = |titles: &[Title]| -> Option<Title> {
        let some: Vec<&Title> = titles.iter().filter(|t| !t.still.is_empty() && !gather::seen(&t.key())).take(12).collect();
        (!some.is_empty()).then(|| some[(now / DAY) as usize % some.len()].clone())
    };
    let lead = match going.first() {
        Some(g) => gather::known(&g.key).map(|t| (t, Some(g))),
        None => {
            let first: Vec<Title> = a["first"].as_array().into_iter().flatten().filter_map(|c| {
                // one that's only been on a list isn't kept: the list says enough of it
                let key = s(c, "key");
                let (kind, id) = meta::parts(key)?;
                Some(addons::known(key).unwrap_or_else(|| Title { kind, id: id.into(), name: s(c, "title").into(), year: s(c, "year").into(), poster: s(c, "poster").into(), still: s(c, "still").into(), ..Default::default() }))
            }).filter(|t| !t.still.starts_with("wide:")).collect();
            pick(&listed).or_else(|| pick(&first)).map(|t| (t, None))
        }
    };
    let lead = lead.map(|(t, g)| {
        let mut c = card(&t);
        let plays = g.map(|g| g.plays.clone()).unwrap_or_else(|| gather::play_next(&t));
        let id = plays.split_once(' ').map(|x| x.1).unwrap_or_default();
        let of = t.episodes.iter().find(|e| e.id == id).map(|e| e.overview.clone()).filter(|o| !o.is_empty() && g.is_some());
        let left = g.map_or(0.0, |g| g.left);
        c["label"] = json!(g.map(|g| g.label.clone()).unwrap_or_default());
        c["left"] = json!(left);
        c["when"] = json!(gather::when_words(&t, left, now));
        c["words"] = json!(of.unwrap_or_else(|| t.overview.clone()));
        c["band"] = json!(gather::band(&t));
        c["plays"] = json!(plays);
        c
    });
    json!({ "lead": lead, "going": going.iter().take(24).filter_map(going_on).collect::<Vec<_>>(), "listed": cards(&listed) })
}

/// The first few catalogues, and what's free to share.
fn rows(a: &Value) -> Answer {
    let here = country(a);
    let shelves = shelves(false);
    let shelves: Vec<Shelf> = shelves.into_iter().filter(|s| !s.catalog.needs_genre).take(4).collect();
    let archive = store::read(|d| d.archive);
    let (got, free) = std::thread::scope(|s| {
        let free = s.spawn(move || if archive { free::shelf(here).unwrap_or_default() } else { Vec::new() });
        let asked: Vec<_> = shelves.iter().map(|x| s.spawn(move || addons::catalogue(x, "", 0))).collect();
        let got: Vec<_> = asked.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("It didn’t answer.".into()))).collect();
        (got, free.join().unwrap_or_default())
    });
    let trouble = got.iter().all(Result::is_err).then(|| got.iter().find_map(|x| x.clone().err())).flatten().unwrap_or_default();
    let mut rows: Vec<Value> = shelves
        .iter()
        .zip(got)
        .filter_map(|(s, page)| {
            let some: Vec<Title> = page.ok()?.titles.into_iter().filter(|t| !t.poster.is_empty()).take(24).collect();
            (!some.is_empty()).then(|| json!({ "key": s.key, "title": s.title, "items": cards(&some) }))
        })
        .collect();
    if !free.is_empty() {
        rows.push(json!({ "key": "", "title": "Free on the Internet Archive", "items": cards(&free) }));
    }
    Ok(json!({ "rows": rows, "trouble": trouble }))
}

/// Your lists' titles that aren't known here yet are asked for. How many came.
fn fill(keys: &[String]) -> usize {
    let want: Vec<String> = keys.iter().filter(|k| store::brief(k).is_none_or(|b| b.poster.is_empty() || b.title.is_empty())).take(60).cloned().collect();
    if want.is_empty() {
        return 0;
    }
    let got = addons::titles_of(&want);
    // only what's new to the lists counts, or they'd be laid out again for ever
    let new = got.iter().filter(|t| !t.poster.is_empty() || store::brief(&t.key()).is_none()).count();
    got.iter().for_each(ways::remember);
    new
}

fn keys_of(which: &str, kind: Option<Kind>) -> Vec<String> {
    gather::shelf(which, kind).into_iter().map(|k| k.key).collect()
}

// ── discover and search ─────────────────────────────────────────────────────

/// Every catalogue that can be looked through. `again`: ask the add-ons what they have.
fn shelves(again: bool) -> Vec<Shelf> {
    let known = lock(&SHELVES).clone();
    if !again && !known.is_empty() {
        return known;
    }
    addons::learn();
    let all = addons::shelves();
    lock(&SHELVES).clone_from(&all);
    all
}

fn catalogue(a: &Value) -> Answer {
    let shelf = shelves(false).into_iter().find(|x| x.key == s(a, "shelf")).ok_or("This catalogue isn’t there any more.")?;
    let page = addons::catalogue(&shelf, s(a, "genre"), n(a, "from").max(0) as usize)?;
    Ok(json!({ "items": cards(&page.titles), "next": page.next }))
}

// ── a title ─────────────────────────────────────────────────────────────────

fn page(t: &Title, a: &Value) -> Value {
    let mut c = card(t);
    c["band"] = json!(gather::band(t));
    c["words"] = json!(t.overview);
    c["trailer"] = json!(t.trailer);
    c["facts"] = json!(gather::facts(t).iter().map(|f| json!({ "label": f.label, "values": f.values, "search": f.search })).collect::<Vec<_>>());
    c["justwatch"] = json!(gather::justwatch(&t.name, &region(a)));
    c["seasons"] = json!(t.seasons());
    c["minutes"] = json!(t.minutes);
    c
}

/// What's yours about it, and what Play plays.
fn you(key: &str) -> Value {
    let now = fmt::now();
    let t = gather::known(key).unwrap_or_default();
    let plays = if t.id.is_empty() { key.to_string() } else { gather::play_next(&t) };
    let id = plays.split_once(' ').map(|x| x.1).unwrap_or_default();
    let e = t.episodes.iter().find(|e| e.id == id);
    let left = gather::left_of(&plays);
    json!({
        "plays": plays, "left": left, "when": gather::when_words(&t, left, now), "season": e.map(|e| e.season), "episode": e.map(|e| e.number), "place": e.map(meta::place).unwrap_or_default(),
        "listed": store::listed(key), "favourite": store::favourite(key), "rating": store::rating(key), "times": store::read(|d| d.watched.get(key).cloned().unwrap_or_default()),
        "seen": gather::seen(key), "next": meta::coming(&t.episodes, now).map(|e| format!("{} {}", gather::episode_words(e), when(e, now))),
    })
}

/// "comes out Friday 2 January".
fn when(e: &Episode, now: i64) -> String {
    let day = gather::day_words(e.released, now);
    if day.is_empty() { String::new() } else { format!("comes out {}", if matches!(day.as_str(), "Today" | "Tomorrow") { day.to_lowercase() } else { day }) }
}

fn episodes(key: &str, season: i64) -> Vec<Value> {
    let now = fmt::now();
    let t = gather::known(key).unwrap_or_default();
    let next = store::read(|d| gather::up_next(d, key, &t.episodes, now).map(|e| e.id.clone()));
    t.episodes
        .iter()
        .filter(|e| e.season == season)
        .map(|e| {
            let plays = store::episode_key(key, &e.id);
            let out = meta::out(e, now);
            json!({
                "plays": plays, "n": e.number, "place": ways::place_words(e.season, e.number), "name": e.name, "words": e.overview, "still": e.still, "out": out, "next": next.as_deref() == Some(&e.id),
                "when": if out { gather::date_words(e.released) } else { gather::day_words(e.released, now) }, "watched": store::watched(&plays), "part": gather::share_of(&plays),
            })
        })
        .collect()
}

fn whole(key: &str) -> Result<Title, String> {
    // a film's page may be a list's few words: the add-on says the rest
    addons::title(key).or_else(|e| known(key).ok_or(e))
}

// ── what there is to play ───────────────────────────────────────────────────

fn known_ways(plays: &str) -> Option<Arc<Ways>> {
    let now = fmt::now();
    let mut all = lock(&WAYS);
    let all = all.get_or_insert_default();
    all.retain(|_, x| now - x.0 < KEPT);
    all.get(plays).map(|x| x.1.clone())
}

fn find_ways(plays: &str, a: &Value) -> Arc<Ways> {
    if let Some(w) = known_ways(plays).filter(|_| !yes(a, "again")) {
        return w;
    }
    let title = whole(store::title_of(plays)).ok();
    let (archive, off) = store::read(|d| (d.archive, d.disable_p2p));
    let how = Look { cap: n(a, "cap"), peers: !off && movie::peers().is_some(), country: country(a), archive };
    let found = Arc::new(ways::look(plays, title.as_ref(), &how));
    lock(&WAYS).get_or_insert_default().insert(plays.into(), (fmt::now(), found.clone()));
    found
}

fn forget_ways() {
    *lock(&WAYS) = None;
}

fn whose(w: &Way) -> String {
    if matches!(w, Way::File(_)) { "This phone".into() } else { w.whose().into() }
}

/// Every way there is, by where it comes from.
fn told_ways(found: &Ways) -> Value {
    let sources: Vec<Value> = found
        .sources()
        .iter()
        .map(|x| {
            let lines: Vec<Value> = found.lines(&x.key).iter().map(|l| json!({ "key": l.key, "quality": l.quality, "words": l.words, "facts": l.facts, "p2p": l.p2p })).collect();
            json!({ "key": x.key, "name": found.way(lines[0]["key"].as_str().unwrap_or_default()).map(|w| whose(&w)).unwrap_or_else(|| x.name.clone()), "lines": lines })
        })
        .collect();
    json!({ "sources": sources, "why": if found.is_empty() { found.why() } else { String::new() }, "elsewhere": found.streams.elsewhere.iter().map(|e| json!({ "name": e.name, "url": e.url })).collect::<Vec<_>>() })
}

fn last_of(key: &str) -> Option<Way> {
    lock(&LAST).get_or_insert_default().get(key).cloned()
}

fn peers_known(key: &str) -> bool {
    store::view(KNOWN).split(' ').any(|k| k == key)
}

/// Which way starts by itself: the one most like what this title played last. A
/// P2P stream only when you've chosen one for this title before.
fn pick(plays: &str, a: &Value) -> Answer {
    let key = store::title_of(plays);
    let found = find_ways(plays, a);
    let was = last_of(key);
    match found.follows(was.as_ref()).or_else(|| found.best(None).filter(|_| peers_known(key) || yes(a, "said"))) {
        Some(w) => Ok(json!({ "way": w.key(), "p2p": w.p2p(), "whose": whose(&w) })),
        None if found.is_empty() => Err(found.why()),
        None => Ok(json!({ "peers": true })),
    }
}

/// What the player needs to play one of them.
fn stream(plays: &str, a: &Value) -> Answer {
    let way = find_ways(plays, a).way(s(a, "way")).ok_or("This stream isn’t there any more. Look again for others.")?;
    let key = store::title_of(plays);
    if way.p2p() {
        if store::p2p_disabled() {
            return Err("P2P is turned off in Settings.".into());
        }
        if !peers_known(key) && !local::private() {
            let kept = store::view(KNOWN);
            let list: Vec<&str> = std::iter::once(key).chain(kept.split(' ').filter(|k| !k.is_empty())).take(100).collect();
            store::set_view(KNOWN, &list.join(" "));
        }
    }
    lock(&LAST).get_or_insert_default().insert(key.into(), way.clone());
    let line = way.line();
    let mut out = json!({ "whose": whose(&way), "quality": line.quality, "words": line.words, "p2p": way.p2p() });
    let more = match &way {
        Way::File(f) => json!({ "file": f.path }),
        Way::Archive(c) => {
            let rungs: Vec<Value> = c.item.rungs.iter().map(|r| json!({ "height": r.height, "url": r.url })).collect();
            let subs: Vec<Value> = c.item.subs.iter().map(|x| json!({ "url": x.url, "label": x.label, "lang": x.lang, "from": "Internet Archive" })).collect();
            json!({ "rungs": rungs, "subs": subs })
        }
        Way::Stream(x) => {
            let b = BACKEND.get().ok_or("This room isn’t open.")?;
            let (guard, open) = b.prepare_movie(x.source.clone());
            let subs = bridge::captions(guard.subtitles(), s(a, "lang"));
            let at = open().map_err(|e| e.to_string())?;
            *lock(&PLAYING) = Some(guard);
            match at.strip_prefix("p2p:").and_then(|w| serde_json::from_str::<Value>(w).ok()) {
                Some(peer) => json!({ "peer": peer, "subs": subs }),
                None => json!({ "url": at, "subs": subs }),
            }
        }
    };
    if let (Some(o), Value::Object(m)) = (out.as_object_mut(), more) {
        o.extend(m);
    }
    Ok(out)
}

/// Your add-ons' subtitles for it: those made for this very file first. Their
/// addresses stay here; Kotlin names one by its place.
fn subtitles(plays: &str, a: &Value) -> Answer {
    let file = known_ways(plays).and_then(|w| w.way(s(a, "way"))).map(|w| w.file()).unwrap_or_default();
    let all = addons::subtitles(plays, &file, &ways::yours(s(a, "lang"), s(a, "locale")));
    let told = all.iter().enumerate().map(|(i, x)| json!({ "at": i, "from": x.addon, "label": x.label, "lang": x.lang })).collect();
    *lock(&WORDS) = (plays.into(), all);
    Ok(told)
}

/// One of them, as a file the player reads.
fn subtitle(plays: &str, at: i64) -> Answer {
    let one = {
        let kept = lock(&WORDS);
        kept.1.get(at.max(0) as usize).filter(|_| kept.0 == plays).cloned()
    };
    let one = one.ok_or("These subtitles aren’t there any more.")?;
    let text = MovieSubtitle::at(&one.url, &one.label, &one.lang).ok_or("These subtitles can’t be read.")?.text().map_err(|_| "These subtitles didn’t load. Try others.")?;
    let kind = if text.trim_start_matches('\u{feff}').trim_start().starts_with("WEBVTT") { "vtt" } else { "srt" };
    let path = local::cache_dir().join("subtitles").join(format!("addon-{at}.{kind}"));
    local::write_private(&path, text.as_bytes(), false).map_err(|_| "There’s no room on the phone for the subtitles.")?;
    Ok(json!(path.to_string_lossy()))
}

/// What plays, as the player's item, with the titles' own words.
fn item(plays: &str) -> Answer {
    let t = whole(store::title_of(plays))?;
    let mut i = ways::item(&t, plays);
    // it plays under a name of its own; what's kept in Saved is the title
    i["plays"] = json!(plays);
    i["saved"] = gather::saved_item(&t.key(), &gather::brief_of(&t));
    i["poster"] = json!(t.poster);
    i["show"] = json!(t.name);
    i["year"] = json!(t.year);
    i["season"] = i["extra"]["season"].clone();
    i["label"] = i["extra"]["label"].clone();
    i["words"] = i["extra"]["description"].clone();
    i["place"] = json!(match (i["extra"]["season"].as_i64(), i["extra"]["episode"].as_i64()) {
        (Some(s), Some(e)) => ways::place_words(s, e),
        _ => String::new(),
    });
    i["minutes"] = json!(t.minutes);
    i["start"] = json!(gather::start_at(plays));
    if !local::private() {
        ways::remember(&t);
    }
    let id = plays.split_once(' ').map(|x| x.1).unwrap_or_default();
    let (now, key) = (fmt::now(), t.key());
    // the ones beside it, by name, for the player's buttons
    let near = |e: &Episode| json!({ "plays": store::episode_key(&key, &e.id), "title": if e.name.is_empty() { format!("Episode {}", e.number) } else { e.name.clone() }, "still": e.still });
    i["after"] = json!(meta::after(&t.episodes, id, now).map(near));
    let at = t.episodes.iter().position(|e| e.id == id);
    i["before"] = json!(at.and_then(|i| t.episodes[..i].last()).filter(|e| e.season > 0).map(near));
    i["goes_on"] = json!(store::read(|d| d.follow_on));
    Ok(i)
}

// ── what's yours ────────────────────────────────────────────────────────────

/// The player's progress. Says when it counted as watched.
fn progress(plays: &str, a: &Value) -> Value {
    let num = |k: &str| a[k].as_f64().filter(|x| x.is_finite()).unwrap_or(0.0);
    if local::private() || !gather::progress(plays, num("position"), num("duration"), s(a, "label"), fmt::now()) {
        return json!({});
    }
    let off = !plays.contains(' ') && store::read(|d| d.off_watchlist) && store::listed(plays);
    if off {
        store::set_listed("watchlist", plays, false, fmt::now());
    }
    json!({ "watched": true, "off": off })
}

fn mark(a: &Value) {
    let now = fmt::now();
    let on = yes(a, "on");
    let key = s(a, "key");
    let at = a["at"].as_i64().filter(|t| *t > 0);
    match s(a, "what") {
        "watchlist" => store::set_listed("watchlist", key, on, now),
        "favourite" => store::set_listed("favourites", key, on, now),
        "rating" => store::rate(key, a["value"].as_f64().unwrap_or(0.0).clamp(0.0, 10.0), now),
        // an episode, a season's worth of them, or a film
        "watched" => {
            let all: Vec<String> = a["plays"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_else(|| vec![key.to_string()]);
            for plays in &all {
                match (on, at) {
                    (true, _) if store::watched(plays) && all.len() > 1 => {}
                    (true, _) => _ = store::mark_watched(plays, at.unwrap_or(now)),
                    // one time of them
                    (false, Some(at)) => store::change(|d| {
                        if let Some(v) = d.watched.get_mut(plays) {
                            v.retain(|t| *t != at);
                            if v.is_empty() {
                                d.watched.remove(plays);
                            }
                        }
                    }),
                    (false, None) => store::unmark_watched(plays, true),
                }
            }
        }
        "place" => store::change(|d| {
            d.places.remove(key);
        }),
        _ => {}
    }
    // it's yours in some way now: what it is stays known when its add-on is away
    if let Some(t) = known(store::title_of(key)) {
        ways::remember(&t);
    }
}

/// What of yours the lists show on every title.
fn mine() -> Value {
    let (listed, favourites, stars, watched, places) = store::read(|d| {
        let marks = |l: &[store::Mark]| -> Vec<String> { l.iter().map(|m| m.key.clone()).collect() };
        let stars: Map<String, Value> = d.ratings.iter().map(|m| (m.key.clone(), json!(m.value))).collect();
        let watched: Vec<String> = d.watched.iter().filter(|x| !x.1.is_empty()).map(|x| x.0.clone()).collect();
        let places: Vec<String> = d.places.keys().cloned().collect();
        (marks(&d.watchlist), marks(&d.favourites), stars, watched, places)
    });
    let mut series: Vec<String> = watched.iter().filter(|k| k.contains(' ')).map(|k| store::title_of(k).to_string()).collect();
    series.sort_unstable();
    series.dedup();
    let mut seen: Vec<String> = watched.iter().filter(|k| !k.contains(' ')).cloned().collect();
    seen.extend(series.into_iter().filter(|k| gather::seen(k)));
    let places: Map<String, Value> = places.into_iter().map(|p| (p.clone(), json!(gather::share_of(&p)))).filter(|x| x.1.as_f64().unwrap_or(0.0) > 0.0).collect();
    json!({ "listed": listed, "favourites": favourites, "stars": stars, "seen": seen, "places": places })
}

fn list(a: &Value) -> Value {
    let asked = s(a, "which");
    let which = gather::SHELVES.iter().map(|x| x.0).find(|k| *k == asked).unwrap_or("watchlist");
    // a shelf with nothing on it stays out of the way, but for the first
    let shelves: Vec<Value> = gather::SHELVES
        .iter()
        .filter(|(k, _)| *k == which || *k == "watchlist" || !gather::shelf(k, None).is_empty())
        .map(|(k, name)| json!({ "key": k, "name": if *k == "files" { "On this phone" } else { name } }))
        .collect();
    let keys = keys_of(which, Kind::of(s(a, "kind")));
    json!({ "shelves": shelves, "items": cards(&titles(&keys)) })
}

fn calendar() -> Value {
    let (now, start) = (fmt::now(), fmt::day_start(0));
    let mut days: Vec<(String, Vec<Value>)> = Vec::new();
    for c in gather::coming(&addons::titles_of(&gather::followed()), start - 7 * DAY, start + 120 * DAY) {
        let day = gather::day_words(c.at, now);
        let line = json!({ "key": c.key, "plays": c.plays, "title": c.name, "label": c.label, "still": c.still });
        match days.last_mut() {
            Some(d) if d.0 == day => d.1.push(line),
            _ => days.push((day, vec![line])),
        }
    }
    days.into_iter().map(|(day, items)| json!({ "day": day, "items": items })).collect()
}

fn addon_lines() -> Value {
    addons::lines().iter().map(|l| json!({ "key": l.key, "name": l.name, "what": l.what, "words": l.words, "went": l.went, "on": l.on, "own": l.own, "page": l.page })).collect()
}

/// What's on the list of add-ons changed: what they said before doesn't count.
fn addons_changed() {
    lock(&SHELVES).clear();
    forget_ways();
}

// ── the calls ───────────────────────────────────────────────────────────────

fn call(what: &str, a: Value) -> Answer {
    let (key, plays) = (s(&a, "key"), s(&a, "plays"));
    Ok(match what {
        "private" => Value::Null,
        // whether the P2P module is on this phone
        "peers" => {
            movie::set_peers(yes(&a, "on").then(|| Arc::new(Elsewhere) as _));
            forget_ways();
            Value::Null
        }
        // films an older version knew by Wikidata's number
        "settle" => {
            let old = store::unsettled();
            if !old.is_empty() {
                store::settle(&free::numbers(&old)?);
            }
            json!(old.len())
        }
        "home" => home(&a),
        "rows" => return rows(&a),
        "fill" => {
            let mut keys = keys_of(s(&a, "which"), None);
            keys.extend(gather::going(fmt::now()).into_iter().map(|g| g.key));
            json!(fill(&keys))
        }
        "shelves" => shelves(yes(&a, "again")).iter().map(|x| json!({ "key": x.key, "kind": x.catalog.kind().word(), "title": x.title, "addon": x.addon, "genres": x.catalog.genres, "needs_genre": x.catalog.needs_genre })).collect(),
        "catalogue" => return catalogue(&a),
        "search" => json!(cards(&addons::search(s(&a, "words"))?)),
        // from what's kept, at once; `title` asks
        "known" => known(key).map_or(Value::Null, |t| page(&t, &a)),
        "title" => page(&whole(key)?, &a),
        "you" => you(key),
        "episodes" => json!(episodes(key, n(&a, "season"))),
        "ways" => told_ways(&find_ways(plays, &a)),
        "pick" => return pick(plays, &a),
        "stream" => return stream(plays, &a),
        "subtitles" => return subtitles(plays, &a),
        "subtitle" => return subtitle(plays, n(&a, "at")),
        "item" => return item(plays),
        "stop" => {
            *lock(&PLAYING) = None;
            Value::Null
        }
        "progress" => progress(plays, &a),
        "mark" => {
            mark(&a);
            Value::Null
        }
        "mine" => mine(),
        "going" => gather::going(fmt::now()).iter().filter_map(going_on).collect(),
        "list" => list(&a),
        "calendar" => calendar(),
        // your own files, as Kotlin found them in the folders you gave
        "files" => {
            let seen = a["files"].as_array().into_iter().flatten().filter(|x| shape::is_film_file(s(x, "name"))).map(|x| library::Seen { path: s(x, "path").into(), name: s(x, "name").into(), folder: s(x, "folder").into(), size: n(x, "size") as u64, mtime: n(x, "mtime") }).collect();
            let (all, unknown) = library::settle(seen);
            forget_ways();
            json!({ "all": all, "unknown": unknown })
        }
        "saved" => {
            let t = whole(key)?;
            gather::saved_item(&t.key(), &gather::brief_of(&t))
        }
        "saved_id" => json!(gather::saved_id(key)),
        // which title something in Saved is
        "of_saved" => match gather::of_saved(&a["item"]) {
            Some(Saved::Key(k)) => json!(k),
            Some(Saved::Tmdb(id)) => json!(free::of_tmdb(id)),
            None => Value::Null,
        },
        "regions" => regions::REGIONS.iter().map(|r| json!([r.0, regions::region_name(r.0)])).collect(),
        "choices" => store::read(|d| json!({ "region": d.region, "archive": d.archive, "off_watchlist": d.off_watchlist, "p2p_off": d.disable_p2p, "follow_on": d.follow_on })),
        "choose" => {
            let v = &a["value"];
            let on = v.as_bool().unwrap_or(false);
            store::change(|d| match key {
                "region" => d.region = v.as_str().unwrap_or("").into(),
                "archive" => d.archive = on,
                "off_watchlist" => d.off_watchlist = on,
                "p2p_off" => d.disable_p2p = on,
                "follow_on" => d.follow_on = on,
                _ => {}
            });
            forget_ways();
            Value::Null
        }
        "addons" => addon_lines(),
        "addons_learn" => {
            addons::learn();
            addon_lines()
        }
        "addon_add" => {
            let name = addons::add(s(&a, "link"))?;
            addons_changed();
            json!(name)
        }
        "addon_on" => {
            addons::switch(key, yes(&a, "on"));
            addons_changed();
            Value::Null
        }
        "addon_drop" => {
            *lock(&GONE) = addons::remove(key);
            addons_changed();
            Value::Null
        }
        "addon_back" => {
            let gone = lock(&GONE).take();
            if let Some(gone) = gone {
                addons::restore(gone);
            }
            addons_changed();
            Value::Null
        }
        "addon_move" => {
            addons::move_by(key, n(&a, "by") as i32);
            addons_changed();
            Value::Null
        }
        // its own page can hold what you set up there: only for the browser, when asked
        "addon_page" => json!(addons::page_of(key)),
        "offers" => json!(addons::community()?.iter().map(|o| json!({ "url": o.url, "name": o.name, "what": o.what, "words": o.words, "setup": o.setup })).collect::<Vec<_>>()),
        "shares" => Value::Object(share::shares(s(&a, "kind"))),
        "take" => {
            share::take(s(&a, "kind"), a["changes"].as_object().unwrap_or(&Map::new()));
            Value::Null
        }
        _ => return Err(format!("films: {what}?")),
    })
}

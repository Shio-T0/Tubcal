//! Stremio add-ons: where everything in the room comes from. One gives
//! catalogues, another says what a title is, others have streams or subtitles.
//! Four come with Tubcal; the rest are the ones you add.
//!
//! A link can hold a sign-in, so it's only ever used to ask: what's shown is the
//! add-on's name and its host. Every address is checked by the backend
//! (`addon_json`): public HTTPS, and nothing on this computer or your network.

use super::kept::{self, DAY, HOUR, cached};
use super::meta::{self, Kind, Title, clean};
use super::store::{self, Addon};
use super::streams::{self, Elsewhere, Row, Stream, Subtitle};
use crate::api::{Get, seg};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;
use std::time::Duration;
use url::Url;

const CINEMETA: &str = "https://v3-cinemeta.strem.io/manifest.json";
pub const PUBLIC_DOMAIN: &str = "https://caching.stremio.net/publicdomainmovies.now.sh/manifest.json";

/// The ones that come with Tubcal, all of them Stremio's own.
pub const OWN: [(&str, &str); 4] = [
    (CINEMETA, "Cinemeta"),
    ("https://opensubtitles-v3.strem.io/manifest.json", "OpenSubtitles"),
    ("https://watchhub.strem.io/manifest.json", "WatchHub"),
    (PUBLIC_DOMAIN, "Public Domain Movies"),
];

/// Stremio's list of add-ons other people made.
const COMMUNITY: &str = "https://api.strem.io/addonscollection.json";
const ENV: &str = "TUBCAL_STREMIO_ADDON_URL";
const MOST: usize = 32;
/// How long one may take, in seconds.
const PATIENCE: u64 = 12;

// ── asking ──────────────────────────────────────────────────────────────────

fn fetch(url: &str, seconds: u64) -> Result<Value, String> {
    #[cfg(test)]
    if let Some(v) = tests::fake(url) {
        return v;
    }
    // a stand-in on this computer, to try the room without anybody's server
    #[cfg(debug_assertions)]
    if let Some(at) = std::env::var("TUBCAL_ADDON_AT").ok().filter(|_| url.contains("//stand-in.example/")) {
        let url = url.replacen("https://stand-in.example", &at, 1);
        return ureq::get(&url).call().map_err(|e| e.to_string())?.body_mut().read_json().map_err(|e| e.to_string());
    }
    tubcal_core::backend::addon_json(url, Duration::from_secs(seconds), 24 * 1024 * 1024).map_err(|e| e.to_string())
}

/// The same question to several at once, so a slow one holds the others up only
/// as long as it may take itself. The answers keep the order.
fn at_once<A: Sync, B: Send>(all: &[A], ask: impl Fn(&A) -> B + Sync) -> Vec<B> {
    let ask = &ask;
    std::thread::scope(|s| {
        let asked: Vec<_> = all.iter().map(|a| s.spawn(move || ask(a))).collect();
        asked.into_iter().filter_map(|t| t.join().ok()).collect()
    })
}

// ── what an add-on can do ───────────────────────────────────────────────────

/// Which titles one of its answers is for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    kinds: Vec<Kind>,
    /// How an id has to start; none: any.
    prefixes: Vec<String>,
}

impl Scope {
    fn has(&self, kind: Kind, id: &str) -> bool {
        self.kinds.contains(&kind) && (self.prefixes.is_empty() || self.prefixes.iter().any(|p| id.starts_with(p.as_str())))
    }
}

/// A catalogue, as the add-on lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    /// movie | series | anime, as it's asked for.
    pub path: String,
    pub id: String,
    pub name: String,
    pub genres: Vec<String>,
    /// It answers only when a genre is given.
    pub needs_genre: bool,
    /// It can look for words, and `only_search`: it does nothing else.
    pub search: bool,
    pub only_search: bool,
    pub skip: bool,
}

impl Catalog {
    pub fn kind(&self) -> Kind {
        Kind::of(&self.path).unwrap_or(Kind::Series)
    }

    /// "Popular films", "New series": its own name, with what's in it.
    pub fn title(&self) -> String {
        let l = self.name.to_lowercase();
        let said = ["film", "movie", "series", "show", "anime", "tv"].iter().any(|w| l.contains(w));
        let what = match self.path.as_str() {
            "movie" => "films",
            "anime" => "anime",
            _ => "series",
        };
        if self.name.is_empty() {
            return format!("{}{}", what[..1].to_uppercase(), &what[1..]);
        }
        if said { self.name.clone() } else { format!("{} {what}", self.name) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub words: String,
    pub catalogs: Vec<Catalog>,
    pub meta: Scope,
    pub stream: Scope,
    pub subtitles: Scope,
    /// It has to be set up on its own page before it answers.
    pub setup: bool,
    /// It has such a page.
    pub page: bool,
    pub adult: bool,
}

/// Films and series only; an anime is a series.
fn kinds(v: &Value) -> Vec<Kind> {
    let mut out: Vec<Kind> = v.list("types").iter().filter_map(Value::as_str).filter_map(|t| if t == "anime" { Some(Kind::Series) } else { Kind::of(t) }).collect();
    out.dedup();
    out
}

fn prefixes(v: &Value) -> Vec<String> {
    v.list("idPrefixes").iter().filter_map(Value::as_str).filter(|p| !p.is_empty()).map(String::from).collect()
}

fn catalog(v: &Value) -> Option<Catalog> {
    let path = v.s("type");
    let id = v.s("id");
    if !matches!(path, "movie" | "series" | "anime") || id.is_empty() || id.len() > 300 {
        return None;
    }
    let mut c = Catalog { path: path.into(), id: id.into(), name: clean(v.s("name"), 60), ..Default::default() };
    // the older way to say it, and the one that took its place
    for name in v.list("extraSupported").iter().filter_map(Value::as_str) {
        c.search |= name == "search";
        c.skip |= name == "skip";
    }
    for name in v.list("extraRequired").iter().filter_map(Value::as_str) {
        match name {
            "genre" => c.needs_genre = true,
            "search" => (c.search, c.only_search) = (true, true),
            _ => return None,
        }
    }
    for x in v.list("extra") {
        let needed = x.b("isRequired");
        match x.s("name") {
            "genre" => {
                c.needs_genre |= needed;
                c.genres = x.list("options").iter().filter_map(|o| o.as_str().map(String::from).or_else(|| o.as_i64().map(|n| n.to_string()))).map(|g| clean(&g, 60)).filter(|g| !g.is_empty()).take(200).collect();
            }
            "search" => {
                c.search = true;
                c.only_search |= needed;
            }
            "skip" => c.skip = true,
            // your own shows' list and the like: nothing here to give it
            _ if needed => return None,
            _ => {}
        }
    }
    if c.genres.is_empty() {
        c.genres = v.list("genres").iter().filter_map(Value::as_str).map(|g| clean(g, 60)).filter(|g| !g.is_empty()).take(200).collect();
    }
    (!c.needs_genre || !c.genres.is_empty()).then_some(c)
}

impl Manifest {
    pub fn read(m: &Value) -> Self {
        let mut out = Manifest {
            name: clean(m.s("name"), 60),
            words: clean(m.s("description"), 300),
            catalogs: m.list("catalogs").iter().take(300).filter_map(catalog).collect(),
            setup: m.at("behaviorHints").b("configurationRequired"),
            page: m.at("behaviorHints").b("configurable"),
            adult: m.at("behaviorHints").b("adult"),
            ..Default::default()
        };
        for r in m.list("resources") {
            let name = r.as_str().unwrap_or_else(|| r.s("name"));
            // one that names its own types and ids means those, not the add-on's
            let from = |field: &str| if r.get(field).is_some() { r } else { m };
            let scope = Scope { kinds: kinds(from("types")), prefixes: prefixes(from("idPrefixes")) };
            match name {
                "meta" => out.meta = scope,
                "stream" => out.stream = scope,
                "subtitles" => out.subtitles = scope,
                _ => {}
            }
        }
        out
    }

    /// "Catalogues and streams": what it's good for here. "": nothing.
    pub fn what(&self) -> String {
        let all = [(!self.catalogs.is_empty(), "catalogues"), (!self.meta.kinds.is_empty(), "details"), (!self.stream.kinds.is_empty(), "streams"), (!self.subtitles.kinds.is_empty(), "subtitles")];
        let has: Vec<String> = all.iter().filter(|x| x.0).map(|x| x.1.to_string()).collect();
        let mut s = super::shape::names(&has);
        if let Some(c) = s.get_mut(..1) {
            c.make_ascii_uppercase();
        }
        s
    }
}

// ── your add-ons ────────────────────────────────────────────────────────────

pub fn from_environment() -> bool {
    std::env::var_os(ENV).is_some()
}

/// Every add-on, in the order it's asked and shown.
fn all() -> Vec<Addon> {
    let own = |(url, name): &(&str, &str)| Addon { url: (*url).into(), name: (*name).into(), off: false };
    let mut all = store::read(|d| d.addons.clone()).unwrap_or_default();
    // one that came with a later version
    for (i, o) in OWN.iter().enumerate() {
        if !all.iter().any(|a| a.url == o.0) {
            all.insert(i.min(all.len()), own(o));
        }
    }
    if let Ok(url) = std::env::var(ENV) {
        all.retain(is_own);
        all.push(Addon { url, ..Default::default() });
    }
    all
}

fn is_own(a: &Addon) -> bool {
    OWN.iter().any(|(url, _)| a.url == *url)
}

fn change<R>(f: impl FnOnce(&mut Vec<Addon>) -> R) -> R {
    let mut now = all();
    store::change(|d| {
        let r = f(&mut now);
        d.addons = Some(now);
        r
    })
}

/// An add-on's manifest, however its link was copied.
fn manifest_url(input: &str) -> Result<Url, String> {
    let input = input.trim();
    let https = input.strip_prefix("stremio://").map(|tail| format!("https://{tail}"));
    let mut url = tubcal_core::backend::public_media_url(https.as_deref().unwrap_or(input))
        .filter(|url| url.query().is_none() && url.fragment().is_none())
        .ok_or("Paste the add-on’s https:// or stremio:// link.")?;
    // its own page, or the page it's set up on, is where people copy it from
    if !url.path().ends_with("/manifest.json") {
        let path = url.path().trim_end_matches('/');
        let path = format!("{}/manifest.json", path.strip_suffix("/configure").unwrap_or(path));
        url.set_path(&path);
    }
    Ok(url)
}

/// What an add-on is switched, removed and asked by. Not its link.
fn key(url: &str) -> String {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn host(url: &str) -> String {
    manifest_url(url).ok().and_then(|u| u.host_str().map(|h| clean(h, 80))).unwrap_or_default()
}

/// By its manifest, else by where it is.
fn name(a: &Addon) -> String {
    [a.name.clone(), host(&a.url)].into_iter().find(|n| !n.is_empty()).unwrap_or_else(|| "An add-on".into())
}

fn manifest_key(url: &str) -> String {
    format!("manifest:{url}")
}

fn manifest_of(a: &Addon) -> Option<Manifest> {
    let url = manifest_url(&a.url).ok()?;
    let v = cached(&manifest_key(url.as_str()), DAY, || fetch(url.as_str(), PATIENCE)).ok()?;
    let m = Manifest::read(&v);
    // one from before there was a list has no name yet
    if a.name.is_empty() && !m.name.is_empty() {
        change(|all| all.iter_mut().filter(|x| x.url == a.url).for_each(|x| x.name.clone_from(&m.name)));
    }
    (!m.adult).then_some(m)
}

/// The ones that are on, with what they can do.
fn on() -> Vec<(Addon, Manifest)> {
    let on: Vec<Addon> = all().into_iter().filter(|a| !a.off).collect();
    at_once(&on, |a| manifest_of(a).map(|m| (a.clone(), m))).into_iter().flatten().collect()
}

/// An add-on as the Add-ons page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub key: String,
    pub name: String,
    /// "Catalogues and streams"
    pub what: String,
    /// Its own words for itself, else where it is.
    pub words: String,
    /// How the last look for streams went.
    pub went: String,
    pub on: bool,
    /// It comes with Tubcal: it can be turned off, not removed.
    pub own: bool,
    /// Its own page, where it's set up.
    pub page: bool,
}

/// Your add-ons, from what's known of them (`learn` asks).
pub fn lines() -> Vec<Line> {
    let last = LAST.lock().unwrap().clone().unwrap_or_default();
    let line = |a: Addon| {
        let m = manifest_url(&a.url).ok().and_then(|u| kept::any(&manifest_key(u.as_str()))).map(|v| Manifest::read(&v)).unwrap_or_default();
        let own = is_own(&a);
        Line {
            key: key(&a.url),
            name: name(&a),
            what: m.what(),
            words: if m.words.is_empty() { host(&a.url) } else { m.words },
            went: last.get(&a.url).filter(|_| !a.off).map(|o| o.words()).unwrap_or_default(),
            on: !a.off,
            page: m.page && !own,
            own,
        }
    };
    all().into_iter().map(line).collect()
}

/// Ask every one that's on what it can do. Off the interface thread.
pub fn learn() {
    on();
}

fn usable(m: &Manifest) -> Result<(), String> {
    if m.setup {
        return Err("This add-on has to be set up on its own page first. Paste the link it gives you there.".into());
    }
    if m.adult {
        return Err("Add-ons for adults only can’t be added.".into());
    }
    if m.what().is_empty() {
        return Err("This add-on has nothing for films or series.".into());
    }
    Ok(())
}

/// Ask an add-on what it is and put it on the list. The answer is its name.
pub fn add(input: &str) -> Result<String, String> {
    let url = manifest_url(input)?;
    let v = fetch(url.as_str(), PATIENCE).map_err(|_| "Couldn’t read that add-on. Check the link and your connection.")?;
    let m = Manifest::read(&v);
    usable(&m)?;
    kept::put(&manifest_key(url.as_str()), &v);
    let name = if m.name.is_empty() { host(url.as_str()) } else { m.name };
    change(|all| {
        // one that's added again is wanted: it's turned on, under its new name
        if let Some(a) = all.iter_mut().find(|a| manifest_url(&a.url).is_ok_and(|u| u == url)) {
            a.off = false;
            if !is_own(a) {
                a.name.clone_from(&name);
            }
            return Ok(name);
        }
        if all.len() >= MOST {
            return Err(format!("{MOST} add-ons is the most. Remove one first."));
        }
        all.push(Addon { url: url.into(), name: name.clone(), off: false });
        Ok(name)
    })
}

pub fn switch(which: &str, on: bool) {
    change(|all| all.iter_mut().filter(|a| key(&a.url) == which).for_each(|a| a.off = !on));
}

/// Take one off the list. What's returned puts it back (`restore`).
pub fn remove(which: &str) -> Option<(usize, Addon)> {
    change(|all| {
        let at = all.iter().position(|a| key(&a.url) == which && !is_own(a))?;
        Some((at, all.remove(at)))
    })
}

pub fn restore((at, addon): (usize, Addon)) {
    change(|all| {
        if !all.iter().any(|a| a.url == addon.url) {
            all.insert(at.min(all.len()), addon);
        }
    });
}

/// One place up or down: the first to answer with a title is the one that's
/// believed, and its catalogues come first.
pub fn move_by(which: &str, by: i32) {
    change(|all| {
        let Some(at) = all.iter().position(|a| key(&a.url) == which) else { return };
        let to = at as i32 + by;
        if (0..all.len() as i32).contains(&to) {
            all.swap(at, to as usize);
        }
    });
}

/// The page an add-on is set up on, for the browser. Only when it's asked for:
/// the link can hold what you set up there before.
pub fn page_of(which: &str) -> Option<String> {
    let a = all().into_iter().find(|a| key(&a.url) == which)?;
    setup_page(&a.url)
}

fn setup_page(url: &str) -> Option<String> {
    let mut u = manifest_url(url).ok()?;
    let path = u.path().strip_suffix("/manifest.json")?.to_string();
    u.set_path(&format!("{path}/configure"));
    Some(u.into())
}

// ── other people's ──────────────────────────────────────────────────────────

/// An add-on on Stremio's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub url: String,
    pub name: String,
    pub what: String,
    pub words: String,
    /// Where it's set up first; "" when it needs nothing.
    pub setup: String,
    pub streams: bool,
}

/// Stremio's list, without the ones you have and those of no use here.
pub fn community() -> Result<Vec<Offer>, String> {
    let v = cached(COMMUNITY, DAY, || fetch(COMMUNITY, 20)).map_err(|_| "Stremio’s list didn’t load. Try again later.")?;
    let have: HashSet<String> = all().iter().filter_map(|a| manifest_url(&a.url).ok()).map(String::from).collect();
    Ok(offers(&v, &have))
}

fn offers(v: &Value, have: &HashSet<String>) -> Vec<Offer> {
    let mut seen = HashSet::new();
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            let url: String = manifest_url(x.s("transportUrl")).ok()?.into();
            let m = Manifest::read(x.at("manifest"));
            if have.contains(&url) || m.adult || m.name.is_empty() || m.what().is_empty() || !seen.insert(m.name.to_lowercase()) {
                return None;
            }
            let setup = if m.setup { setup_page(&url)? } else { String::new() };
            Some(Offer { what: m.what(), streams: !m.stream.kinds.is_empty(), url, name: m.name, words: m.words, setup })
        })
        .collect()
}

// ── catalogues ──────────────────────────────────────────────────────────────

/// A catalogue of one of your add-ons.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelf {
    /// "<add-on>/<path>/<id>", what it's chosen by.
    pub key: String,
    pub addon: String,
    pub title: String,
    pub catalog: Catalog,
    base: String,
}

fn base(url: &str) -> String {
    manifest_url(url).map(String::from).unwrap_or_default().trim_end_matches("manifest.json").trim_end_matches('/').to_string()
}

/// Every catalogue that can be looked through.
pub fn shelves() -> Vec<Shelf> {
    let mut out: Vec<Shelf> = Vec::new();
    for (a, m) in on() {
        for c in m.catalogs.iter().filter(|c| !c.only_search) {
            out.push(Shelf { key: format!("{}/{}/{}", key(&a.url), c.path, c.id), addon: name(&a), title: c.title(), catalog: c.clone(), base: base(&a.url) });
        }
    }
    // the same name twice says whose it is
    let count = out.iter().fold(HashMap::<String, usize>::new(), |mut n, s| {
        *n.entry(s.title.to_lowercase()).or_default() += 1;
        n
    });
    for s in out.iter_mut().filter(|s| count[&s.title.to_lowercase()] > 1) {
        s.title = format!("{} ({})", s.title, s.addon);
    }
    out
}

/// A piece of a catalogue.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub titles: Vec<Title>,
    /// Where the next piece starts; None: that's all.
    pub next: Option<usize>,
}

fn catalog_url(base: &str, c: &Catalog, extras: &[(&str, &str)]) -> String {
    let extra = extras.iter().map(|(k, v)| format!("{k}={}", seg(v))).collect::<Vec<_>>().join("&");
    let extra = if extra.is_empty() { extra } else { format!("/{extra}") };
    format!("{base}/catalog/{}/{}{extra}.json", c.path, seg(&c.id))
}

/// A line of a catalogue without what only a title's page needs.
fn slim(v: &Value) -> Value {
    const NEEDED: [&str; 17] = [
        "id", "imdb_id", "type", "name", "poster", "background", "description", "releaseInfo", "year", "released", "imdbRating", "runtime", "genres", "genre", "director", "cast", "behaviorHints",
    ];
    json!(NEEDED.iter().filter_map(|k| v.get(*k).map(|x| ((*k).to_string(), x.clone()))).collect::<serde_json::Map<_, _>>())
}

fn metas(url: &str, ttl: i64) -> Result<Value, String> {
    cached(&format!("catalog:{url}"), ttl, || {
        let v = fetch(url, PATIENCE)?;
        let list = v.get("metas").and_then(Value::as_array).ok_or("It has no catalogue there.")?;
        Ok(json!({ "metas": list.iter().take(1000).map(slim).collect::<Vec<_>>(), "more": v.get("hasMore").and_then(Value::as_bool) }))
    })
}

fn titles(v: &Value, kind: Kind) -> Vec<Title> {
    let mut seen = HashSet::new();
    v.list("metas").iter().filter_map(|m| meta::title(m, kind)).filter(|t| seen.insert(t.key())).collect()
}

/// A catalogue's titles from `skip` on, in a genre ("": all of it).
pub fn catalogue(shelf: &Shelf, genre: &str, skip: usize) -> Result<Page, String> {
    let c = &shelf.catalog;
    let genre = if genre.is_empty() && c.needs_genre { c.genres.first().map(String::as_str).unwrap_or_default() } else { genre };
    let from = skip.to_string();
    let mut extras = Vec::new();
    if !genre.is_empty() {
        extras.push(("genre", genre));
    }
    if skip > 0 {
        extras.push(("skip", from.as_str()));
    }
    let v = metas(&catalog_url(&shelf.base, c, &extras), 6 * HOUR).map_err(|_| format!("{} didn’t answer.", shelf.addon))?;
    let n = v.list("metas").len();
    let more = c.skip && n > 0 && v.get("more").and_then(Value::as_bool).unwrap_or(n >= 20);
    Ok(Page { titles: titles(&v, c.kind()), next: more.then_some(skip + n) })
}

/// Every add-on that can look for words is asked; each title once, the ones the
/// first add-on found first.
pub fn search(words: &str) -> Result<Vec<Title>, String> {
    let words = clean(words, 200);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let ask: Vec<(String, Catalog)> = on().into_iter().flat_map(|(a, m)| m.catalogs.into_iter().filter(|c| c.search && !(c.needs_genre && !c.only_search)).map(move |c| (base(&a.url), c))).take(24).collect();
    if ask.is_empty() {
        return Err("None of your add-ons can search. Turn on Cinemeta, or add one that can.".into());
    }
    let got = at_once(&ask, |(base, c)| metas(&catalog_url(base, c, &[("search", &words)]), DAY).map(|v| titles(&v, c.kind())));
    if got.iter().all(Result::is_err) {
        return Err("Your add-ons didn’t answer. Check your connection.".into());
    }
    let mut seen = HashSet::new();
    let mut lists: Vec<std::vec::IntoIter<Title>> = got.into_iter().flatten().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    // the best of each first, or a second list would start below fifty
    while !lists.is_empty() {
        lists.retain_mut(|l| match l.next() {
            Some(t) => {
                if seen.insert(t.key()) {
                    out.push(t);
                }
                true
            }
            None => false,
        });
    }
    let asked = words.to_lowercase();
    out.sort_by_key(|t| {
        let name = t.name.to_lowercase();
        if super::shape::same_title(&t.name, &words) { 0 } else if name.starts_with(&asked) { 1 } else { 2 }
    });
    Ok(out)
}

// ── a title ─────────────────────────────────────────────────────────────────

fn meta_key(kind: Kind, id: &str) -> String {
    format!("meta:{}", meta::key(kind, id))
}

/// What's kept of a title's page, however old.
pub fn known(key: &str) -> Option<Title> {
    let (kind, id) = meta::parts(key)?;
    meta::title(&kept::any(&meta_key(kind, id))?, kind)
}

/// All about a title, from the first add-on that has it.
pub fn title(key: &str) -> Result<Title, String> {
    let (kind, id) = meta::parts(key).ok_or("That isn’t a film or a series.")?;
    let ttl = if kind == Kind::Series { 12 * HOUR } else { 3 * DAY };
    let v = cached(&meta_key(kind, id), ttl, || {
        let ask: Vec<(Addon, Manifest)> = on().into_iter().filter(|(_, m)| m.meta.has(kind, id)).collect();
        if ask.is_empty() {
            return Err("None of your add-ons knows this title.".to_string());
        }
        for (a, _) in &ask {
            if let Ok(v) = fetch(&format!("{}/meta/{}/{}.json", base(&a.url), kind.word(), seg(id)), PATIENCE) {
                let m = v.at("meta");
                if meta::title(m, kind).is_some() {
                    return Ok(m.clone());
                }
            }
        }
        Err("Your add-ons have nothing on this title just now.".into())
    })?;
    meta::title(&v, kind).ok_or_else(|| "Your add-ons have nothing on this title.".into())
}

/// Several titles, as far as they can be had.
pub fn titles_of(keys: &[String]) -> Vec<Title> {
    // Cinemeta takes a handful at a time without complaint
    keys.chunks(6).flat_map(|some| at_once(some, |k| title(k).ok())).flatten().collect()
}

// ── streams ─────────────────────────────────────────────────────────────────

/// How an add-on's last look for streams went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Found(usize),
    /// Only P2P streams, which can't play just now.
    Peers,
    /// Only pages on other sites.
    Links,
    Unplayable,
    Nothing,
    Silent,
}

/// By the add-on's link. Never written to disk.
static LAST: Mutex<Option<HashMap<String, Outcome>>> = Mutex::new(None);

impl Outcome {
    fn words(self) -> String {
        match self {
            Self::Found(1) => "1 stream last time",
            Self::Found(n) => return format!("{n} streams last time"),
            Self::Peers => "Only P2P streams last time",
            Self::Links => "Links to other sites last time",
            Self::Unplayable => "Nothing Tubcal can play last time",
            Self::Nothing => "Nothing last time",
            Self::Silent => "Didn’t answer last time",
        }
        .into()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Streams {
    /// The best first.
    pub all: Vec<Stream>,
    pub elsewhere: Vec<Elsewhere>,
    pub went: Vec<(String, Outcome)>,
}

/// What every add-on has to play for a film or an episode (`plays`). `cap`: the
/// largest picture you let films have, 0 for any.
pub fn streams(plays: &str, cap: i64, peers: bool) -> Streams {
    let Some((kind, id)) = streams::asked_by(plays) else { return Streams::default() };
    let ask: Vec<(Addon, Manifest)> = on().into_iter().filter(|(_, m)| m.stream.has(kind, &id)).collect();
    let got = at_once(&ask, |(a, _)| (a.clone(), fetch(&format!("{}/stream/{}/{}.json", base(&a.url), kind.word(), seg(&id)), PATIENCE + 8)));
    let mut out = Streams::default();
    let mut last = HashMap::new();
    for (a, answer) in got {
        let who = name(&a);
        let (mut found, mut from_peers, mut links, mut others) = (0, 0, 0, 0);
        let outcome = match &answer {
            Err(_) => Outcome::Silent,
            Ok(v) => {
                for row in v.list("streams").iter().take(400) {
                    match streams::read(row, &who, peers) {
                        Row::Stream(s) => {
                            found += 1;
                            out.all.push(*s);
                        }
                        Row::Peers => from_peers += 1,
                        Row::Elsewhere(e) => {
                            links += 1;
                            if !out.elsewhere.iter().any(|x| x.url == e.url || x.name == e.name) {
                                out.elsewhere.push(e);
                            }
                        }
                        Row::No => others += 1,
                    }
                }
                match (found, from_peers, links, others) {
                    (0, 0, 0, 0) => Outcome::Nothing,
                    (0, 0, 0, _) => Outcome::Unplayable,
                    (0, 0, _, _) => Outcome::Links,
                    (0, ..) => Outcome::Peers,
                    (n, ..) => Outcome::Found(n),
                }
            }
        };
        last.insert(a.url.clone(), outcome);
        out.went.push((who, outcome));
    }
    LAST.lock().unwrap().get_or_insert_default().extend(last);
    streams::order(&mut out.all, cap);
    out
}

/// Why there's nothing to play, when there isn't. `peers_off`: why P2P streams
/// can't be, in words.
pub fn why(went: &[(String, Outcome)], peers_off: &str) -> String {
    let any = |o: Outcome| went.iter().any(|x| x.1 == o);
    let silent: Vec<String> = went.iter().filter(|x| x.1 == Outcome::Silent).map(|x| x.0.clone()).collect();
    if went.is_empty() {
        "None of your add-ons has streams for this. Add one that does under Add-ons.".into()
    } else if any(Outcome::Peers) {
        peers_off.into()
    } else if !silent.is_empty() && silent.len() == went.len() {
        format!("{} didn’t answer. Try again in a moment.", super::shape::names(&silent))
    } else if any(Outcome::Unplayable) {
        "Your add-ons only have streams Tubcal can’t play for this.".into()
    } else {
        "Your add-ons have no streams for this.".into()
    }
}

/// Why P2P streams can't play just now ("" when they can).
pub fn peers_off() -> &'static str {
    if tubcal_core::backend::movie::peers().is_none() {
        "There are only P2P streams for this, and the P2P module isn’t installed."
    } else if store::p2p_turned_off() {
        "There are only P2P streams for this, and P2P is turned off."
    } else {
        ""
    }
}

/// Subtitles for what's playing, from every add-on that has some.
pub fn subtitles(plays: &str, file: &str, yours: &[String]) -> Vec<Subtitle> {
    let Some((kind, id)) = streams::asked_by(plays) else { return Vec::new() };
    let ask: Vec<(Addon, Manifest)> = on().into_iter().filter(|(_, m)| m.subtitles.has(kind, &id)).collect();
    let got = at_once(&ask, |(a, _)| {
        let url = format!("{}/subtitles/{}/{}.json", base(&a.url), kind.word(), seg(&id));
        cached(&format!("subtitles:{url}"), DAY, || fetch(&url, PATIENCE)).map(|v| streams::subtitles(&v, &name(a), file, yours)).unwrap_or_default()
    });
    let mut seen = HashSet::new();
    got.into_iter().flatten().filter(|s| seen.insert(s.url.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up add-ons, all under `.example`. None: ask for real (the live tests).
    pub fn fake(url: &str) -> Option<Result<Value, String>> {
        let rest = url.strip_prefix("https://")?;
        let (host, path) = rest.split_once('/')?;
        if !host.ends_with(".example") {
            return None;
        }
        let film = |id: &str, name: &str| json!({ "id": id, "type": "movie", "name": name, "videos": [1, 2, 3] });
        Some(Ok(match (host, path) {
            ("streams.example", "manifest.json") => json!({ "name": "Streams", "resources": ["stream"], "types": ["movie", "series"], "idPrefixes": ["tt"], "catalogs": [] }),
            ("streams.example", "stream/series/tt0000001%3A1%3A2.json") => json!({ "streams": [
                { "url": "https://cdn.example/a.mp4", "name": "720p" }, { "url": "https://cdn.example/b.mp4", "name": "1080p" },
                { "infoHash": "0123456789012345678901234567890123456789" }, { "externalUrl": "https://shop.example/x", "name": "A shop" },
            ] }),
            ("words.example", "catalog/movie/all/search=two%20words%20%26%20more.json") => json!({ "metas": [film("tt0000002", "Something else"), film("tt0000003", "Two Words & More")] }),
            _ => return Some(Err("Nothing there.".into())),
        }))
    }

    #[test]
    fn a_link_is_taken_however_it_was_copied() {
        let same = "https://example.org/key/manifest.json";
        for s in [same, "stremio://example.org/key/manifest.json", "https://example.org/key/", " https://example.org/key/configure "] {
            assert_eq!(manifest_url(s).unwrap().as_str(), same, "{s}");
        }
        for bad in ["", "http://example.org/manifest.json", "https://127.0.0.1/manifest.json", "https://me:pass@example.org/manifest.json", "https://example.org/manifest.json?key=1", "file:///etc/passwd"] {
            assert!(manifest_url(bad).is_err(), "{bad}");
        }
        assert_eq!(setup_page(same).unwrap(), "https://example.org/key/configure");
    }

    #[test]
    fn a_manifest_says_what_its_good_for() {
        let m = Manifest::read(&json!({
            "name": " Cine\u{202e}meta ", "resources": ["catalog", "meta", { "name": "stream", "types": ["movie"], "idPrefixes": ["tt", "kitsu:"] }], "types": ["movie", "series", "tv"], "idPrefixes": ["tt"],
            "catalogs": [
                { "type": "movie", "id": "top", "name": "Popular", "extra": [{ "name": "genre", "options": ["Action", "Drama"] }, { "name": "search" }, { "name": "skip" }] },
                { "type": "series", "id": "year", "name": "New", "extra": [{ "name": "genre", "options": [2026, 2025], "isRequired": true }] },
                { "type": "series", "id": "last-videos", "extra": [{ "name": "lastVideosIds", "isRequired": true }] },
                { "type": "tv", "id": "live", "name": "Live" },
                { "type": "anime", "id": "find", "name": "Kitsu", "extraSupported": ["search"], "extraRequired": ["search"] },
            ],
        }));
        assert_eq!((m.name.as_str(), m.what().as_str()), ("Cinemeta", "Catalogues, details and streams"));
        let ids: Vec<_> = m.catalogs.iter().map(|c| (c.id.as_str(), c.search, c.only_search, c.skip, c.needs_genre)).collect();
        assert_eq!(ids, [("top", true, false, true, false), ("year", false, false, false, true), ("find", true, true, false, false)]);
        assert_eq!(m.catalogs[1].genres, ["2026", "2025"]);
        assert_eq!(m.catalogs.iter().map(Catalog::title).collect::<Vec<_>>(), ["Popular films", "New series", "Kitsu anime"]);
        assert!(m.meta.has(Kind::Series, "tt0000001") && !m.meta.has(Kind::Series, "kitsu:1"));
        assert!(m.stream.has(Kind::Movie, "kitsu:1") && !m.stream.has(Kind::Series, "tt0000001"));
        assert!(Manifest::read(&json!({ "name": "Radio", "resources": ["stream"], "types": ["channel"] })).what().is_empty());
        for bad in [json!({ "behaviorHints": { "configurationRequired": true } }), json!({ "behaviorHints": { "adult": true }, "resources": ["stream"], "types": ["movie"] }), json!({})] {
            assert!(usable(&Manifest::read(&bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_is_asked_for_is_written_as_the_protocol_wants_it() {
        let c = Catalog { path: "movie".into(), id: "top".into(), ..Default::default() };
        assert_eq!(catalog_url("https://x.example", &c, &[]), "https://x.example/catalog/movie/top.json");
        assert_eq!(catalog_url("https://x.example/key", &c, &[("genre", "Sci-Fi & Fantasy"), ("skip", "50")]), "https://x.example/key/catalog/movie/top/genre=Sci-Fi%20%26%20Fantasy&skip=50.json");
        assert_eq!(base("https://x.example.org/key/manifest.json"), "https://x.example.org/key");
    }

    #[test]
    fn what_a_catalogue_keeps_is_little() {
        let v = slim(&json!({ "id": "tt0000001", "name": "A film", "videos": [1], "links": [2], "poster": "x" }));
        assert_eq!(v, json!({ "id": "tt0000001", "name": "A film", "poster": "x" }));
    }

    #[test]
    fn why_nothing_plays_is_said_plainly() {
        let w = |l: &[Outcome]| why(&l.iter().enumerate().map(|(i, o)| (format!("Add-on {i}"), *o)).collect::<Vec<_>>(), "P2P is off.");
        assert!(w(&[]).contains("under Add-ons"));
        assert_eq!(w(&[Outcome::Nothing, Outcome::Peers]), "P2P is off.");
        assert_eq!(w(&[Outcome::Silent, Outcome::Silent]), "Add-on 0 and Add-on 1 didn’t answer. Try again in a moment.");
        assert_eq!(w(&[Outcome::Silent, Outcome::Links]), "Your add-ons have no streams for this.");
        assert!(w(&[Outcome::Unplayable]).contains("can’t play"));
    }

    #[test]
    fn stremios_list_leaves_out_what_you_have_and_what_is_of_no_use() {
        let one = |url: &str, name: &str, more: Value| {
            let mut m = json!({ "name": name, "resources": ["stream"], "types": ["movie"] });
            m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({ "transportUrl": url, "manifest": m })
        };
        let list = json!([
            one("https://a.example.org/manifest.json", "Mine", json!({})), one("https://b.example.org/manifest.json", "One", json!({})), one("https://c.example.org/manifest.json", "one", json!({})),
            one("https://d.example.org/manifest.json", "Set up", json!({ "behaviorHints": { "configurationRequired": true } })), one("https://e.example.org/manifest.json", "Radio", json!({ "types": ["channel"] })),
            one("http://f.example.org/manifest.json", "Plain", json!({})),
        ]);
        let got = offers(&list, &HashSet::from(["https://a.example.org/manifest.json".to_string()]));
        assert_eq!(got.iter().map(|o| (o.name.as_str(), o.setup.as_str(), o.streams)).collect::<Vec<_>>(), [("One", "", true), ("Set up", "https://d.example.org/configure", true)]);
    }

    // goes to the internet: Stremio's own add-ons
    // cargo test -p tubcal-films addons::tests::live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live() {
        let shelves = shelves();
        for s in &shelves {
            println!("{} [{}] {} genres", s.title, s.addon, s.catalog.genres.len());
        }
        let first = catalogue(&shelves[0], "", 0).unwrap();
        let second = catalogue(&shelves[0], "", first.next.unwrap()).unwrap();
        println!("{} then {}: {}", first.titles.len(), second.titles.len(), first.titles[0].name);
        // a list that moves can have a title or two on both pages
        let new = second.titles.iter().filter(|t| !first.titles.contains(t)).count();
        assert!(new * 2 > second.titles.len(), "{new} new of {}", second.titles.len());
        for t in search("Seven Samurai").unwrap().iter().take(3) {
            println!("{} {} ({})", t.key(), t.name, t.year);
        }
        let t = title("series:tt0944947").unwrap();
        println!("{} {}: {} episodes, {:?}", t.name, t.year, t.episodes.len(), t.seasons());
        let s = streams("movie:tt0063350", 0, false);
        println!("{} streams, {:?}, {:?}", s.all.len(), s.elsewhere, s.went);
        for s in subtitles("movie:tt0063350", "Night.of.the.Living.Dead.1968.1080p.BluRay.x264.mkv", &["en".into()]).iter().take(8) {
            println!("{} {}", s.lang, s.label);
        }
        println!("{} on Stremio's list", community().unwrap().len());
    }
}

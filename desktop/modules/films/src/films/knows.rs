//! What Films & Series can tell somebody who asks: your lists, what you've seen and
//! what you thought of it; what your add-ons know of a film or a series; and what
//! there is of a kind or a year. It opens them, and plays them where you are.

use super::gather::{self, SHELVES};
use super::meta::{self, Kind, Title};
use super::{addons, find, store, watch};
use crate::{fmt, nav, pool};
use serde_json::Value;
use std::collections::HashSet;
use tubcal_core::ask::{self, Ask, Done, Found, List, Page, Source, Whole, Wish, fit, ranked, short};

pub struct Knows;

fn with_year(name: &str, year: &str) -> String {
    if year.is_empty() { name.to_string() } else { format!("{name} ({year})") }
}

/// How a title stands with you: "on their list, they gave it 8/10".
fn stands(key: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(g) = gather::going(fmt::now()).into_iter().find(|g| g.key == key) {
        match (g.label.is_empty(), g.left > 0.0) {
            (true, true) => out.push(format!("stopped with {} left", fmt::span(g.left))),
            (false, true) => out.push(format!("in the middle of episode {}, {} left", g.label, fmt::span(g.left))),
            (false, false) => out.push(format!("next for them is episode {}", g.label)),
            _ => {}
        }
    }
    let watched = store::times_watched(key).into_iter().max();
    let seen = store::read(|d| d.watched.keys().filter(|k| *k != key && store::title_of(k) == key).count());
    if store::listed(key) {
        // the day it was put there isn't a day it was watched
        out.push(if watched.is_none() && seen == 0 { "on their list to watch, not seen yet" } else { "on their list to watch" }.into());
    }
    if let Some(at) = watched {
        out.push(format!("watched {}", fmt::date(at)));
    }
    if seen > 0 {
        out.push(format!("{} seen", fmt::plural_of(seen, "episode", "episodes")));
    }
    let rating = store::rating(key);
    if rating > 0.0 {
        out.push(format!("they gave it {rating}/10"));
    }
    if store::favourite(key) {
        out.push("a favourite".into());
    }
    out
}

fn found(t: &Title, at: i64, words: &[String]) -> Found {
    let stands = stands(&t.key()).join(", ");
    let what = if t.kind == Kind::Series { "series" } else { "film" };
    let by = t.directors.join(" and ");
    let about = format!("{what} {} {stands} {} {}", t.genres.join(" "), t.year, t.cast.join(" "));
    Found {
        id: t.key(),
        title: with_year(&t.name, &t.year),
        from: if by.is_empty() { what.into() } else { format!("{what} by {by}") },
        at,
        words: [t.genres.join(", "), short(&t.overview, 200)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". "),
        score: if words.is_empty() { 0.0 } else { fit(words, &t.name, &by, &about) },
        note: stands,
    }
}

/// Everything of yours, each once, with when you last did something about it.
fn mine() -> Vec<(Title, i64)> {
    let mut seen = HashSet::new();
    SHELVES.iter().flat_map(|(which, _)| gather::shelf(which, None)).filter(|k| seen.insert(k.key.clone())).filter_map(|k| Some((gather::known(&k.key).filter(|t| !t.name.is_empty())?, k.at))).collect()
}

/// All they watched, the last one first: the shelf of that name has only films they
/// finished, and "what did I watch last" may well be a series.
fn watched() -> Vec<gather::Kept> {
    let mut all: Vec<gather::Kept> = ["watching", "watched"].into_iter().flat_map(|s| gather::shelf(s, None)).collect();
    all.sort_by_key(|k| std::cmp::Reverse(k.at));
    let mut seen = HashSet::new();
    all.retain(|k| seen.insert(k.key.clone()));
    all
}

/// What comes out of these in the next months, with its day.
fn coming_out(titles: &[Title], now: i64) -> Vec<Found> {
    let one = |c: gather::Coming| {
        let t = titles.iter().find(|t| t.key() == c.key)?;
        let what = if c.label.is_empty() { "the film".into() } else { format!("a NEW EPISODE, {},", c.label) };
        Some(Found { note: format!("{what} comes out then"), words: String::new(), ..found(t, c.at, &[]) })
    };
    gather::coming(titles, now, now + 120 * 86_400).into_iter().filter_map(one).collect()
}

// ── one title ───────────────────────────────────────────────────────────────

fn episode_line(t: &Title, e: &meta::Episode, now: i64) -> String {
    let plays = store::episode_key(&t.key(), &e.id);
    let when = if e.released == 0 { String::new() } else if meta::out(e, now) { format!(", out {}", fmt::date(e.released)) } else { format!(", comes out {}", fmt::date(e.released)) };
    format!("{}{}{when}{}", meta::place(e), if e.name.is_empty() { String::new() } else { format!(" \"{}\"", e.name) }, if store::watched(&plays) { ", seen" } else { "" })
}

/// All its page says, in sentences. `about`: what's asked of it.
fn sheet(t: &Title, about: &str) -> String {
    let (key, now) = (t.key(), fmt::now());
    let series = t.kind == Kind::Series;
    let mut out = vec![format!("{}, a {}.", with_year(&t.name, &t.year), if series { "series" } else { "film" })];
    let stands = stands(&key).join(", ");
    out.push(if stands.is_empty() { "It isn't in the user's lists.".into() } else { format!("The user and it: {stands}.") });
    if t.minutes > 0 {
        out.push(format!("{} {} minutes long.", if series { "An episode is about" } else { "It's" }, t.minutes));
    }
    if !series && t.released > 0 {
        out.push(format!("It came out on {}.", fmt::date(t.released)));
    }
    for (what, text) in [
        ("Directed by", t.directors.join(", ")),
        ("Written by", t.writers.join(", ")),
        ("With", t.cast.join(", ")),
        ("Kind", t.genres.join(", ")),
        ("Country", t.country.clone()),
        ("Awards", t.awards.clone()),
        ("IMDb's score out of ten", if t.score > 0.0 { format!("{:.1}", t.score) } else { String::new() }),
    ] {
        if !text.is_empty() {
            out.push(format!("{what}: {}.", text.trim_end_matches('.')));
        }
    }
    if series {
        let seasons: Vec<i64> = t.seasons().into_iter().filter(|s| *s > 0).collect();
        let aired = t.episodes.iter().filter(|e| e.season > 0 && meta::out(e, now)).count();
        if aired > 0 {
            out.push(format!("{} and {} so far{}.", fmt::plural_of(seasons.len(), "season", "seasons"), fmt::plural_of(aired, "episode", "episodes"), if t.going { ", and it goes on" } else { "" }));
        }
        if let Some(e) = store::read(|d| gather::up_next(d, &key, &t.episodes, now).cloned()) {
            out.push(format!("The user's NEXT EPISODE is {}.", episode_line(t, &e, now)));
        }
        if let Some(e) = meta::coming(&t.episodes, now) {
            out.push(format!("The next one to come out: {}.", episode_line(t, e, now)));
        }
        if let Some(season) = season_asked(about).or_else(|| Wish::of(about).has("episodes").then(|| seasons.last().copied()).flatten()) {
            let lines: Vec<String> = t.episodes.iter().filter(|e| e.season == season).take(40).map(|e| episode_line(t, e, now)).collect();
            if !lines.is_empty() {
                out.push(format!("Season {season}:\n{}", lines.join("\n")));
            }
        }
    }
    if !t.overview.is_empty() {
        out.push(format!("The story: {}", t.overview));
    }
    out.join("\n")
}

/// "episodes of season 2" → 2.
fn season_asked(words: &str) -> Option<i64> {
    let lower = words.to_lowercase();
    lower.split("season").nth(1)?.split_whitespace().next()?.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok()
}

// ── asking the add-ons ──────────────────────────────────────────────────────

/// What somebody wants, out of their words.
#[derive(Debug, PartialEq)]
enum Plan {
    /// Genres (as the add-ons' catalogues call them) and years.
    Kinds { kind: Option<Kind>, genres: Vec<&'static str>, years: Option<(i32, i32)> },
    /// Somebody's.
    By { kind: Option<Kind>, name: String },
    /// `many`: "Akira Kurosawa films", which is what a person made or what's called that.
    Name { kind: Option<Kind>, name: String, many: bool },
}

const GENRES: [(&str, &str); 43] = [
    ("science fiction", "Sci-Fi"),
    ("sci fi", "Sci-Fi"),
    ("scifi", "Sci-Fi"),
    ("romantic comedies", "Romance"),
    ("romantic comedy", "Romance"),
    ("romcom", "Romance"),
    ("rom com", "Romance"),
    ("romantic", "Romance"),
    ("romance", "Romance"),
    ("animated", "Animation"),
    ("animation", "Animation"),
    ("cartoon", "Animation"),
    ("cartoons", "Animation"),
    ("documentaries", "Documentary"),
    ("documentary", "Documentary"),
    ("comedies", "Comedy"),
    ("comedy", "Comedy"),
    ("funny", "Comedy"),
    ("sitcoms", "Comedy"),
    ("sitcom", "Comedy"),
    ("mysteries", "Mystery"),
    ("mystery", "Mystery"),
    ("detective", "Mystery"),
    ("thrillers", "Thriller"),
    ("thriller", "Thriller"),
    ("horror", "Horror"),
    ("scary", "Horror"),
    ("westerns", "Western"),
    ("western", "Western"),
    ("dramas", "Drama"),
    ("drama", "Drama"),
    ("crime", "Crime"),
    ("fantasy", "Fantasy"),
    ("action", "Action"),
    ("adventure", "Adventure"),
    ("war", "War"),
    ("family", "Family"),
    ("historical", "History"),
    ("history", "History"),
    ("biographical", "Biography"),
    ("biopics", "Biography"),
    ("biopic", "Biography"),
    ("sports", "Sport"),
];

const FILM: [&str; 4] = ["films", "film", "movies", "movie"];
const SERIES: [&str; 7] = ["tv series", "tv shows", "tv show", "series", "shows", "show", "tv"];

fn plan(words: &str, this: i32) -> Plan {
    let mut w = Wish::of(words);
    let plural = ["films", "movies", "series", "shows"].iter().any(|x| w.has(x));
    let kind = if w.any(&SERIES) { Some(Kind::Series) } else if w.any(&FILM) { Some(Kind::Movie) } else { None };
    // "the film Psycho"; "The Office" keeps its article
    let whole = if kind.is_some() { w.clone().name() } else { words.trim().to_string() };
    let years = w.years(this);
    let ends = ["from", "in", "since", "before", "after", "that", "between", "until", "and"];
    let by = w.after(&["directed by", "director", "written by", "starring", "featuring", "with the actor", "with the actress"], &ends).or_else(|| if plural { w.after(&["by", "with", "of"], &ends) } else { None });
    if let Some(name) = by.filter(|n| !n.is_empty()) {
        return Plan::By { kind, name };
    }
    w.any(&["best known", "most popular", "popular", "famous", "best", "top", "greatest", "classics", "classic", "highest rated", "newest", "latest", "new", "trending", "good"]);
    let mut genres: Vec<&'static str> = Vec::new();
    for (say, genre) in GENRES {
        if w.take(say) && !genres.contains(&genre) {
            genres.push(genre);
        }
    }
    // "1917" and "Drama" alone are names, "1917 films" and "drama films" aren't
    if w.rest().is_empty() && (plural || kind.is_some() && !genres.is_empty() || genres.len() + usize::from(years.is_some()) > 1) {
        return Plan::Kinds { kind, genres, years };
    }
    // by the very word: "the film Heat" is one, and so may a series be
    let many = words.to_lowercase().split_whitespace().any(|x| matches!(x, "films" | "movies" | "shows"));
    Plan::Name { kind, many, name: if whole.is_empty() { words.trim().to_string() } else { whole } }
}

fn years_words(y: Option<(i32, i32)>) -> String {
    match y {
        None => String::new(),
        Some((a, b)) if a == b => format!(" from {a}"),
        Some((a, b)) if b - a == 9 && a % 10 == 0 => format!(" from the {a}s"),
        Some((a, b)) => format!(" from {a} to {b}"),
    }
}

fn in_years(t: &Title, years: Option<(i32, i32)>) -> bool {
    let year: i32 = t.year.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    years.is_none_or(|(a, b)| (a..=b).contains(&year))
}

/// What the catalogues have of some genres and years. A catalogue by year is asked
/// for the years themselves; else what's popular is sifted.
fn of_kinds(kind: Kind, genres: &[&str], years: Option<(i32, i32)>) -> Vec<Title> {
    let shelves: Vec<_> = addons::shelves().into_iter().filter(|s| s.catalog.kind() == kind).collect();
    let mut asks: Vec<(addons::Shelf, String, usize)> = Vec::new();
    if let Some((a, b)) = years {
        // the year furthest in first, ten at most
        for y in (a..=b).rev().take(10) {
            if let Some(s) = shelves.iter().find(|s| s.catalog.genres.contains(&y.to_string())) {
                asks.push((s.clone(), y.to_string(), 0));
            }
        }
    }
    for g in genres.iter().take(1) {
        if let Some(s) = shelves.iter().find(|s| s.catalog.genres.iter().any(|x| x == g)) {
            asks.extend([0, 50, 100].map(|skip| (s.clone(), g.to_string(), skip)));
        }
    }
    if asks.is_empty() && let Some(s) = shelves.iter().find(|s| !s.catalog.needs_genre) {
        asks.push((s.clone(), String::new(), 0));
    }
    let got: Vec<Title> = std::thread::scope(|s| {
        let all: Vec<_> = asks.iter().map(|(shelf, genre, skip)| s.spawn(move || addons::catalogue(shelf, genre, *skip).map(|p| p.titles).unwrap_or_default())).collect();
        all.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    let mut seen = HashSet::new();
    let mut out: Vec<Title> = got.into_iter().filter(|t| in_years(t, years) && genres.iter().all(|g| t.genres.iter().any(|x| x == g)) && seen.insert(t.key())).collect();
    if years.is_some() {
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
    }
    out
}

fn named(name: &str, kind: Option<Kind>) -> Result<Vec<(f32, Title)>, String> {
    // "Suspiria 2018": the year says which of them
    let mut bare = Wish::of(name);
    let year = bare.years(gather::this_year() + 3).filter(|(a, b)| a == b).map(|y| y.0.to_string()).filter(|_| !bare.rest().is_empty());
    let asked = if year.is_some() { bare.name() } else { name.to_string() };
    let mut all: Vec<(f32, Title)> = addons::search(&asked)?
        .into_iter()
        .filter(|t| kind.is_none_or(|k| t.kind == k))
        .enumerate()
        .map(|(i, t)| (ask::called(&t.name, &asked) - i as f32 * 0.01 + if year.as_ref().is_some_and(|y| t.year.starts_with(y.as_str())) { 2.0 } else { 0.0 }, t))
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = all.first().map_or(0.0, |x| x.0);
    all.retain(|(s, _)| best < 1.5 || *s >= 1.5);
    all.truncate(8);
    Ok(all)
}

/// All that goes by a name; "Twin Peaks cast" is asked for as "Twin Peaks" when
/// nothing is called that whole.
fn go_by(words: &str, kind: Option<Kind>) -> Result<Vec<(f32, Title)>, String> {
    let all = named(words, kind)?;
    if all.first().is_none_or(|(sure, _)| *sure < 1.4) {
        for name in ask::only_names(words).into_iter().take(3) {
            let other = named(&name, kind)?;
            if other.first().is_some_and(|x| x.0 >= 1.4) {
                return Ok(other);
            }
        }
    }
    Ok(all)
}

/// What a search for a person gives, and those of it they made or are in.
fn of_person(name: &str, kind: Option<Kind>) -> Result<(Vec<Title>, Vec<Title>), String> {
    let fold = ask::fold(name);
    let all: Vec<Title> = addons::search(name)?.into_iter().filter(|t| kind.is_none_or(|k| t.kind == k)).collect();
    // a search says little of each: who's in it stands on its page
    let keys: Vec<String> = all.iter().take(20).map(Title::key).collect();
    let part = |people: &[String]| people.iter().any(|p| ask::fold(p) == fold);
    let mut theirs: Vec<Title> = addons::titles_of(&keys).into_iter().filter(|t| part(&t.directors) || part(&t.writers) || part(&t.cast)).collect();
    // what they directed comes before a film that has them in it
    theirs.sort_by_key(|t| !part(&t.directors));
    Ok((all, theirs))
}

fn search(words: &str) -> Result<(String, Vec<Title>), String> {
    let what = |k: Option<Kind>| match k {
        Some(Kind::Series) => "Series",
        Some(Kind::Movie) => "Films",
        None => "Films and series",
    };
    let with = |kind, name: &str| format!("{} by or with {name} that the user's add-ons found. There may be more:", what(kind));
    match plan(words, gather::this_year()) {
        Plan::Kinds { kind, genres, years } => {
            let mut all = Vec::new();
            for k in [Kind::Movie, Kind::Series].into_iter().filter(|k| kind.is_none_or(|w| w == *k)) {
                all.extend(of_kinds(k, &genres, years).into_iter().take(if kind.is_none() { 6 } else { 12 }));
            }
            let sort = if genres.is_empty() { String::new() } else { format!(" ({})", genres.join(", ")) };
            Ok((format!("{}{sort}{}, from the catalogues of the user's add-ons, {}:", what(kind), years_words(years), if years.is_some() { "the best scores on IMDb first" } else { "the most popular first" }), all))
        }
        Plan::By { kind, name } => {
            let (all, theirs) = of_person(&name, kind)?;
            if theirs.is_empty() {
                return Ok((format!("The user's add-ons can't look films up by who made them. What a search for \"{name}\" gives, so check each:"), all.into_iter().take(8).collect()));
            }
            Ok((with(kind, &name), theirs.into_iter().take(12).collect()))
        }
        Plan::Name { kind, name, many } => {
            if many && name.contains(' ') {
                let theirs = of_person(&name, kind)?.1;
                if !theirs.is_empty() {
                    return Ok((with(kind, &name), theirs.into_iter().take(12).collect()));
                }
            }
            let all = go_by(&name, kind)?;
            let hit = all.first().is_some_and(|x| x.0 >= 1.5);
            Ok((if hit || all.is_empty() { String::new() } else { format!("Nothing is called exactly \"{name}\". The nearest:") }, all.into_iter().map(|x| x.1).collect()))
        }
    }
}

// ── playing ─────────────────────────────────────────────────────────────────

/// The episode somebody means: its number in the season they're at, 0 for the
/// newest there is, none for where they are.
fn episode(t: &Title, which: Option<i64>) -> Option<String> {
    let (key, now) = (t.key(), fmt::now());
    let next = store::read(|d| gather::up_next(d, &key, &t.episodes, now).cloned());
    let out = |e: &&meta::Episode| e.season > 0 && meta::out(e, now);
    let e = match which {
        None => next.or_else(|| t.episodes.iter().find(out).cloned()),
        Some(0) => t.episodes.iter().filter(out).next_back().cloned(),
        Some(n) => {
            let season = next.map_or(1, |e| e.season);
            t.episodes.iter().filter(out).find(|e| e.season == season && e.number == n).cloned()
        }
    }?;
    Some(store::episode_key(&key, &e.id))
}

/// Played, or why not, in words.
fn play_it(t: Title, which: Option<i64>, done: Done<String>) {
    let name = with_year(&t.name, &t.year);
    let plays = if t.kind == Kind::Series { episode(&t, which) } else { Some(t.key()) };
    let Some(plays) = plays else { return done(Err(format!("NOT playing: {name} has no such episode out."))) };
    let label = plays.split_once(' ').and_then(|(_, id)| t.episodes.iter().find(|e| e.id == id)).map(|e| format!(", episode {},", meta::place(e))).unwrap_or_default();
    find::ways(&plays.clone(), Some(t.clone()), move |w| {
        let key = t.key();
        let was = watch::last_of(&key);
        let way = w.follows(was.as_ref()).or_else(|| w.best(None).filter(|_| watch::peers_known(&key)));
        done(match way {
            Some(way) => {
                let from = way.whose().to_string();
                watch::play(&t, &plays, way, None);
                Ok(format!("{name}{label} is playing, from {from}."))
            }
            None => {
                super::go_to(&format!("film:{key}"));
                let why = if w.is_empty() { w.why() } else { "There are only P2P streams, which show the user's address to other people, so they have to choose one themselves.".into() };
                Err(format!("{name}{label} is NOT playing. {why} Its page is on the screen now."))
            }
        });
    });
}

fn title_then(id: &str, then: impl FnOnce(Result<Title, String>) + 'static) {
    if meta::parts(id).is_none() {
        return then(Err("That isn't a film or a series.".into()));
    }
    let key = id.to_string();
    pool::interactive(move || addons::title(&key).or_else(|e| gather::known(&key).filter(|t| !t.name.is_empty()).ok_or(e)), then);
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their films and series (the list to watch, where they are in each, what they watched and when, their ratings), and what there is to know about any film or series: story, cast, who made it, length, IMDb score, seasons, when episodes come out"
    }
    fn at_once(&self) -> bool {
        true
    }
    fn also(&self) -> &'static str {
        "film, movie, cinema, series, episode, tv series, tv show, television, stremio"
    }
    fn names(&self) -> Vec<String> {
        mine().into_iter().map(|(t, _)| t.name).collect()
    }
    fn lists(&self) -> &'static [List] {
        const LISTS: [List; 7] = [
            List { key: "watchlist", name: "the films and series on their list to watch", also: "watchlist, watch list, want to watch, to watch, plan to watch, planning to watch, planned, my list, list" },
            List { key: "watching", name: "the films and series they're in the middle of", also: "watching, continue, in the middle of, started, in progress" },
            List { key: "watched", name: "the films and series they watched, the last one first", also: "watched, seen, diary, history, finished, watch last, watched last, last watched" },
            List { key: "coming", name: "the new episodes and films that come out next, of what they follow", also: "coming, coming out, coming out soon, coming soon, comes out, come out, upcoming, calendar, release dates, new episodes" },
            List { key: "rated", name: "the films and series they rated, the best first", also: "rated, ratings, rating, scores, highest rated" },
            List { key: "favourites", name: "their favourite films and series", also: "favourites, favorites, favourite, favorite" },
            List { key: "files", name: "the films and series in their own folders", also: "files, folders, folder, own films, on this computer" },
        ];
        &LISTS
    }
    fn list(&self, key: &str, most: usize, done: Done<Whole>) {
        let name = self.lists().iter().find(|l| l.key == key).map_or("", |l| l.name);
        if key == "coming" {
            let (keys, now) = (gather::followed(), fmt::now());
            return pool::interactive(
                move || {
                    coming_out(&addons::titles_of(&keys), now)
                },
                move |all| done(Ok(Whole::list(name, all, most))),
            );
        }
        let kept = if key == "watched" { watched() } else { gather::shelf(key, None) };
        let mut all: Vec<Found> = kept.into_iter().filter_map(|k| Some(found(&gather::known(&k.key).filter(|t| !t.name.is_empty())?, k.at, &[]))).collect();
        if key == "rated" {
            let rating = |f: &Found| store::rating(&f.id);
            all.sort_by(|a, b| rating(b).total_cmp(&rating(a)));
        }
        done(Ok(Whole::list(name, all, most)));
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        done(Ok(ranked(mine().iter().map(|(t, at)| found(t, *at, &ask.words)).collect(), &ask)));
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // what they watched last, then what comes out next. Each says what its day is:
        // a day alone was taken for the day an episode comes out
        let now = fmt::now();
        let watched = watched().into_iter().filter_map(|k| {
            let f = found(&gather::known(&k.key).filter(|t| !t.name.is_empty())?, k.at, &[]);
            Some(Found { note: format!("the user last watched it then; {}", f.note), ..f })
        });
        let titles: Vec<Title> = gather::followed().iter().filter_map(|k| gather::known(k)).collect();
        let coming = coming_out(&titles, now);
        let of_these = ask.most.saturating_sub(coming.len()).max(ask.most.div_ceil(2));
        done(Ok(watched.take(of_these).chain(coming).take(ask.most).collect()));
    }
    fn read(&self, id: &str, about: &str, done: Done<Whole>) {
        let about = about.to_string();
        title_then(id, move |t| done(t.map(|t| sheet(&t, &about).into())));
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        meta::parts(id).ok_or("That isn't a film or a series.")?;
        nav::go(&format!("film:{id}"));
        Ok(())
    }
    fn play(&self, id: &str, which: Option<i64>, done: Done<String>) {
        title_then(id, move |t| match t {
            Ok(t) => play_it(t, which, done),
            Err(e) => done(Err(e)),
        });
    }
    fn pages(&self) -> Vec<Page> {
        let mut all = vec![
            Page::at("Films & Series", "films, series, home, start", "films"),
            Page::at("Discover films", "discover, browse, catalogues, popular", "films-discover"),
            Page::at("Film calendar", "calendar, release dates, releases, coming out, upcoming, new episodes", "films-calendar"),
            Page::at("Film add-ons", "add-ons, addons, stremio add-ons, streams, sources", "films-addons"),
            Page::with("Search films", "search, find", "the name of a film or a series", |_, rest| {
                let mut w = Wish::of(rest);
                w.any(&FILM);
                super::browse::search(&w.rest());
            }),
        ];
        for (key, name, also) in [
            ("watchlist", "Films to watch", "watchlist, want to watch, to watch, planned"),
            ("watching", "Films in progress", "watching, in progress"),
            ("watched", "Watched films", "watched, seen, history, diary"),
            ("rated", "Rated films", "rated, ratings"),
            ("favourites", "Favourite films", "favourites, favorites, favourite"),
            ("files", "Film files", "folder, folders, files, own films"),
        ] {
            all.push(Page::at(name, also, &format!("films-list:{key}")));
        }
        all
    }
    fn keep(&self, id: &str) -> Option<Value> {
        let t = gather::known(id).filter(|t| !t.name.is_empty())?;
        Some(gather::saved_item(id, &gather::brief_of(&t)))
    }
    fn site(&self) -> Option<&'static str> {
        Some("their Stremio add-ons")
    }
    fn facts(&self) -> &'static str {
        "directed, director, starred, stars in, oscar, oscars, runtime, seasons"
    }
    fn asks(&self) -> &'static str {
        "horror films from the 90s, crime series, films with Setsuko Hara"
    }
    fn look_up(&self, words: &str, done: Done<Whole>) {
        let words = words.to_string();
        pool::interactive(move || search(&words), move |r| done(r.map(|(text, all)| Whole { text, within: all.iter().map(|t| found(t, 0, &[])).collect() })));
    }
    fn by_name(&self, name: &str, done: Done<Vec<Found>>) {
        let mut w = Wish::of(name);
        let kind = if w.any(&SERIES[..4]) { Some(Kind::Series) } else if w.any(&["the film", "the movie", "movie", "film"]) { Some(Kind::Movie) } else { None };
        let name = if kind.is_none() || w.rest().is_empty() { name.to_string() } else { w.name() };
        pool::interactive(move || go_by(&name, kind), move |r| done(r.map(|all| all.iter().take(6).map(|(score, t)| Found { score: *score, ..found(t, 0, &[]) }).collect())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_is_understood() {
        let p = |t: &str| plan(t, 2026);
        assert_eq!(p("science fiction films from the 1980s"), Plan::Kinds { kind: Some(Kind::Movie), genres: vec!["Sci-Fi"], years: Some((1980, 1989)) });
        assert_eq!(p("crime series"), Plan::Kinds { kind: Some(Kind::Series), genres: vec!["Crime"], years: None });
        assert_eq!(p("best horror movies of the 90s"), Plan::Kinds { kind: Some(Kind::Movie), genres: vec!["Horror"], years: Some((1990, 1999)) });
        assert_eq!(p("films by Akira Kurosawa"), Plan::By { kind: Some(Kind::Movie), name: "Akira Kurosawa".into() });
        assert!(matches!(p("movies with Setsuko Hara from the 1950s"), Plan::By { name, .. } if name == "Setsuko Hara"));
    }

    #[test]
    fn a_name_stays_a_name() {
        for n in ["Seven Samurai", "1917", "Tokyo Story", "Akira", "Drama", "The French Connection", "Blade Runner 2049", "Twin Peaks", "The Office"] {
            assert!(matches!(plan(n, 2026), Plan::Name { name, kind: None, .. } if ask::same(&name, n)), "{n}: {:?}", plan(n, 2026));
        }
        assert!(matches!(plan("the film Psycho", 2026), Plan::Name { name, kind: Some(Kind::Movie), many: false } if name == "Psycho"));
        assert!(matches!(plan("Akira Kurosawa films", 2026), Plan::Name { name, many: true, .. } if name == "Akira Kurosawa"));
    }

    #[test]
    fn a_title_is_told_in_sentences() {
        let t = Title { kind: Kind::Movie, id: "tt9".into(), name: "The Well".into(), year: "1961".into(), minutes: 98, directors: vec!["Ada Neri".into()], cast: vec!["Lina Sala".into(), "Ugo Conti".into()], score: 7.4, overview: "A film about a well.".into(), ..Default::default() };
        let s = sheet(&t, "");
        for part in ["The Well (1961), a film.", "It isn't in the user's lists.", "It's 98 minutes long.", "Directed by: Ada Neri.", "With: Lina Sala, Ugo Conti.", "score out of ten: 7.4.", "The story: A film about a well."] {
            assert!(s.contains(part), "no {part:?} in\n{s}");
        }
        assert_eq!(season_asked("the episodes of season 2"), Some(2));
        assert_eq!(season_asked("cast"), None);
    }
}

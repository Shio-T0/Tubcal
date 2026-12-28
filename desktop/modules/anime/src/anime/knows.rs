//! What Anime can tell somebody who asks: your AniList list and where you are in
//! each show; all AniList says of a title, somebody who made it, a character or a
//! studio; and what there is of a kind (`wanted`). It opens and plays them too.
//!
//! Whoever asks gets sentences with nothing left to work out: which season comes
//! after which, what's out by now, what's on your list. What a story keeps for
//! later (spoilers, the names of episodes to come) isn't told.

use super::wanted::{self, Plan, Vocabulary, Wants};
use super::*;
use std::sync::OnceLock;
use tubcal_core::ask::{self, Ask, Done, Found, List, Page, Source, Whole, Wish, around, fit, ranked};

pub struct Knows;

/// A shelf, and all it's called.
const SHELF_WORDS: [(&str, &str, &str); 6] = [
    ("CURRENT", "watching", "watching now, currently watching, started, in progress"),
    ("PLANNING", "planned", "planning, planned, plan to watch, planning to watch, want to watch, watchlist, to watch"),
    ("COMPLETED", "finished", "completed, finished, watched, seen"),
    ("PAUSED", "paused", "paused, on hold, stalled"),
    ("DROPPED", "dropped", "dropped, drop, gave up, given up, abandoned"),
    ("REPEATING", "watching again", "rewatching, repeating"),
];

fn shelf_word(status: &str) -> &'static str {
    SHELF_WORDS.iter().find(|s| s.0 == status).map_or("", |s| s.1)
}

/// The shelf some words name, when they name nothing else: "the anime I dropped".
fn shelf_named(words: &[String]) -> Option<&'static str> {
    let mut w = Wish::of(&words.join(" "));
    w.any(&["anime", "animes", "list", "anilist", "shows", "series", "titles", "shelf"]);
    let mut got = None;
    for (key, _, also) in SHELF_WORDS {
        let mut names: Vec<&str> = also.split(',').map(str::trim).collect();
        names.sort_by_key(|n| std::cmp::Reverse(n.len()));
        if names.iter().fold(false, |g, n| w.take(n) || g) && got.is_none() {
            got = Some(key);
        }
    }
    got.filter(|_| w.rest().is_empty())
}

/// "watched 5 of 12, 2 episodes are out that they haven't watched, from episode 6 on,
/// episode 8 isn't out yet and airs Friday 25 December at 17:30".
fn stands(m: &Value, whole: bool) -> (String, String, Watch) {
    let (status, w, entry) = watch_of(m);
    let mut out = Vec::new();
    if w.watched > 0 {
        out.push(if w.total > 0 { format!("watched {} of {} episodes", w.watched, w.total) } else { format!("watched {}", fmt::plural_of(w.watched as usize, "episode", "episodes")) });
    }
    if w.left > 0 && matches!(status.as_str(), "CURRENT" | "REPEATING" | "PAUSED") {
        // "the next episode" is this one, whatever airs next
        let last = w.next_n + w.left - 1;
        out.push(match w.left {
            1 => format!("THEIR NEXT EPISODE to watch is {}, which is out", w.next_n),
            n => format!("THEIR NEXT EPISODE to watch is {}, which is out, as are all up to {last}: {n} they haven't watched", w.next_n),
        });
    }
    // in a list "the next" would be taken for theirs
    if w.airing_at > fmt::now() && (whole || w.left <= 0) {
        let next = if w.left > 0 { "the next one to AIR, which they can't watch yet, is episode" } else { "all that's out is watched; their next is episode" };
        out.push(if w.watched > 0 || w.left > 0 {
            format!("{next} {}: it airs {} at {}", w.airing_ep, fmt::day_ahead(w.airing_at), fmt::clock_at(w.airing_at))
        } else {
            format!("episode {} isn't out yet and airs {} at {}", w.airing_ep, fmt::day_ahead(w.airing_at), fmt::clock_at(w.airing_at))
        });
    }
    if let Some(s) = entry.i("score_100").filter(|s| *s > 0) {
        out.push(format!("their score is {} out of 10", ten(s)));
    }
    (shelf_word(&status).to_string(), out.join(", "), w)
}

/// 85 → "8.5", 90 → "9".
fn ten(hundred: i64) -> String {
    if hundred % 10 == 0 { (hundred / 10).to_string() } else { format!("{:.1}", hundred as f64 / 10.0) }
}

fn year_of(m: &Value) -> i64 {
    m.i("year").or(m.i("start_year")).unwrap_or(0)
}

/// "TV, 28 episodes, 2023"
fn kind_of(m: &Value) -> String {
    let film = m.s("format") == "MOVIE";
    let mut out = vec![shape::format_word(m.s("format"))];
    if let Some(n) = m.i("episodes").filter(|n| *n > 0 && !film) {
        out.push(fmt::plural_of(n as usize, "episode", "episodes"));
    }
    out.push(match year_of(m) {
        0 => "not out yet".into(),
        y => y.to_string(),
    });
    out.retain(|s| !s.is_empty());
    out.join(", ")
}

fn found(m: &Value, words: &[String], score: f32) -> Found {
    let (shelf, stands, w) = stands(m, false);
    Found {
        id: m.i("id").unwrap_or(0).to_string(),
        title: m.s("title").to_string(),
        from: kind_of(m),
        // nothing is "too old" to be on a list
        at: 0,
        words: if stands.is_empty() { around(words, &shape::plain(m.s("description")), 160) } else { stands },
        note: if w.left > 0 && shelf == "watching" { "watching, episodes to watch".into() } else { shelf },
        score,
    }
}

/// One of what AniList found: its score and its kind say more than how it begins.
fn result(m: &Value, more: &str) -> Found {
    let (shelf, stands, _) = stands(m, false);
    let mut words = Vec::new();
    if !more.is_empty() {
        words.push(more.to_string());
    }
    if let Some(s) = m.i("score").filter(|s| *s > 0) {
        words.push(format!("AniList score {s}%"));
    }
    let genres = genres(m);
    if !genres.is_empty() {
        words.push(genres);
    }
    if !stands.is_empty() {
        words.push(format!("the user {stands}"));
    }
    // what it's about: without, a model makes that up
    let story = ask::short(&unspoiled(m.s("description")), 130);
    if !story.is_empty() {
        words.push(story);
    }
    Found { id: m.i("id").unwrap_or(0).to_string(), title: m.s("title").into(), from: kind_of(m), at: 0, words: words.join(". "), note: if shelf.is_empty() { shelf } else { format!("on the user's list: {shelf}") }, score: 0.0 }
}

fn genres(m: &Value) -> String {
    m.list("genres").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
}

/// Your list's titles, each once.
fn listed() -> Vec<Value> {
    with(|d| d.entries.iter().map(|e| e.at("media").clone()).collect())
}

fn names(m: &Value) -> String {
    let (status, ..) = watch_of(m);
    let shelf = SHELF_WORDS.iter().find(|s| s.0 == status).map_or("", |s| s.2);
    let studios = m.list("studios").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
    format!("{} {} {} {studios} {shelf} anime", m.s("title_romaji"), m.s("title_native"), genres(m))
}

/// What an id is of: "154587" a title, "character:1", "person:95", "studio:569".
fn parts(id: &str) -> Result<(&str, i64), String> {
    let (kind, n) = id.split_once(':').unwrap_or(("title", id));
    n.parse().map(|n| (kind, n)).map_err(|_| "That isn't on AniList.".to_string())
}

fn keep_known(all: &[Value]) {
    with(|d| {
        for m in all {
            if let Some(id) = m.i("id") {
                d.known.entry(id).or_insert_with(|| m.clone());
            }
        }
    });
}

/// A title by its id: the one known here, or AniList's.
fn title_of(id: i64, with_it: impl FnOnce(Result<Value, String>) + 'static) {
    if let Some(m) = with(|d| d.details.get(&id).cloned()) {
        return with_it(Ok(m));
    }
    pool::interactive(move || api().get(&format!("/anime/media/{id}")), move |r: Result<Value, String>| {
        if let Ok(m) = &r {
            remember_media(m);
        }
        with_it(r)
    });
}

// ── what there is to say ────────────────────────────────────────────────────

/// What somebody wants to know of a title, out of the words they asked with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct About {
    order: bool,
    cast: bool,
    crew: bool,
    episodes: bool,
    alike: bool,
    talk: bool,
}

fn about(words: &str) -> About {
    let w = Wish::of(words);
    let any = |all: &[&str]| all.iter().any(|x| w.has(x));
    About {
        order: any(&["order", "sequel", "prequel", "season", "seasons", "follow up", "comes after", "come after", "comes next", "franchise", "timeline", "related", "spin-off", "continuation", "continue"]),
        cast: any(&["cast", "character", "characters", "voice", "voices", "voiced", "voicing", "actor", "actress", "seiyuu", "dub", "dubbed", "plays", "played"]),
        crew: any(&["staff", "crew", "made it", "music", "soundtrack", "composer", "composed", "compose", "score by", "writer", "wrote", "written", "script", "producer", "produced", "designer", "animator", "director", "directed", "song", "theme", "opening", "ending"]),
        episodes: any(&["episode list", "episode titles", "title of episode", "episode called", "episodes called", "name of the episode", "names of the episodes", "which episode", "what episode"]) || (1..=30).any(|n| w.has(&format!("episode {n}"))),
        alike: any(&["like", "similar", "recommend", "recommendation", "liked"]),
        talk: any(&["discussion", "discussions", "comments", "thread", "threads", "forum", "opinions", "people say", "people think", "community"]),
    }
}

/// Text a story keeps for those who've seen it, taken out: AniList's `~!…!~`.
fn unspoiled(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find("~!") {
        out.push_str(&rest[..i]);
        rest = rest[i..].find("!~").map_or("", |j| &rest[i + j + 2..]);
    }
    out.push_str(rest);
    // where the words are from isn't part of them
    while let Some(i) = ["(Source:", "[Source:", "[Written by"].iter().filter_map(|s| out.find(s)).min() {
        let end = out[i..].find([')', ']']).map_or(out.len(), |j| i + j + 1);
        out.replace_range(i..end, "");
    }
    shape::plain(&out).replace("__", "").replace("**", "")
}

fn day_words(d: &str, exact: bool, month: bool) -> String {
    let Ok(t) = chrono::NaiveDate::parse_from_str(d.get(..10).unwrap_or(""), "%Y-%m-%d") else { return String::new() };
    t.format(if exact { "%-d %B %Y" } else if month { "%B %Y" } else { "%Y" }).to_string()
}

fn voice(c: &Value, language: &str) -> Option<String> {
    c.list("voices").iter().find(|v| v.s("language") == language).map(|v| v.s("name").to_string()).filter(|n| !n.is_empty())
}

/// "Frieren (main; voices: Japanese Atsumi Tanezaki, English Mallorie Rodak)"
fn character_line(c: &Value) -> String {
    let role = match c.s("role") {
        "MAIN" => "main character",
        "SUPPORTING" => "supporting character",
        _ => "background character",
    };
    let voices: Vec<String> = ["Japanese", "English"].iter().filter_map(|l| voice(c, l).map(|v| format!("{l} voice {v}"))).collect();
    format!("{} ({role}{})", c.s("name"), if voices.is_empty() { String::new() } else { format!("; {}", voices.join(", ")) })
}

fn relation_words(r: &str) -> &'static str {
    match r {
        "SEQUEL" => "comes after it",
        "PREQUEL" => "comes before it",
        "SIDE_STORY" => "side story",
        "PARENT" => "the main story",
        "SPIN_OFF" => "spin-off",
        "ALTERNATIVE" => "another telling",
        "SUMMARY" | "COMPILATION" => "a recap",
        _ => "related",
    }
}

fn is_anime(m: &Value) -> bool {
    m.s("type") != "MANGA" && !matches!(m.s("format"), "MANGA" | "NOVEL" | "ONE_SHOT" | "MUSIC")
}

/// The roles that made it what it is, and what they're called here.
const CREW: [(&str, &str); 9] = [
    ("Director", "Directed by"),
    ("Chief Director", "Chief director"),
    ("Original Creator", "Original story by"),
    ("Original Story", "Original story by"),
    ("Series Composition", "Written by (series composition)"),
    ("Script", "Script by"),
    ("Screenplay", "Screenplay by"),
    ("Character Design", "Character design by"),
    ("Music", "Music by"),
];

/// "Script (eps 1-3, 5)" is a Script.
fn role_of(r: &str) -> &str {
    r.split(" (").next().unwrap_or(r).trim()
}

fn crew_lines(staff: &[Value]) -> Vec<String> {
    let mut out: Vec<(&str, Vec<String>)> = Vec::new();
    for (role, words) in CREW {
        for s in staff.iter().filter(|s| role_of(s.s("role")) == role) {
            let n = s.s("name").to_string();
            match out.iter_mut().find(|o| o.0 == words) {
                Some(o) if !o.1.contains(&n) => o.1.push(n),
                Some(_) => {}
                None => out.push((words, vec![n])),
            }
        }
    }
    out.into_iter().map(|(w, n)| format!("{w} {}.", n.into_iter().take(4).collect::<Vec<_>>().join(", "))).collect()
}

fn ranking_words(all: &[Value]) -> String {
    let mut out: Vec<String> = Vec::new();
    for r in all {
        let (n, year) = (r.i("rank").unwrap_or(0), r.i("year").unwrap_or(0));
        let of = match (r.b("allTime"), year) {
            (true, _) => "of all time".to_string(),
            (_, 0) => continue,
            // the season's as well would say it three times
            _ if !r.s("season").is_empty() => continue,
            (_, y) => format!("of {y}"),
        };
        out.push(format!("number {n} {} {of}", if r.s("type") == "RATED" { "best rated" } else { "most popular" }));
    }
    out.join(", ")
}

/// All a title's page says, in sentences.
fn sheet(m: &Value, you: &str, want: About) -> String {
    let film = m.s("format") == "MOVIE";
    let now = fmt::now();
    let mut also: Vec<&str> = [m.s("title_romaji"), m.s("title_native")].into_iter().filter(|t| !t.is_empty() && *t != m.s("title")).collect();
    also.dedup();
    let mut out = vec![format!("{}{}", m.s("title"), if also.is_empty() { String::new() } else { format!(" (also {})", also.join(", ")) })];
    // what it is
    let kind = match m.s("format") {
        "TV" => "TV series".into(),
        "ONA" => "series made for the web".into(),
        f => shape::format_word(f),
    };
    let mut line = kind;
    match (m.i("episodes").unwrap_or(0), m.i("duration").unwrap_or(0)) {
        (_, d) if film && d > 0 => line.push_str(&format!(", {}", super::minutes(d))),
        (n, d) if n > 0 => line.push_str(&format!(", {}{}", fmt::plural_of(n as usize, "episode", "episodes"), if d > 0 { format!(" of {d} minutes") } else { String::new() })),
        _ if !film => line.push_str(", how many episodes isn't known yet"),
        _ => {}
    }
    let (from, to) = (day_words(m.s("start_date"), m.b("start_exact"), m.b("start_month")), day_words(m.s("end_date"), true, true));
    let season = [shape::season_word(m.s("season")).to_string(), m.i("year").map(|y| y.to_string()).unwrap_or_default()].join(" ").trim().to_string();
    let of = if film || season.is_empty() || m.s("season").is_empty() { String::new() } else { format!(" ({season} season)") };
    match m.s("status") {
        "FINISHED" if film || from == to => line.push_str(&format!(". Came out {from}")),
        "FINISHED" => line.push_str(&format!(". Finished; it aired from {from}{}{of}", if to.is_empty() { String::new() } else { format!(" to {to}") })),
        "RELEASING" => line.push_str(&format!(". Airing now, since {from}{of}")),
        "NOT_YET_RELEASED" => line.push_str(&format!(". Not out yet{}", if from.is_empty() { ", with no date so far".into() } else { format!("; it starts {from}") })),
        s => line.push_str(&format!(". {}", shape::status_word(s))),
    }
    out.push(line + ".");
    if let (Some(at), Some(n)) = (m.i("next_airing_at").filter(|t| *t > now), m.i("next_episode")) {
        out.push(format!("Next: episode {n} airs {} at {}. {} out so far.", fmt::day_ahead(at), fmt::clock_at(at), fmt::plural_of((n - 1).max(0) as usize, "episode is", "episodes are")));
    }
    out.push(if you.is_empty() { "It isn't on the user's list.".into() } else { format!("The user's list: {you}.") });
    // who
    let studios = m.list("studios").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
    if !studios.is_empty() {
        out.push(format!("Animated by the studio {studios}."));
    }
    out.extend(crew_lines(m.list("staff")));
    if !m.s("source").is_empty() {
        out.push(format!("Based on: {}.", shape::source_word(m.s("source")).to_lowercase()));
    }
    // how it's liked
    if let Some(s) = m.i("score").filter(|s| *s > 0) {
        let ranks = ranking_words(m.list("rankings"));
        out.push(format!("Average score on AniList: {s}%, on {} lists{}.", fmt::grouped(m.i("popularity").unwrap_or(0)), if ranks.is_empty() { String::new() } else { format!("; {ranks}") }));
    }
    let tags = m.list("tags").iter().filter(|t| t.i("rank").unwrap_or(0) >= 60).take(8).map(|t| t.s("name")).collect::<Vec<_>>().join(", ");
    out.push(format!("Genres: {}.{}", genres(m), if tags.is_empty() { String::new() } else { format!(" Themes: {tags}.") }));
    let cast = m.list("characters");
    let most = if want.cast { 24 } else { 6 };
    if !cast.is_empty() {
        out.push(format!("Characters: {}.", cast.iter().take(most).map(character_line).collect::<Vec<_>>().join("; ")));
    }
    let around: Vec<String> = related(m).iter().take(8).map(|(r, x)| format!("{} ({}, {})", x.s("title"), kind_of(x), relation_words(r))).collect();
    if !around.is_empty() && !want.order {
        out.push(format!("Related anime: {}.", around.join("; ")));
    }
    let mut on: Vec<&str> = m.list("streams").iter().map(|s| s.s("site")).filter(|s| !s.is_empty()).collect();
    on.dedup();
    out.push(if on.is_empty() { "AniList names no site that streams it.".into() } else { format!("Streams on: {}.", on.iter().take(8).copied().collect::<Vec<_>>().join(", ")) });
    if want.alike {
        let all: Vec<String> = m.list("recommendations").iter().map(|r| r.at("media")).filter(|x| is_anime(x)).take(10).map(|x| format!("{} ({})", x.s("title"), kind_of(x))).collect();
        if !all.is_empty() {
            out.push(format!("People who like it recommend: {}.", all.join("; ")));
        }
    }
    let story = unspoiled(m.s("description"));
    if !story.is_empty() {
        out.push(format!("Story: {}", ask::short(&story, 900)));
    }
    out.join("\n")
}

/// The anime around a title, what comes after and before it first.
fn related(m: &Value) -> Vec<(String, Value)> {
    let place = |r: &str| match r {
        "SEQUEL" => 0,
        "PREQUEL" => 1,
        "PARENT" => 2,
        "SIDE_STORY" => 3,
        "SPIN_OFF" | "ALTERNATIVE" => 4,
        _ => 5,
    };
    let mut all: Vec<(String, Value)> = m.list("relations").iter().filter(|r| is_anime(r.at("media")) && !matches!(r.s("relation"), "CHARACTER" | "OTHER")).map(|r| (r.s("relation").to_string(), r.at("media").clone())).collect();
    all.sort_by_key(|(r, x)| (place(r), x.s("start_date").to_string()));
    all
}

/// Everything before and after a title, in the order it came out. The links are
/// followed until they lead nowhere new; a few requests at most.
fn chain(m: &Value) -> Vec<Value> {
    let mut all: HashMap<i64, Value> = HashMap::from([(m.i("id").unwrap_or(0), m.clone())]);
    let next = |links: &[Value], all: &mut HashMap<i64, Value>| -> Vec<i64> {
        let mut fresh = Vec::new();
        for l in links.iter().filter(|l| matches!(l.s("relation"), "SEQUEL" | "PREQUEL") && is_anime(l.at("media"))) {
            if let Some(id) = l.at("media").i("id").filter(|id| !all.contains_key(id)) {
                all.insert(id, l.at("media").clone());
                fresh.push(id);
            }
        }
        fresh
    };
    let mut ids = next(m.list("relations"), &mut all);
    for _ in 0..5 {
        if ids.is_empty() {
            break;
        }
        let batch = ids.iter().take(25).map(i64::to_string).collect::<Vec<_>>().join(",");
        let Ok(page) = api().get(&format!("/anime/relations?ids={batch}")) else { break };
        ids = next(page.list("relations"), &mut all);
    }
    let mut out: Vec<Value> = all.into_values().collect();
    let when = |m: &Value| if m.s("start_date").is_empty() { "9999".to_string() } else { m.s("start_date").to_string() };
    out.sort_by_key(|m| (when(m), m.i("id")));
    out
}

fn order_words(all: &[Value]) -> String {
    let seasons = all.iter().filter(|m| matches!(m.s("format"), "TV" | "ONA" | "TV_SHORT")).count();
    let films = all.iter().filter(|m| m.s("format") == "MOVIE").count();
    let lines: Vec<String> = all
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let from = day_words(m.s("start_date"), m.b("start_exact"), m.b("start_month"));
            let state = if m.s("status") == "NOT_YET_RELEASED" { ", not out yet" } else { "" };
            format!("{}. {} ({}{}{state})", i + 1, m.s("title"), kind_of(m), if from.is_empty() { String::new() } else { format!(", from {from}") })
        })
        .collect();
    let count = [(seasons, "series entry", "series entries"), (films, "film", "films")].iter().filter(|x| x.0 > 0).map(|x| fmt::plural_of(x.0, x.1, x.2)).collect::<Vec<_>>().join(" and ");
    format!("The whole story in the order it came out, which is the order to watch it in ({count}; AniList lists each part of a season by itself):\n{}", lines.join("\n"))
}

/// The episodes' names, no further than your next one.
fn episode_words(m: &Value) -> String {
    let (status, w, _) = watch_of(m);
    let all: Vec<(i64, String)> = m.list("streaming").iter().filter_map(|e| Some((e.i("number")?, shape::ep_subtitle(e.s("title"), e.i("number")?)))).filter(|e| !e.1.is_empty()).collect();
    if all.is_empty() {
        return "AniList has no names for its episodes.".into();
    }
    let to = if status == "COMPLETED" { i64::MAX } else { w.watched + 1 };
    let mut some: Vec<&(i64, String)> = all.iter().filter(|e| e.0 <= to).collect();
    some.sort();
    some.dedup_by_key(|e| e.0);
    let kept = all.len() > some.len();
    format!(
        "Episodes: {}.{}",
        some.iter().rev().take(40).rev().map(|(n, t)| format!("{n} \"{t}\"")).collect::<Vec<_>>().join(", "),
        if kept { " The later ones' names aren't told: the user hasn't come to them." } else { "" }
    )
}

/// A title with what was asked of it, on a thread of its own.
fn more_of(m: &Value, want: About) -> (Vec<String>, Vec<Value>) {
    let id = m.i("id").unwrap_or(0);
    let (mut text, mut within) = (Vec::new(), Vec::new());
    if want.order {
        within = chain(m);
        text.push(if within.len() > 1 { order_words(&within) } else { "It has no sequel and no prequel on AniList.".into() });
    }
    if want.crew
        && let Ok(all) = api().get(&format!("/anime/crew/{id}"))
    {
        // who made it, without the hundreds who drew it
        let mut out: Vec<(String, Vec<String>)> = Vec::new();
        for s in all.list("staff") {
            let role = role_of(s.s("role"));
            if ["Animation", "Animator", "Assistant", "Assistance", "Background", "In-Between", "Storyboard", "Episode", "Design Works", "Finishing", "Photography"].iter().any(|x| role.contains(x)) {
                continue;
            }
            match out.iter_mut().find(|o| o.0 == role) {
                Some(o) if o.1.len() < 4 && !o.1.iter().any(|n| n == s.s("name")) => o.1.push(s.s("name").into()),
                Some(_) => {}
                None => out.push((role.into(), vec![s.s("name").into()])),
            }
        }
        text.push(format!("Who made it: {}.", out.iter().take(24).map(|(r, n)| format!("{r}: {}", n.join(", "))).collect::<Vec<_>>().join("; ")));
    }
    if want.talk
        && let Ok(all) = api().get(&format!("/anime/threads?media_id={id}&sort=replies"))
    {
        let lines: Vec<String> = all.list("items").iter().filter(|t| !t.b("spoiler")).take(8).map(|t| format!("\"{}\" ({} replies): {}", t.s("title"), t.i("replies").unwrap_or(0), ask::short(&unspoiled(t.s("snippet")), 140))).collect();
        text.push(if lines.is_empty() { "AniList has no discussions of it without spoilers.".into() } else { format!("Discussions on AniList (what other people wrote; ones with spoilers left out):\n{}", lines.join("\n")) });
    }
    (text, within)
}

fn read_title(id: i64, want: About, done: Done<Whole>) {
    title_of(id, move |r| {
        let m = match r {
            Ok(m) => m,
            Err(e) => return done(Err(e)),
        };
        let finish = move |m: Value, more: Vec<String>, chain: Vec<Value>| {
            let (shelf, stands, _) = stands(&m, true);
            let you = [shelf, stands].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            let mut text = sheet(&m, &you, want);
            if want.episodes {
                text = format!("{text}\n{}", episode_words(&m));
            }
            // what was asked stands first
            if !more.is_empty() {
                text = format!("{}\n\n{text}", more.join("\n"));
            }
            let near: Vec<Value> = if chain.len() > 1 {
                chain
            } else if want.alike {
                m.list("recommendations").iter().map(|r| r.at("media").clone()).filter(is_anime).take(6).collect()
            } else {
                related(&m).into_iter().filter(|(r, _)| matches!(r.as_str(), "SEQUEL" | "PREQUEL")).map(|x| x.1).collect()
            };
            keep_known(&near);
            let within = near.iter().filter(|x| x.i("id") != Some(id)).take(12).map(|x| result(x, "")).collect();
            done(Ok(Whole { text, within }));
        };
        if !(want.order || want.crew || want.talk) {
            return finish(m, Vec::new(), Vec::new());
        }
        pool::interactive(
            move || {
                let (text, within) = more_of(&m, want);
                (m, text, within)
            },
            move |(m, text, within)| finish(m, text, within),
        );
    });
}

/// Works with how somebody had a part in them, the best known first, each once.
fn works_of(v: &Value) -> Vec<(Value, String)> {
    let mut out: Vec<(Value, Vec<String>)> = Vec::new();
    let mut add = |m: &Value, how: String| {
        if !is_anime(m) || m.i("id").is_none() {
            return;
        }
        match out.iter_mut().find(|o| o.0.i("id") == m.i("id")) {
            Some(o) if !how.is_empty() && !o.1.contains(&how) => o.1.push(how),
            Some(_) => {}
            None => out.push((m.clone(), if how.is_empty() { Vec::new() } else { vec![how] })),
        }
    };
    for c in v.list("credits") {
        for r in c.list("roles").iter().filter_map(Value::as_str) {
            add(c.at("media"), r.to_string());
        }
    }
    for r in v.list("roles") {
        for c in r.list("characters") {
            add(r.at("media"), format!("voice of {}", c.s("name")));
        }
    }
    for r in v.list("appearances") {
        add(r.at("media"), String::new());
    }
    out.sort_by_key(|(m, _)| std::cmp::Reverse(m.i("popularity").unwrap_or(0)));
    out.into_iter().map(|(m, h)| (m, h.into_iter().take(3).collect::<Vec<_>>().join(", "))).collect()
}

/// Somebody's page, a character's or a studio's.
fn read_other(kind: &str, id: i64, done: Done<Whole>) {
    let path = match kind {
        "studio" => format!("/anime/studio/{id}?sort=popular&main=1"),
        "character" => format!("/anime/character/{id}"),
        _ => format!("/anime/staff/{id}"),
    };
    let kind = kind.to_string();
    pool::interactive(
        move || api().get(&path),
        move |r: Result<Value, String>| {
            let v = match r {
                Ok(v) => v,
                Err(e) => return done(Err(e)),
            };
            let works: Vec<(Value, String)> = if kind == "studio" { v.list("items").iter().map(|m| (m.clone(), String::new())).collect() } else { works_of(&v) };
            keep_known(&works.iter().map(|w| w.0.clone()).collect::<Vec<_>>());
            let line = |(m, how): &(Value, String)| format!("{} ({}{})", m.s("title"), kind_of(m), if how.is_empty() { String::new() } else { format!("; {how}") });
            let mut out = Vec::new();
            if kind == "studio" {
                let s = v.at("studio");
                out.push(format!("{}, {}. {} anime on AniList.", s.s("name"), if s.b("animation") { "an animation studio" } else { "a producer" }, s.i("total").unwrap_or(works.len() as i64)));
            } else {
                let native = v.s("native");
                out.push(format!("{}{}", v.s("name"), if native.is_empty() { String::new() } else { format!(" ({native})") }));
            }
            if kind == "character" {
                let mut voices: Vec<String> = Vec::new();
                for a in v.list("appearances") {
                    for l in ["Japanese", "English"] {
                        if let Some(n) = voice(a, l).map(|n| format!("{n} ({l})")).filter(|n| !voices.contains(n)) {
                            voices.push(n);
                        }
                    }
                }
                if !voices.is_empty() {
                    out.push(format!("Voiced by: {}.", voices.into_iter().take(6).collect::<Vec<_>>().join(", ")));
                }
                if let Some(a) = v["age"].as_str().filter(|a| !a.is_empty()) {
                    out.push(format!("Age: {a}."));
                }
            }
            if kind == "person" {
                let jobs = v.list("occupations").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
                for (what, text) in [("Known as", jobs), ("Born", people::birth_words(v.at("birth"))), ("Died", people::birth_words(v.at("death"))), ("From", v.s("home_town").to_string())] {
                    if !text.is_empty() {
                        out.push(format!("{what}: {text}."));
                    }
                }
            }
            if !works.is_empty() {
                out.push(format!("{}: {}.", if kind == "character" { "Appears in" } else { "Best known anime, the most popular first" }, works.iter().take(16).map(line).collect::<Vec<_>>().join("; ")));
            }
            let story = unspoiled(v.s("description"));
            if !story.is_empty() {
                out.push(format!("About: {}", ask::short(&story, 700)));
            }
            let within = works.iter().take(6).map(|(m, how)| result(m, how)).collect();
            done(Ok(Whole { text: out.join("\n"), within }));
        },
    );
}

// ── asking AniList ──────────────────────────────────────────────────────────

/// AniList's words for kinds of story, asked for once.
fn vocabulary() -> &'static Vocabulary {
    static ALL: OnceLock<Vocabulary> = OnceLock::new();
    static NONE: Vocabulary = Vocabulary { genres: Vec::new(), tags: Vec::new() };
    if let Some(v) = ALL.get() {
        return v;
    }
    match api().get("/anime/genres") {
        Ok(v) => {
            let names = |k: &str| v.list(k).iter().filter_map(|x| x.as_str().map(str::to_string).or_else(|| Some(x.s("name").to_string()))).filter(|n| !n.is_empty()).collect();
            ALL.get_or_init(|| Vocabulary { genres: names("genres"), tags: names("tags") })
        }
        Err(_) => &NONE,
    }
}

/// Something AniList has, before it's shown: what's known of your list is on the
/// interface's thread.
enum Thing {
    Title(Value, String),
    Other(Found),
}

fn thing(t: Thing) -> Found {
    match t {
        Thing::Title(m, more) => result(&m, &more),
        Thing::Other(f) => f,
    }
}

/// How surely a title is what a name means, by any of its names (`ask::called`).
fn called(m: &Value, name: &str) -> f32 {
    let all: Vec<&str> = [m.s("title"), m.s("title_romaji"), m.s("title_native")].into_iter().chain(m.list("synonyms").iter().filter_map(Value::as_str)).filter(|t| !t.is_empty()).collect();
    all.iter().map(|t| ask::called(t, name)).fold(0.5, f32::max)
}

/// All that goes by a name, the likeliest first. "the character Frieren" is asked
/// for by its kind.
fn go_by(words: &str) -> Result<Vec<(f32, Thing)>, String> {
    let all = go_by_all(words)?;
    // "Attack on Titan watch order": the name, and what's asked of it
    if all.first().is_none_or(|(sure, _)| *sure < 1.4) {
        // the first that something is called, else the one that comes nearest
        let mut best: Vec<(f32, Thing)> = Vec::new();
        for name in ask::only_names(words).into_iter().take(3) {
            let named = go_by_all(&name)?;
            let sure = named.first().map_or(0.0, |x| x.0);
            if sure >= 1.4 && sure > best.first().map_or(0.0, |x| x.0) {
                best = named;
            }
            if sure >= 3.0 {
                break;
            }
        }
        if !best.is_empty() {
            return Ok(best);
        }
    }
    Ok(all)
}

fn go_by_all(words: &str) -> Result<Vec<(f32, Thing)>, String> {
    let mut w = Wish::of(words);
    let mut only = None;
    for (say, kind) in [("character", "character"), ("voice actor", "person"), ("voice actress", "person"), ("actor", "person"), ("director", "person"), ("composer", "person"), ("person", "person"), ("staff", "person"), ("animation studio", "studio"), ("studio", "studio"), ("anime series", "title"), ("anime", "title")] {
        // "Studio Ghibli" is called that
        if w.take(say) && only.is_none() {
            only = Some(kind);
        }
    }
    let name = w.name();
    let name = if name.is_empty() { words.trim().to_string() } else { name };
    let v = api().get(&format!("/anime/find{}", query(&[("q", &name)])))?;
    let mut out: Vec<(f32, Thing)> = Vec::new();
    for (i, m) in v.list("titles").iter().enumerate() {
        let sure = called(m, &name);
        out.push((sure - i as f32 * 0.01 + if only == Some("title") && sure >= 1.4 { 5.0 } else { 0.0 }, Thing::Title(m.clone(), String::new())));
    }
    for (key, kind, list) in [("character", "character", "characters"), ("person", "person in anime", "staff"), ("studio", "studio", "studios")] {
        for (i, p) in v.list(list).iter().enumerate() {
            let aliases = p.list("aliases").iter().filter_map(Value::as_str);
            let all: Vec<&str> = [p.s("name"), p.s("native")].into_iter().chain(aliases).filter(|n| !n.is_empty()).collect();
            let turned = |n: &str| n.split_whitespace().rev().collect::<Vec<_>>().join(" ");
            let score = if all.iter().any(|n| ask::same(n, &name) || ask::same(&turned(n), &name) || ask::same(n, words)) {
                3.0
            } else if all.iter().any(|n| ask::named(&name, n)) {
                1.5
            } else {
                0.2
            };
            let from = match key {
                "character" => format!("character in {}", p.at("from").s("title")),
                "person" => p.list("occupations").iter().filter_map(Value::as_str).next().unwrap_or(kind).to_string(),
                _ => if p.b("isAnimationStudio") { "animation studio".into() } else { "producer".to_string() },
            };
            let f = Found { id: format!("{key}:{}", p.i("id").unwrap_or(0)), title: p.s("name").into(), from, ..Default::default() };
            out.push((score - i as f32 * 0.01 + if only == Some(key) && score >= 1.4 { 5.0 } else { 0.0 }, Thing::Other(f)));
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    // when some go by the name, what only came up with them is left out
    let best = out.first().map_or(0.0, |x| x.0);
    out.retain(|(s, _)| best < 1.5 || *s >= 1.4);
    Ok(out)
}

fn titles_of(v: &Value, wants: &Wants, most: usize) -> Vec<Thing> {
    v.list("items").iter().filter(|m| is_anime(m) || wants.formats.iter().any(|f| f == m.s("format"))).take(most).map(|m| Thing::Title(m.clone(), String::new())).collect()
}

fn discover(wants: &Wants) -> Result<Vec<Thing>, String> {
    let asked = wants.asked();
    let pairs: Vec<(&str, &str)> = asked.iter().map(|(k, v)| (*k, v.as_str())).collect();
    Ok(titles_of(&api().get(&format!("/anime/discover{}", query(&pairs)))?, wants, 8))
}

/// What somebody made, or a studio did.
fn works(who: &Found, wants: &Wants) -> Result<(String, Vec<Thing>), String> {
    let (kind, id) = parts(&who.id)?;
    let sort = if wants.sort.is_empty() { "popular" } else { &wants.sort };
    let mut all: Vec<(Value, String)> = if kind == "studio" {
        api().get(&format!("/anime/studio/{id}?sort={sort}&main=1"))?.list("items").iter().map(|m| (m.clone(), String::new())).collect()
    } else {
        works_of(&api().get(&format!("/anime/{}/{id}", if kind == "character" { "character" } else { "staff" }))?)
    };
    all.retain(|(m, _)| wants.takes(year_of(m), m.s("format")) && wants.genres.iter().all(|g| m.list("genres").iter().any(|x| x.as_str() == Some(g))));
    match sort {
        "score" => all.sort_by_key(|x| std::cmp::Reverse(x.0.i("score").unwrap_or(0))),
        "newest" => all.sort_by_key(|x| std::cmp::Reverse(x.0.s("start_date").to_string())),
        "oldest" => all.sort_by_key(|x| x.0.s("start_date").to_string()),
        _ => {}
    }
    let of = Wants { missed: String::new(), genres: wants.genres.clone(), formats: wants.formats.clone(), years: wants.years, sort: wants.sort.clone(), ..Default::default() };
    Ok((format!("Anime of {} ({}) on AniList: {}.", who.title, who.from, of.said()), all.into_iter().take(10).map(|(m, how)| Thing::Title(m, how)).collect()))
}

/// The one a name means among those who aren't titles.
fn who(name: &str) -> Result<Option<Found>, String> {
    Ok(go_by(name)?.into_iter().find_map(|(score, t)| if let (true, Thing::Other(f)) = (score >= 1.4, t) { Some(f) } else { None }))
}

fn search(words: &str) -> Result<(String, Vec<Thing>), String> {
    let nothing = |what: String| Ok((what, Vec::new()));
    match wanted::plan(words, vocabulary(), Local::now()) {
        Plan::Titles(w) => Ok((format!("On AniList, {}:", w.said()), discover(&w)?)),
        Plan::Like(name) => {
            let Some(m) = go_by(&name)?.into_iter().find_map(|(_, t)| if let Thing::Title(m, _) = t { Some(m) } else { None }) else { return nothing(format!("AniList has no anime called \"{name}\".")) };
            let full = api().get(&format!("/anime/media/{}", m.i("id").unwrap_or(0)))?;
            let all = full.list("recommendations").iter().map(|r| r.at("media")).filter(|m| is_anime(m)).take(8).map(|m| Thing::Title(m.clone(), String::new())).collect();
            Ok((format!("What people on AniList recommend to those who liked {}, the most recommended first:", full.s("title")), all))
        }
        Plan::By(name, w) => match who(&name)? {
            Some(f) => works(&f, &w),
            None => nothing(format!("AniList knows nobody and no studio called \"{name}\".")),
        },
        Plan::Airing(from, to, said) => {
            let v = api().get(&format!("/anime/schedule?start={from}&end={to}"))?;
            let mut all: Vec<Value> = v.list("items").iter().filter(|a| is_anime(a.at("media"))).cloned().collect();
            let count = all.len();
            let mine = |a: &Value| a.at("media").at("list_entry").s("status") == "CURRENT";
            all.sort_by_key(|a| (!mine(a), std::cmp::Reverse(a.at("media").i("popularity").unwrap_or(0))));
            all.truncate(10);
            all.sort_by_key(|a| a.i("airing_at"));
            let things: Vec<Thing> = all
                .iter()
                .map(|a| {
                    let at = a.i("airing_at").unwrap_or(0);
                    Thing::Title(a.at("media").clone(), format!("episode {} airs {} at {}", a.i("episode").unwrap_or(0), fmt::day_ahead(at), fmt::clock_at(at)))
                })
                .collect();
            Ok((format!("{count} episodes air {said}. {}", if count > things.len() { "The best known of them, and the ones the user is watching:" } else { "All of them:" }), things))
        }
        Plan::Name(name, wants) => {
            let all = go_by(&name)?;
            let hit = all.first().is_some_and(|(score, _)| *score >= 1.4);
            let first = all.first().and_then(|(_, t)| if let Thing::Other(f) = t { Some(f.clone()) } else { None });
            let all: Vec<Thing> = all.into_iter().map(|x| x.1).collect();
            match (hit, first, wants) {
                // "MAPPA's best": their works
                (true, Some(f), Some(w)) => works(&f, &w),
                (true, ..) => Ok((String::new(), all)),
                // no such name: what was understood of it, and what wasn't
                (false, _, Some(w)) => {
                    let rest = Wish::of(&w.missed);
                    if let Some(f) = who(&rest.rest()).ok().flatten() {
                        return works(&f, &w);
                    }
                    Ok((format!("AniList can't be asked for \"{}\", so that isn't considered. On AniList, {}:", w.missed, w.said()), discover(&w)?))
                }
                _ => Ok((if all.is_empty() { String::new() } else { format!("Nothing on AniList is called exactly \"{name}\". The nearest:") }, all)),
            }
        }
    }
}

// ── pages ───────────────────────────────────────────────────────────────────

fn shelf_page(status: &'static str) {
    with(|d| {
        d.shelf = status.into();
        d.list_filter.clear();
        d.list_genres.clear();
    });
    a().set_list_filter("".into());
    remember_view();
    nav::go("anime-list");
    build_list();
}

fn season_page(words: &str) {
    let now = Local::now();
    if let Plan::Titles(w) = wanted::plan(&format!("{words} anime"), &Vocabulary::default(), now)
        && let (false, Some((y, _))) = (w.season.is_empty(), w.years)
    {
        with(|d| {
            d.season = (w.season.clone(), y);
            d.season_items.clear();
            d.season_left.clear();
        });
    }
    if nav::current() == "anime-season" {
        load_season();
    } else {
        nav::go("anime-season");
    }
}

fn browse_page(words: &str) {
    let words = words.to_string();
    if words.trim().is_empty() {
        return nav::go("anime-browse");
    }
    pool::interactive(
        move || (wanted::plan(&words, vocabulary(), Local::now()), words),
        |(plan, words)| match plan {
            Plan::Titles(w) => browse::wanted(&w),
            Plan::Name(n, _) => browse::find("titles", &n),
            _ => browse::find("titles", &words),
        },
    );
}

fn social_page(view: &'static str) {
    nav::go("anime-social");
    social::go(view);
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their anime list (watching, planned, finished, paused, dropped; how far they are, their scores), when episodes air, and everything about any anime: story, characters and voices, who made it, seasons and watch order, scores, where it streams"
    }
    fn trouble(&self) -> Option<String> {
        (!connected()).then(|| "AniList isn't linked (Settings → Anime), so they have no list; look_up still works.".into())
    }
    fn at_once(&self) -> bool {
        true
    }
    fn also(&self) -> &'static str {
        "anime, animes, anilist, episode, season"
    }
    fn names(&self) -> Vec<String> {
        listed().iter().flat_map(|m| [m.s("title").to_string(), m.s("title_romaji").to_string()]).filter(|n| !n.is_empty()).collect()
    }
    fn lists(&self) -> &'static [List] {
        const LISTS: [List; 7] = [
            // people say it of both
            List { key: "WATCH", name: "the anime on their list that they watch now or plan to", also: "watch list, watchlist, my list, list, anime list, anilist list" },
            List { key: "CURRENT", name: "the anime they're watching now, the last one seen first", also: "watching list, watching, watching now, currently watching, been watching, currently, started, in progress" },
            List { key: "PLANNING", name: "the anime they plan to watch", also: "planning list, planning, planned, plan to watch, planning to watch, want to watch, to watch, plan" },
            List { key: "COMPLETED", name: "the anime they finished, the last one first", also: "completed list, completed, finished, watched, have watched, seen" },
            List { key: "PAUSED", name: "the anime they paused", also: "paused list, paused, on hold, stalled" },
            List { key: "DROPPED", name: "the anime they dropped, the last one first", also: "dropped list, dropped, drop, gave up, given up, abandoned" },
            List { key: "REPEATING", name: "the anime they're watching again", also: "rewatching, repeating" },
        ];
        &LISTS
    }
    fn list(&self, key: &str, most: usize, done: Done<Whole>) {
        if let Some(t) = self.trouble() {
            return done(Err(t));
        }
        let name = self.lists().iter().find(|l| l.key == key).map_or("", |l| l.name);
        let rank = |s: &str| if key == "WATCH" { ["CURRENT", "REPEATING", "PLANNING"].iter().position(|k| *k == s) } else { (s == key).then_some(0) };
        let mut all: Vec<(usize, i64, Found)> = with(|d| d.entries.iter().map(|e| (e.i("updated_at").unwrap_or(0), e.at("media").clone())).collect::<Vec<_>>())
            .iter()
            .filter_map(|(at, m)| rank(&watch_of(m).0).map(|r| (r, -at, found(m, &[], 1.0))))
            .collect();
        all.sort_by_key(|x| (x.0, x.1));
        let of = |r: usize| all.iter().filter(|x| x.0 == r).count();
        let more = if key == "WATCH" { format!(" They're watching {} now and plan to watch {}: the note after each says which.", of(0) + of(1), of(2)) } else { String::new() };
        let mut w = Whole::list(name, all.into_iter().map(|x| x.2).collect(), most);
        w.text.push_str(&more);
        done(Ok(w));
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        let all = listed();
        let shelf = shelf_named(&ask.words);
        let hits = all
            .iter()
            .map(|m| {
                let score = match shelf {
                    Some(s) => f32::from(watch_of(m).0 == s),
                    None => fit(&ask.words, &format!("{} {}", m.s("title"), m.s("title_romaji")), &names(m), ""),
                };
                (score, m)
            })
            .filter(|(s, _)| *s > 0.0)
            .map(|(s, m)| found(m, &ask.words, s))
            .collect();
        // a shelf is told whole, as far as that goes
        let most = if shelf.is_some() { ask.most.max(12) } else { ask.most };
        done(Ok(ranked(hits, &Ask { most, ..ask })));
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // what's out and not seen, then what airs soon
        let now = fmt::now();
        let mut all: Vec<(bool, i64, Found)> = listed()
            .iter()
            .filter_map(|m| {
                let (status, w, _) = watch_of(m);
                let soon = w.airing_at > now && w.airing_at < now + 7 * 86400;
                (matches!(status.as_str(), "CURRENT" | "REPEATING") && (w.left > 0 || soon)).then(|| (w.left == 0, if w.airing_at > 0 { w.airing_at } else { i64::MAX }, found(m, &[], 1.0)))
            })
            .collect();
        all.sort_by_key(|x| (x.0, x.1));
        done(Ok(all.into_iter().take(ask.most).map(|(_, _, f)| f).collect()));
    }
    fn read(&self, id: &str, what: &str, done: Done<Whole>) {
        match parts(id) {
            Ok(("title", id)) => read_title(id, about(what), done),
            Ok((kind, id)) => read_other(kind, id, done),
            Err(e) => done(Err(e)),
        }
    }
    fn open(&self, id: &str, part: &str) -> Result<(), String> {
        let (kind, id) = parts(id)?;
        nav::go(&format!("{kind}:{id}"));
        if kind == "title" {
            let want = about(part);
            let section = if want.talk { "community" } else if want.order { "seasons" } else { "episodes" };
            title::go(section);
        }
        Ok(())
    }
    /// An episode of it, or the next one.
    fn play(&self, id: &str, which: Option<i64>, done: Done<String>) {
        let ("title", id) = parts(id).unwrap_or(("", 0)) else { return done(Err("Only a title can be played.".into())) };
        title_of(id, move |r| {
            let m = match r {
                Ok(m) => m,
                Err(e) => return done(Err(e)),
            };
            let (status, w, _) = watch_of(&m);
            let name = m.s("title").to_string();
            // finished: from the beginning again
            let n = which.map(|n| if n == 0 { w.aired } else { n }).unwrap_or(if w.next_n > 0 { w.next_n } else if status == "COMPLETED" { 1 } else { 0 });
            if n <= 0 || w.aired > 0 && n > w.aired {
                nav::go(&format!("title:{id}"));
                return done(Err(match (which, w.airing_at > 0, w.aired) {
                    (Some(n), false, all) if all > 0 => format!("{name} has only {all} episodes, there is no episode {n}. Its page is on the screen."),
                    (_, true, _) => format!("Episode {} of {name} isn't out yet: it airs {} at {}. Its page is on the screen.", w.airing_ep, fmt::day_ahead(w.airing_at), fmt::clock_at(w.airing_at)),
                    _ => format!("{name} has no episode to play yet. Its page is on the screen."),
                }));
            }
            with_episodes(id, move |_| {
                done(match item_for(id, n) {
                    Some(item) => {
                        crate::player::play(item, None);
                        Ok(if m.s("format") == "MOVIE" { format!("{name} is playing.") } else { format!("Episode {n} of {name} is playing.") })
                    }
                    None => {
                        nav::go(&format!("title:{id}"));
                        Err(format!("No source here has episode {n} of {name} right now, so it isn't playing. Its page is on the screen."))
                    }
                });
            });
        });
    }
    fn pages(&self) -> Vec<Page> {
        let mut all = vec![
            Page::at("Anime", "home, start", "anime"),
            Page::at("This week's episodes", "schedule, airing schedule, calendar, airing this week, week", "anime-week"),
            Page::with("Anime season", "seasons, seasonal, season chart, winter, spring, summer, autumn, fall, this season, next season, last season", "the season and the year", |all, _| season_page(all)).of_time(),
            Page::at("Their anime list", "anilist, list, anime list", "anime-list"),
            Page::with("Browse anime", "browse, search, find, discover", "a name, or genres, years and the like", |_, rest| browse_page(rest)),
            Page::done("Anime community", "social, activity, feed", || social_page("everyone")),
            Page::done("Anime forum", "forum, threads, discussions", || social_page("forum")),
            Page::done("AniList inbox", "inbox, notifications", || social_page("inbox")),
        ];
        for (key, _, also) in SHELF_WORDS {
            let name = shape::shelf_name(key);
            all.push(Page::done(&format!("Anime list: {name}"), also, move || shelf_page(key)));
        }
        if connected() {
            all.push(Page::at("Their AniList profile", "profile", "user:"));
        }
        all
    }
    fn keep(&self, id: &str) -> Option<Value> {
        media_of(id.parse().ok()?).map(|m| shape::title_item(&m))
    }
    fn afar(&self, id: &str) -> Option<Value> {
        let (kind, n) = parts(id).ok()?;
        if kind != "title" {
            return Some(json!({ "route": format!("{kind}:{n}") }));
        }
        self.keep(&n.to_string()).or_else(|| Some(json!({ "id": format!("anime:{n}"), "platform": "anime", "extra": { "anilist_id": n } })))
    }
    fn site(&self) -> Option<&'static str> {
        Some("AniList")
    }
    fn facts(&self) -> &'static str {
        "episodes, episode, seasons, second season, third season, voices, voiced, aired, airing, manga author, opening song"
    }
    fn asks(&self) -> &'static str {
        "best romance of 2023, like Mushishi, by studio MAPPA, airing tomorrow"
    }
    fn look_up(&self, words: &str, done: Done<Whole>) {
        let words = words.to_string();
        pool::interactive(
            move || search(&words),
            move |r: Result<(String, Vec<Thing>), String>| {
                done(r.map(|(text, all)| {
                    keep_known(&all.iter().filter_map(|t| if let Thing::Title(m, _) = t { Some(m.clone()) } else { None }).collect::<Vec<_>>());
                    Whole { text, within: all.into_iter().take(10).map(thing).collect() }
                }))
            },
        );
    }
    fn by_name(&self, name: &str, done: Done<Vec<Found>>) {
        let name = name.to_string();
        pool::interactive(
            move || go_by(&name),
            move |r: Result<Vec<(f32, Thing)>, String>| {
                done(r.map(|all| {
                    keep_known(&all.iter().filter_map(|(_, t)| if let Thing::Title(m, _) = t { Some(m.clone()) } else { None }).collect::<Vec<_>>());
                    all.into_iter().take(6).map(|(score, t)| Found { score, ..thing(t) }).collect()
                }))
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Value {
        json!({
            "id": 7, "type": "ANIME", "title": "The Lamp", "title_romaji": "Akari", "title_native": "灯り", "format": "TV", "status": "FINISHED", "episodes": 12, "duration": 24,
            "start_date": "2023-01-07", "end_date": "2023-03-25", "start_exact": true, "start_month": true, "season": "WINTER", "year": 2023, "start_year": 2023,
            "genres": ["Drama"], "studios": ["Studio Mori"], "source": "MANGA", "score": 81, "popularity": 52000,
            "description": "A lamp maker leaves home. ~!She was the lamp.!~ (Source: X)<br>She comes back.",
            "staff": [{"name": "Rin Abe", "role": "Director"}, {"name": "Jun Oda", "role": "Music"}, {"name": "Ko Ito", "role": "Key Animation (ep 2)"}],
            "rankings": [{"rank": 40, "type": "RATED", "allTime": true}, {"rank": 3, "type": "RATED", "allTime": false, "season": "WINTER", "year": 2023}, {"rank": 5, "type": "POPULAR", "allTime": false, "year": 2023}],
            "characters": [{"name": "Aki", "role": "MAIN", "voices": [{"name": "Mio Sato", "language": "Japanese"}, {"name": "Ann Lee", "language": "English"}]}],
            "relations": [
                {"relation": "ADAPTATION", "media": {"id": 1, "type": "MANGA", "format": "MANGA", "title": "Akari"}},
                {"relation": "SEQUEL", "media": {"id": 8, "type": "ANIME", "format": "TV", "title": "The Lamp 2", "year": 2025, "episodes": 10, "start_date": "2025-04-01"}}
            ],
            "streams": [{"site": "Crunchyroll"}]
        })
    }

    #[test]
    fn a_title_is_told_in_sentences() {
        let t = sheet(&m(), "finished, watched 12 of 12 episodes", About::default());
        for part in [
            "The Lamp (also Akari, 灯り)",
            "TV series, 12 episodes of 24 minutes. Finished; it aired from 7 January 2023 to 25 March 2023 (Winter 2023 season).",
            "The user's list: finished",
            "Directed by Rin Abe.",
            "Music by Jun Oda.",
            "Aki (main character; Japanese voice Mio Sato, English voice Ann Lee)",
            "The Lamp 2 (TV, 10 episodes, 2025, comes after it)",
            "81%, on 52,000 lists; number 40 best rated of all time, number 5 most popular of 2023",
            "Streams on: Crunchyroll.",
        ] {
            assert!(t.contains(part), "no {part:?} in\n{t}");
        }
        // what the story keeps, and who drew one episode
        assert!(!t.contains("She was the lamp") && !t.contains("Ko Ito") && !t.contains("Source: X"));
        assert!(sheet(&m(), "", About::default()).contains("It isn't on the user's list."));
    }

    #[test]
    fn what_was_asked_is_known_from_the_words() {
        assert!(about("Who voices Frieren in the Japanese version?").cast);
        assert!(about("How many seasons does it have?").order);
        assert!(about("who composed the music").crew);
        assert!(about("what is episode 3 called").episodes);
        assert!(about("discussion").talk && about("something similar").alike);
        assert_eq!(about("What is it about?"), About::default());
    }

    #[test]
    fn a_shelf_goes_by_many_names() {
        let is = |t: &str| shelf_named(&ask::terms(t));
        assert_eq!(is("dropped anime"), Some("DROPPED"));
        assert_eq!(is("planning to watch"), Some("PLANNING"));
        assert_eq!(is("anime watchlist"), Some("PLANNING"));
        assert_eq!(is("Frieren"), None);
        assert_eq!(is("watching Monster"), None);
    }

    #[test]
    fn a_name_finds_its_title() {
        let t = |a: &str, syn: &[&str]| json!({ "title": a, "synonyms": syn });
        assert!(called(&t("Frieren: Beyond Journey's End", &[]), "Frieren") > 3.0);
        assert_eq!(called(&t("Attack on Titan", &["AoT"]), "aot"), 4.0);
        assert_eq!(called(&t("Attack on Titan Season 2", &[]), "attack on titan"), 2.3);
        assert!(called(&t("Detective Conan", &[]), "MAPPA") < 1.0);
    }
}

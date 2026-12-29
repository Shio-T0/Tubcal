//! What Films can tell somebody who asks: your watchlist, what you've seen and
//! what you thought of it; all Wikipedia and Wikidata know of a film, of somebody
//! in film or of a series; and the films there are of a kind, a time or a person.
//! It opens them, and plays the ones that can be played here.

use super::*;
use shape::Details;
use wiki::{DAY, WEEK};
use tubcal_core::ask::{self, Ask, Done, Found, List, Page, Source, Whole, Wish, fit, ranked, short};

pub struct Knows;

/// How a film stands with you: "on your watchlist, you gave it 8/10".
fn stands(d: &store::Data, id: i64) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = d.places.get(&id).filter(|p| p.dur > 60.0) {
        out.push(format!("stopped with {} left", fmt::span((p.dur - p.pos).max(0.0))));
    }
    if d.watchlist.iter().any(|m| m.id == id) {
        out.push("on your watchlist".into());
    }
    if let Some(at) = d.watched.get(&id).and_then(|w| w.iter().max()) {
        out.push(format!("watched {}", fmt::date(*at)));
    }
    if let Some(m) = d.ratings.iter().find(|m| m.id == id) {
        out.push(format!("you gave it {}/10", m.value));
    }
    if d.favourites.iter().any(|m| m.id == id) {
        out.push("a favourite".into());
    }
    out
}

/// When you last did something about it.
fn touched(d: &store::Data, id: i64) -> i64 {
    let marks = d.watchlist.iter().chain(&d.ratings).chain(&d.favourites).filter(|m| m.id == id).map(|m| m.at);
    marks.chain(d.places.get(&id).map(|p| p.at)).chain(d.watched.get(&id).into_iter().flatten().copied()).max().unwrap_or(0)
}

fn mine(d: &store::Data) -> Vec<i64> {
    let mut ids: Vec<i64> = d.places.keys().chain(d.watched.keys()).copied().chain(d.watchlist.iter().chain(&d.ratings).chain(&d.favourites).map(|m| m.id)).collect();
    ids.extend(d.files.iter().map(|f| f.id).filter(|id| *id != 0));
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn found(d: &store::Data, id: i64, words: &[String]) -> Option<Found> {
    let b = d.briefs.get(&id)?;
    let stands = stands(d, id);
    let about = format!("{} {} {}", b.genres.join(" "), stands.join(" "), b.year);
    Some(Found {
        id: id.to_string(),
        title: if b.year.is_empty() { b.title.clone() } else { format!("{} ({})", b.title, b.year) },
        from: b.director.clone(),
        at: touched(d, id),
        words: [b.genres.join(", "), if b.runtime > 0 { fmt::span(b.runtime as f64 * 60.0) } else { String::new() }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        note: stands.join(", "),
        score: fit(words, &b.title, &b.director, &about),
    })
}

/// What an id is of: "163038" a film, "person:41148", "series:1".
fn parts(id: &str) -> Result<(&str, i64), String> {
    let (kind, n) = id.split_once(':').unwrap_or(("film", id));
    n.parse().map(|n| (kind, n)).map_err(|_| "That isn't a film.".to_string())
}

fn with_year(title: &str, year: &str) -> String {
    if year.is_empty() { title.to_string() } else { format!("{title} ({year})") }
}

/// A film from a list, and how somebody had a part in it.
struct One(F, String);

/// On the interface's thread: what's known of your lists is there.
fn told(all: Vec<One>) -> Vec<Found> {
    remember_films(&all.iter().map(|o| o.0.clone()).collect::<Vec<_>>());
    all.into_iter()
        .map(|One(f, more)| {
            let stands = store::read(|d| stands(d, f.id)).join(", ");
            Found {
                id: f.id.to_string(),
                title: with_year(&f.title, &f.year),
                from: f.maker.clone(),
                words: [more, short(&f.overview, 200)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". "),
                note: short(&stands, 80),
                ..Default::default()
            }
        })
        .collect()
}

// ── one film ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct About {
    plot: bool,
    liked: bool,
    cast: bool,
    series: bool,
    alike: bool,
    making: bool,
    won: bool,
}

/// "11 Academy Awards (Best Picture, Best Director, …); Golden Globe Award (…)": a
/// model that counts a list gets it wrong.
fn counted(awards: &[String]) -> String {
    let mut all: Vec<(String, Vec<String>)> = Vec::new();
    for a in awards {
        let (of, what) = a.split_once(" for ").map_or((a.as_str(), ""), |(of, what)| (of, what));
        match all.iter_mut().find(|x| x.0 == of) {
            Some(x) => x.1.push(what.into()),
            None => all.push((of.into(), vec![what.into()])),
        }
    }
    all.sort_by_key(|x| std::cmp::Reverse(x.1.len()));
    let line = |(of, what): &(String, Vec<String>)| {
        let named: Vec<&str> = what.iter().map(String::as_str).filter(|w| !w.is_empty()).collect();
        let head = if what.len() > 1 { format!("{} {of}s", what.len()) } else { of.clone() };
        if named.is_empty() { head } else { format!("{head} ({})", named.join(", ")) }
    };
    all.iter().take(8).map(line).collect::<Vec<_>>().join("; ")
}

fn about(words: &str) -> About {
    let w = Wish::of(words);
    let any = |all: &[&str]| all.iter().any(|x| w.has(x));
    About {
        plot: any(&["plot", "ending", "ends", "end", "story", "happens", "spoilers", "synopsis"]),
        liked: any(&["reception", "review", "reviews", "critics", "score", "rating", "rated", "good"]),
        won: any(&["award", "awards", "oscar", "oscars", "won", "win", "wins", "nominated", "nominations"]),
        cast: any(&["cast", "actor", "actors", "actress", "stars", "starring", "plays", "played", "play", "characters", "character", "who is in"]),
        series: any(&["series", "sequel", "sequels", "prequel", "order", "trilogy", "franchise", "saga", "next one", "related"]),
        alike: any(&["like", "similar", "recommend", "liked"]),
        making: any(&["production", "made", "filmed", "shot", "filming", "budget", "behind"]),
    }
}

fn joined(all: &[(i64, String)]) -> String {
    all.iter().map(|x| x.1.clone()).collect::<Vec<_>>().join(", ")
}

/// All its page says, in sentences.
fn sheet(d: &Details, lead: &str, you: &str, free: bool, region: (&str, i64)) -> String {
    let f = &d.film;
    let mut out = vec![with_year(&f.title, &f.year) + &if d.original.is_empty() { String::new() } else { format!(", in its own language {}", d.original) }];
    let mut line = Vec::new();
    if f.minutes > 0 {
        line.push(format!("It's {} minutes long ({})", f.minutes, shape::runtime(f.minutes)));
    }
    if !f.date.is_empty() {
        line.push(format!("first shown {}", shape::day(&f.date, 0)));
    }
    if let Some(r) = d.releases.iter().filter(|r| r.precision >= 11 && r.places.contains(&region.1)).min_by(|a, b| a.date.cmp(&b.date)) {
        line.push(format!("came out in {} on {}", region.0, shape::day(&r.date, 0)));
    }
    if !line.is_empty() {
        out.push(line.join(", ") + ".");
    }
    out.push(if you.is_empty() { "It isn't in the user's lists.".into() } else { format!("The user and it: {you}.") });
    for (role, people) in &d.crew {
        out.push(format!("{role}: {}.", people.iter().take(4).map(|p| p.name.clone()).collect::<Vec<_>>().join(", ")));
    }
    if !d.cast.is_empty() {
        let cast = d.cast.iter().take(14).map(|p| if p.role.is_empty() { p.name.clone() } else { format!("{} as {}", p.name, p.role) });
        out.push(format!("With {}.", cast.collect::<Vec<_>>().join(", ")));
    }
    let certificates = d.certificates.iter().map(|c| c.1.clone()).collect::<Vec<_>>().join(", ");
    let scores = d.scores.iter().take(5).map(|(s, v)| format!("{s} {v}")).collect::<Vec<_>>().join("; ");
    let based = d.based_on.iter().map(|b| b.1.clone()).collect::<Vec<_>>().join(", ");
    let named = |x: &Option<(i64, String)>| x.as_ref().map(|x| x.1.clone()).unwrap_or_default();
    for (what, text) in [
        ("Kind", joined(&d.genres)),
        ("Country", d.countries.join(", ")),
        ("Language", d.languages.join(", ")),
        ("Made by", joined(&d.companies)),
        ("Based on", based),
        ("Part of the series", joined(&d.series)),
        ("Comes after", named(&d.follows)),
        ("Followed by", named(&d.followed_by)),
        ("Certificate", certificates),
        ("Scores", scores),
        ("Awards it won, as far as Wikidata knows", counted(&d.awards)),
        ("Budget", d.budget.clone()),
        ("Box office", d.box_office.clone()),
    ] {
        if !text.is_empty() {
            out.push(format!("{what}: {text}."));
        }
    }
    out.push(if free { "It can be played here.".into() } else { "It can't be played here: it's neither among the user's own files nor known to be free to show.".into() });
    if !lead.is_empty() {
        out.push(format!("Wikipedia: {lead}"));
    }
    out.join("\n")
}

fn read_film(id: i64, want: About, done: Done<Whole>) {
    let yours = store::read(|d| stands(d, id)).join(", ");
    let known = known_or_brief(id);
    if id < 0 {
        // the catalogue's own: there's no more of it than its line
        return done(Ok(format!("{}. {}", with_year(&known.title, &known.year), known.overview).into()));
    }
    let here = plays(id);
    let (reg, country) = (crate::regions::region_name(&region()), region_item());
    pool::interactive(
        move || -> Result<(String, Vec<One>), String> {
            let e = lookup::record(id)?;
            let names = lookup::labels(&shape::names_needed(&e));
            let d = shape::details(id, &e, &names);
            let art = if d.film.wiki.is_empty() { None } else { lookup::article(&d.film.wiki).ok() };
            let words = art.map(|a| a.parts).unwrap_or_default();
            let lead = words.first().map(|p| p.1.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| e.at("descriptions").at("en").s("value").to_string());
            let free = here || shape::free_words(&e, &names, country, this_year()).is_some();
            let mut text = sheet(&d, &short(&lead, 1100), &yours, free, (&reg, country));
            // what was asked stands first
            let mut first = Vec::new();
            let mut part = |on: bool, title: &str, names: &[&str], holds: &[&str], most: usize| {
                if on && let Some(t) = shape::section(&words, names, holds) {
                    first.push(format!("{title}: {}", short(t, most)));
                }
            };
            part(want.plot, "The whole plot", &["Plot", "Synopsis", "Plot summary", "Premise", "Story"], &["plot"], 3200);
            part(want.cast, "The cast as Wikipedia has it", &["Cast", "Cast and characters"], &["cast"], 1500);
            part(want.liked, "How it was received", &["Reception", "Critical reception", "Critical response"], &["reception", "critical"], 1800);
            part(want.won, "Its awards", &["Accolades", "Awards", "Awards and nominations", "Awards and honors", "Awards and honours"], &["accolade", "award"], 1500);
            part(want.making, "How it was made", &["Production"], &["production"], 1800);
            let mut within = Vec::new();
            if want.series
                && let Some((sid, name)) = d.series.first()
            {
                let all = lookup::series(*sid)?;
                let films = lookup::films_of_items(&all.iter().map(|x| x.0).collect::<Vec<_>>())?;
                let lines: Vec<String> = films.iter().enumerate().map(|(i, f)| format!("{}. {}", i + 1, with_year(&f.title, &f.year))).collect();
                first.push(format!("The {name} films, in the order they came out:\n{}", lines.join("\n")));
                within = films.into_iter().filter(|f| f.id != id).map(|f| One(f, String::new())).collect();
            } else if want.alike {
                within = lookup::films_titled(&lookup::like_it(id), true, WEEK)?.into_iter().take(8).map(|f| One(f, String::new())).collect();
                if !within.is_empty() {
                    first.push("Films like it, by who made them and what they come from, are listed after this.".into());
                }
            } else {
                let near: Vec<i64> = [&d.followed_by, &d.follows].into_iter().flatten().map(|x| x.0).collect();
                if !near.is_empty() {
                    within = lookup::films_of_items(&near).unwrap_or_default().into_iter().map(|f| One(f, String::new())).collect();
                }
            }
            if !first.is_empty() {
                text = format!("{}\n\n{text}", first.join("\n\n"));
            }
            within.truncate(10);
            Ok((text, within))
        },
        move |r: Result<(String, Vec<One>), String>| done(r.map(|(text, within)| Whole { text, within: told(within) })),
    );
}

// ── people and series ───────────────────────────────────────────────────────

fn job(p: &str) -> &'static str {
    match p {
        "P57" => "directed",
        "P58" => "wrote",
        "P161" => "acted in",
        "P162" => "produced",
        "P86" => "composed the music of",
        "P344" => "shot",
        "P1040" => "edited",
        "P1431" => "executive producer of",
        _ => "narrated",
    }
}

/// Somebody's films, the best known first, each once with all they did in it.
/// Only some jobs, if any are named; none of the others when they had none of those.
fn films_by(id: i64, jobs: &[&str], years: Option<(i32, i32)>, newest: bool, most: usize) -> Result<Vec<One>, String> {
    let mut all: Vec<(i64, i64, String, Vec<String>, bool)> = Vec::new();
    for c in lookup::filmography(id)? {
        let year: i32 = c.date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
        if years.is_some_and(|(a, b)| !(a..=b).contains(&year)) {
            continue;
        }
        let what = if c.character.is_empty() { job(&c.job).to_string() } else { format!("played {}", c.character) };
        let named = jobs.contains(&c.job.as_str());
        match all.iter_mut().find(|x| x.0 == c.film) {
            Some(x) => {
                if !x.3.contains(&what) {
                    x.3.push(what);
                }
                x.4 |= named;
            }
            None => all.push((c.film, c.fame, c.date, vec![what], named)),
        }
    }
    if !jobs.is_empty() {
        all.retain(|x| x.4);
    }
    if newest {
        all.sort_by(|a, b| b.2.cmp(&a.2));
    } else {
        all.sort_by_key(|x| std::cmp::Reverse(x.1));
    }
    all.truncate(most);
    let mut films = lookup::films_of_items(&all.iter().map(|x| x.0).collect::<Vec<_>>())?;
    // who directed each: left out, a model says it from memory
    let bare: Vec<i64> = films.iter().filter(|f| f.maker.is_empty()).map(|f| f.id).collect();
    let mut facts = if bare.is_empty() { Default::default() } else { lookup::facts(&bare) };
    for f in &mut films {
        if let Some(x) = facts.remove(&f.id) {
            f.maker = x.directors.join(" and ");
        }
    }
    Ok(films.into_iter().map(|f| {
        let how = all.iter().find(|x| x.0 == f.id).map(|x| x.3.join(", ")).unwrap_or_default();
        One(f, how)
    }).collect())
}

fn read_person(id: i64) -> Result<(String, Vec<One>), String> {
    let e = lookup::record(id)?;
    let wiki = e.at("sitelinks").at("enwiki").s("title").to_string();
    let name = e.at("labels").at("en").s("value").to_string();
    let bio = if wiki.is_empty() { String::new() } else { lookup::article(&wiki)?.parts.first().map(|p| p.1.clone()).unwrap_or_default() };
    let films = films_by(id, &[], None, false, 20)?;
    let list = films.iter().map(|One(f, how)| {
        // with who made it: left to itself, a model says that from memory
        let by = if f.maker.is_empty() || f.maker == name { String::new() } else { format!(", by {}", f.maker) };
        format!("{}{by} ({how})", with_year(&f.title, &f.year))
    }).collect::<Vec<_>>().join("; ");
    Ok((format!("{name}\nBest known films, the best known first, with their part in them: {list}.\nWikipedia: {}", short(&bio, 1200)), films.into_iter().take(8).collect()))
}

fn read_series(id: i64) -> Result<(String, Vec<One>), String> {
    let name = lookup::labels(&[id]).remove(&id).map(|l| l.name).unwrap_or_default();
    let films = lookup::films_of_items(&lookup::series(id)?.iter().map(|x| x.0).collect::<Vec<_>>())?;
    let list = films.iter().enumerate().map(|(i, f)| format!("{}. {}", i + 1, with_year(&f.title, &f.year))).collect::<Vec<_>>().join("\n");
    Ok((format!("{name}: {}, in the order they came out:\n{list}", fmt::plural_of(films.len(), "film", "films")), films.into_iter().take(12).map(|f| One(f, String::new())).collect()))
}

// ── asking Wikipedia ────────────────────────────────────────────────────────

/// What somebody wants, out of their words.
#[derive(Debug, PartialEq)]
enum Plan {
    /// Kinds (Wikipedia's words for them), where they're from, years.
    Films { kinds: Vec<&'static str>, from: &'static str, years: Option<(i32, i32)>, newest: bool },
    By { name: String, jobs: Vec<&'static str>, years: Option<(i32, i32)>, newest: bool },
    Like(String),
    /// What comes out from one day to another, so many days from today.
    Coming(i64, i64, String),
    MostRead,
    Series(String),
    Name(String),
}

const ALSO: [(&str, &str); 24] = [
    ("sci fi", "science fiction film"),
    ("scifi", "science fiction film"),
    ("science fiction", "science fiction film"),
    ("romantic comedy", "romantic comedy"),
    ("romantic comedies", "romantic comedy"),
    ("romcom", "romantic comedy"),
    ("rom com", "romantic comedy"),
    ("film noir", "film noir"),
    ("noir", "film noir"),
    ("animated", "animated film"),
    ("animation", "animated film"),
    ("cartoon", "animated film"),
    ("romantic", "romance film"),
    ("comedies", "comedy film"),
    ("funny", "comedy film"),
    ("mysteries", "mystery film"),
    ("documentaries", "documentary film"),
    ("historical", "historical film"),
    ("scary", "horror film"),
    ("superhero", "superhero film"),
    ("samurai", "samurai film"),
    ("silent", "silent film"),
    ("spy", "spy film"),
    ("biopic", "biographical film"),
];

/// Where a film is from, as Wikipedia's categories have it.
const FROM: [(&str, &str); 38] = [
    ("japanese", "Japanese"),
    ("french", "French"),
    ("italian", "Italian"),
    ("german", "German"),
    ("south korean", "South Korean"),
    ("korean", "South Korean"),
    ("spanish", "Spanish"),
    ("portuguese", "Portuguese"),
    ("brazilian", "Brazilian"),
    ("mexican", "Mexican"),
    ("british", "British"),
    ("american", "American"),
    ("canadian", "Canadian"),
    ("australian", "Australian"),
    ("swedish", "Swedish"),
    ("danish", "Danish"),
    ("norwegian", "Norwegian"),
    ("polish", "Polish"),
    ("russian", "Russian"),
    ("soviet", "Soviet"),
    ("hungarian", "Hungarian"),
    ("indian", "Indian"),
    ("iranian", "Iranian"),
    ("turkish", "Turkish"),
    ("chinese", "Chinese"),
    ("hong kong", "Hong Kong"),
    ("south korea", "South Korean"),
    ("korea", "South Korean"),
    ("japan", "Japanese"),
    ("france", "French"),
    ("italy", "Italian"),
    ("germany", "German"),
    ("spain", "Spanish"),
    ("sweden", "Swedish"),
    ("denmark", "Danish"),
    ("india", "Indian"),
    ("iran", "Iranian"),
    ("china", "Chinese"),
];

/// "science fiction film" → "science fiction films", "romantic comedy" → "romantic
/// comedy films".
fn category(kind: &str) -> String {
    match kind {
        "Western film" => "Western (genre) films".into(),
        "family film" => "children's films".into(),
        k if k.ends_with(" film") => format!("{k}s"),
        k => format!("{k} films"),
    }
}

/// A search for films of some kinds, from somewhere, from some years: by the
/// categories they're in, however deep. Second, what's asked when that finds
/// nothing: their articles' words.
fn questions(kinds: &[&str], from: &str, years: Option<(i32, i32)>, last: i32) -> (String, String, String) {
    let decade = years.filter(|(a, b)| a / 10 == b / 10).map(|(a, _)| format!("{}s ", a / 10 * 10)).unwrap_or_default();
    // "South Korean horror films" is a category of its own. Asked for apart, as horror
    // and as South Korean, the search goes so deep that Terminator 2 is both.
    let both = !from.is_empty() && !kinds.is_empty();
    let mut q = vec!["hastemplate:\"Infobox film\"".to_string()];
    let mut words = q.clone();
    let mut asked = String::new();
    if let Some((a, b)) = years {
        let (cats, all) = lookup::year_categories(a.max(1890)..=b.min(last));
        q.push(format!("incategory:{cats}"));
        words.push(format!("incategory:{cats}"));
        // a page says fifty of them back at most
        asked = if all.matches('|').count() < 50 { all } else { String::new() };
    }
    for k in kinds {
        q.push(if both { format!("deepcat:\"{from} {}\"", category(k)) } else { format!("deepcat:\"{decade}{}\"", category(k)) });
        words.push(format!("\"{k}\""));
    }
    if !from.is_empty() {
        if !both {
            q.push(if decade.is_empty() { format!("deepcat:\"{from} films by decade\"") } else { format!("deepcat:\"{decade}{from} films\"") });
        }
        words.push(format!("\"{from}\""));
    }
    (q.join(" "), words.join(" "), asked)
}

fn plan(words: &str, this: i32) -> Plan {
    let mut w = Wish::of(words);
    let whole = {
        let mut w = w.clone();
        // "the film Psycho", "Psycho movie"
        w.any(&["the film", "the movie", "movie", "film"]);
        w.name()
    };
    if let Some(x) = w.after(&["similar to", "films like", "film like", "movies like", "movie like", "something like", "like"], &["but", "from", "since"]) {
        return Plan::Like(x);
    }
    for s in ["trilogy", "franchise", "saga", "film series", "movie series", "series"] {
        if w.has(s) {
            w.take(s);
            w.any(&["films", "film", "movies", "movie", "in order", "order"]);
            return Plan::Series(w.name());
        }
    }
    let film = ["films", "film", "movies", "movie", "cinema", "cinemas"];
    let mut coming = None;
    if ["come out", "comes out", "coming out", "came out", "released", "releases", "in cinemas", "in theaters", "in theatres", "at the cinema", "upcoming", "coming soon"].iter().any(|x| w.take(x)) {
        for (say, from, to) in [("this week", 0, 7), ("next week", 7, 14), ("this month", -14, 30), ("next month", 14, 60), ("soon", 0, 45), ("today", 0, 1), ("lately", -30, 1), ("recently", -30, 1), ("now", -30, 1)] {
            if w.take(say) {
                coming = Some(Plan::Coming(from, to, say.to_string()));
                break;
            }
        }
        if coming.is_none() && w.clone().years(this).is_none() {
            coming = Some(if words.to_lowercase().contains("cinema") || words.to_lowercase().contains("theat") { Plan::Coming(-30, 7, "in the last weeks".into()) } else { Plan::Coming(0, 45, "in the next weeks".into()) });
        }
    }
    // before who made them: "films of the 90s" aren't by somebody called that
    let years = w.years(this);
    let by = [
        (&["directed by", "director", "films of", "movies of"][..], &["P57"][..]),
        (&["written by"], &["P58"]),
        (&["music by", "scored by", "composed by"], &["P86"]),
        (&["produced by"], &["P162", "P1431"]),
        (&["starring", "featuring", "acted by", "with the actor", "with the actress", "with"], &["P161", "P2438"]),
        (&["by"], &["P57"]),
    ]
    .iter()
    .find_map(|(leads, jobs)| w.after(leads, &["from", "in", "since", "before", "after", "that", "between", "until", "and"]).map(|n| (n, jobs.to_vec())));
    let newest = w.any(&["newest", "latest", "most recent", "recent", "new"]);
    let read = w.any(&["trending", "popular right now", "right now", "everyone is watching", "most read"]);
    w.any(&["best known", "most popular", "popular", "famous", "best", "top", "greatest", "classic", "classics", "highest rated", "essential"]);
    if let Some((name, jobs)) = by {
        return Plan::By { name, jobs, years, newest };
    }
    // "Akira Kurosawa directed films", "the filmography of Setsuko Hara"
    let did: [(&[&str], &[&'static str]); 6] =
        [(&["directed"], &["P57"]), (&["composed", "scored"], &["P86"]), (&["wrote", "written"], &["P58"]), (&["acted", "starred", "appeared"], &["P161", "P2438"]), (&["produced"], &["P162", "P1431"]), (&["filmography"], &[])];
    // "who directed Rashomon" asks it of a film
    let asks_who = ["who directed", "who composed", "who scored", "who wrote", "who acted", "who starred", "who appeared", "who produced"].iter().any(|x| w.has(x));
    if let Some((_, jobs)) = did.iter().find(|(say, _)| !asks_who && w.any(say)) {
        w.any(&film);
        w.any(&["the music for", "music for", "music"]);
        w.any(&["of", "did", "has", "have", "in", "for"]);
        if !w.rest().is_empty() {
            return Plan::By { name: w.name(), jobs: jobs.to_vec(), years, newest };
        }
    }
    let mut kinds: Vec<&'static str> = Vec::new();
    for (say, kind) in ALSO.iter().copied().chain(shape::GENRES.iter().map(|g| (g.1, g.2))) {
        if w.take(say) && !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    let from = FROM.iter().find(|l| w.take(l.0)).map(|l| l.1).unwrap_or_default();
    let said_film = w.any(&film);
    if w.rest().is_empty() {
        if let Some(c) = coming {
            return c;
        }
        // "1917" and "Drama" alone are names, "1917 films" and "drama films" aren't
        if said_film && read && kinds.is_empty() {
            return Plan::MostRead;
        }
        if (said_film || kinds.len() + usize::from(years.is_some()) + usize::from(!from.is_empty()) > 1) && (years.is_some() || !kinds.is_empty() || !from.is_empty()) {
            return Plan::Films { kinds, from, years, newest };
        }
    }
    Plan::Name(if whole.is_empty() { words.trim().to_string() } else { whole })
}

fn years_words(y: Option<(i32, i32)>) -> String {
    match y {
        None => String::new(),
        Some((a, b)) if a == b => format!(" from {a}"),
        Some((a, b)) if a <= 1880 => format!(" until {b}"),
        Some((a, b)) if b - a == 9 && a % 10 == 0 => format!(" from the {a}s"),
        Some((a, b)) => format!(" from {a} to {b}"),
    }
}

enum Thing {
    Film(One),
    Other(Found),
}

fn things(all: Vec<Thing>) -> Vec<Found> {
    all.into_iter().map(|t| match t {
        Thing::Film(o) => told(vec![o]).remove(0),
        Thing::Other(f) => f,
    }).collect()
}

fn people(name: &str) -> Result<Vec<Found>, String> {
    let (all, _) = lookup::people_named(name, 0)?;
    Ok(all.into_iter().take(8).map(|p| Found { id: format!("person:{}", p.id), score: ask::called(&p.title, name).min(3.0), title: p.title, from: short(&p.overview, 80), ..Default::default() }).collect())
}

/// All that goes by a name: films, people, series; the likeliest first.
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
    let mut only = "";
    for (say, kind) in [("director", "person"), ("actor", "person"), ("actress", "person"), ("composer", "person"), ("filmmaker", "person"), ("person", "person"), ("trilogy", "series"), ("franchise", "series"), ("film series", "series"), ("series", "series"), ("saga", "series"), ("the film", "film"), ("the movie", "film"), ("movie", "film"), ("film", "film")] {
        if w.take(say) && only.is_empty() {
            only = kind;
        }
    }
    let name = if w.rest().is_empty() { words.trim().to_string() } else { w.name() };
    // "Suspiria 2018": the year says which of them
    let mut bare = Wish::of(&name);
    let year = bare.years(this_year() + 3).filter(|(a, b)| a == b).map(|y| y.0.to_string());
    let (name, year) = match year {
        Some(y) if !bare.rest().is_empty() => (bare.name(), y),
        _ => (name, String::new()),
    };
    let mut out: Vec<(f32, Thing)> = Vec::new();
    if only == "series" {
        for (i, (id, title, _)) in lookup::series_named(&name)?.into_iter().take(5).enumerate() {
            out.push((3.0 - i as f32 * 0.1, Thing::Other(Found { id: format!("series:{id}"), title, from: "film series".into(), ..Default::default() })));
        }
        return Ok(out);
    }
    let (films, folk) = std::thread::scope(|s| {
        let films = s.spawn(|| {
            if only == "person" {
                return Ok(Vec::new());
            }
            // its search is busy now and then; an article of that very name is had without
            lookup::films_named(&name, 0).map(|x| x.0).or_else(|e| {
                let titles: Vec<String> = lookup::as_titles(&name).into_iter().flat_map(|t| [format!("{t} (film)"), t]).collect();
                lookup::films_titled(&titles, true, DAY).ok().filter(|f| !f.is_empty()).ok_or(e)
            })
        });
        let folk = s.spawn(|| if only == "film" { Ok(Vec::new()) } else { people(&name) });
        let gone = || "It stopped.".to_string();
        (films.join().unwrap_or_else(|_| Err(gone())), folk.join().unwrap_or_else(|_| Err(gone())))
    });
    // half an answer would say there's no such film when nobody could look
    match (&films, &folk) {
        (Err(e), Ok(f)) if !f.iter().any(|f| f.score >= 1.4) => return Err(e.clone()),
        (Ok(f), Err(e)) if !f.iter().any(|f| ask::called(&f.title, &name) >= 1.4) => return Err(e.clone()),
        (Err(e), Err(_)) => return Err(e.clone()),
        _ => {}
    }
    for (i, f) in films.unwrap_or_default().into_iter().take(12).enumerate() {
        let score = ask::called(&f.title, &name) - i as f32 * 0.01 + if !year.is_empty() && f.year == year { 2.0 } else { 0.0 };
        out.push((score, Thing::Film(One(f, String::new()))));
    }
    for (i, f) in folk.unwrap_or_default().into_iter().enumerate() {
        out.push((f.score - i as f32 * 0.01 + if only == "person" && f.score >= 1.4 { 3.0 } else { 0.0 }, Thing::Other(f)));
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = out.first().map_or(0.0, |x| x.0);
    out.retain(|(s, _)| best < 1.5 || *s >= 1.5);
    Ok(out)
}

/// "free films with Buster Keaton": what's wanted, and that it has to be free. "Free
/// Solo" is a title.
fn plan_free(words: &str, this: i32) -> (Plan, bool) {
    let mut w = Wish::of(words);
    if w.any(&["free to watch", "in the public domain", "public domain", "for free", "free"]) {
        let p = plan(&w.name(), this);
        if matches!(p, Plan::Films { .. } | Plan::By { .. }) {
            return (p, true);
        }
    }
    (plan(words, this), false)
}

fn search(words: &str, place: Option<i64>, place_name: &str) -> Result<(String, Vec<Thing>), String> {
    let films = |all: Vec<F>, most: usize| all.into_iter().take(most).map(|f| Thing::Film(One(f, String::new()))).collect::<Vec<_>>();
    let (plan, free) = plan_free(words, this_year());
    // of more than are shown, those that are free
    let many = if free { 40 } else { 12 };
    let only_free = |ids: Vec<i64>| if free { lookup::free_to_show(&ids, place.unwrap_or(0), this_year()).map(Some) } else { Ok(None) };
    let that = if free { " that are free to show, as far as Wikidata knows" } else { "" };
    match plan {
        Plan::Films { kinds, from, years, newest } => {
            let (q, words, asked) = questions(&kinds, from, years, this_year() + 1);
            let how = if newest { "create_timestamp_desc" } else { "incoming_links_desc" };
            let (mut all, _) = lookup::search(&q, how, 0, many, &asked, DAY)?;
            let mut loose = "";
            if all.is_empty() && !kinds.is_empty() {
                all = lookup::search(&words, how, 0, many, &asked, DAY)?.0;
                loose = " whose articles use these words, so check each";
            }
            if let Some(ok) = only_free(all.iter().map(|f| f.id).collect())? {
                all.retain(|f| ok.contains_key(&f.id));
            }
            let mut what: Vec<String> = kinds.iter().map(|k| k.trim_end_matches(" film").to_string()).collect();
            if !from.is_empty() {
                what.push(from.to_string());
            }
            Ok((format!("Films{}{}{loose}{that}, from Wikipedia, {} first (Wikipedia has no ratings to sort by):", if what.is_empty() { String::new() } else { format!(" ({})", what.join(", ")) }, years_words(years), if newest { "the newest" } else { "the best known" }), films(all, 10)))
        }
        Plan::By { name, jobs, years, newest } => {
            let all = people(&name)?;
            let Some(p) = all.iter().find(|p| p.score >= 2.0) else {
                // it wasn't a name: a title with "by" in it, most likely
                let all = go_by(words)?;
                return Ok((format!("Nobody in film was found under the name \"{name}\". What Wikipedia has for \"{words}\":"), all.into_iter().take(6).map(|x| x.1).collect()));
            };
            let id = parts(&p.id)?.1;
            let mut own = films_by(id, &jobs, years, newest, many as usize)?;
            let mut note = "";
            if own.is_empty() {
                // "films by" somebody who acts
                own = films_by(id, &[], years, newest, many as usize)?;
                note = " (not in the part asked for: see what they did in each)";
            }
            if let Some(ok) = only_free(own.iter().map(|o| o.0.id).collect())? {
                own.retain(|o| ok.contains_key(&o.0.id));
            }
            own.truncate(10);
            Ok((format!("Films of {} ({}){}{note}{that}, {} first:", p.title, p.from, years_words(years), if newest { "the newest" } else { "the best known" }), own.into_iter().map(Thing::Film).collect()))
        }
        Plan::Like(name) => {
            let first = go_by(&format!("the film {name}"))?.into_iter().find_map(|(s, t)| if let (true, Thing::Film(f)) = (s >= 1.5, t) { Some(f.0) } else { None });
            let Some(f) = first else { return Ok((format!("Wikipedia has no film called \"{name}\"."), Vec::new())) };
            let all = lookup::films_titled(&lookup::like_it(f.id), true, WEEK)?;
            Ok((format!("Films that share people or a source with {}:", with_year(&f.title, &f.year)), films(all, 8)))
        }
        Plan::Coming(from, to, said) => {
            let today = chrono::Local::now().date_naive();
            let all = lookup::coming(today + chrono::Duration::days(from), today + chrono::Duration::days(to), place)?;
            let mut some: Vec<(String, F)> = all.into_iter().take(10).collect();
            some.sort_by(|a, b| a.0.cmp(&b.0));
            Ok((
                format!("Films that come out {}{said}, as far as Wikidata knows (it doesn't know them all):", if place.is_some() { format!("in {place_name} ") } else { String::new() }),
                some.into_iter().map(|(day, f)| Thing::Film(One(f, format!("comes out {}", shape::day(&day, 0))))).collect(),
            ))
        }
        Plan::MostRead => Ok(("The films read about most on Wikipedia this week:".into(), films(lookup::most_read()?.into_iter().map(|x| x.0).collect(), 10))),
        Plan::Series(name) => {
            let Some((id, ..)) = lookup::series_named(&name)?.into_iter().next() else { return Ok((format!("Wikipedia has no series of films called \"{name}\"."), Vec::new())) };
            let (text, all) = read_series(id)?;
            Ok((text, all.into_iter().map(Thing::Film).collect()))
        }
        Plan::Name(name) => {
            // "Akira Kurosawa films": somebody's, if somebody is called that
            let mut w = Wish::of(&name);
            w.any(&["films", "movies"]);
            if ask::fold(words).split_whitespace().any(|w| w == "films" || w == "movies") && !w.rest().is_empty()
                && let Some(p) = people(&w.name())?.into_iter().find(|p| p.score >= 3.0)
            {
                let own = films_by(parts(&p.id)?.1, &[], None, false, 10)?;
                if !own.is_empty() {
                    return Ok((format!("Films of {} ({}), the best known first:", p.title, p.from), own.into_iter().map(Thing::Film).collect()));
                }
            }
            let all = go_by(&name)?;
            let hit = all.first().is_some_and(|x| x.0 >= 1.5);
            Ok((if hit || all.is_empty() { String::new() } else { format!("Nothing is called exactly \"{name}\". The nearest:") }, all.into_iter().take(8).map(|x| x.1).collect()))
        }
    }
}

// ── pages ───────────────────────────────────────────────────────────────────

fn years_page(words: &str) {
    if let Some((a, b)) = Wish::of(words).years(this_year()) {
        let f = fl();
        f.set_decade(a / 10 * 10);
        f.set_year(if a == b { a } else { 0 });
        store::set_view("decade", &(a / 10 * 10).to_string());
        store::set_view("year", &if a == b { a } else { 0 }.to_string());
    }
    if nav::current() == "films-years" { lists::decades(false) } else { nav::go("films-years") }
}

fn search_page(words: &str) {
    let f = fl();
    if f.get_find_kind() != "catalogue" {
        f.set_find_kind("films".into());
    }
    let mut w = Wish::of(words);
    w.any(&["films", "film", "movies", "movie"]);
    lists::search(&w.rest());
}

/// Played, or why not, in words.
fn play_it(id: i64, done: Done<String>) {
    let f = known_or_brief(id);
    if let Some(x) = library::files_for(id).into_iter().next() {
        watch::play(&f, f.minutes, watch::Source::File(x.path));
        return done(Ok(format!("{} is playing from the user's own files.", with_year(&f.title, &f.year))));
    }
    let country = region_item();
    pool::interactive(
        move || -> Result<(F, Option<ia::Item>), String> {
            if id < 0 {
                return Ok((f, None));
            }
            let e = lookup::record(id)?;
            let names = lookup::labels(&shape::names_needed(&e));
            let d = shape::details(id, &e, &names);
            // only what Wikidata says may be shown freely is looked for
            let item = match shape::free_words(&e, &names, country, this_year()) {
                Some(_) => gather::free_copy(id, &d.archive, &d.film.title, &d.original, d.film.year.parse().unwrap_or(0), d.film.minutes as f64),
                None => None,
            };
            Ok((d.film, item))
        },
        move |r| {
            done(match r {
                Err(e) => Err(e),
                Ok((f, Some(item))) => {
                    let name = with_year(&f.title, &f.year);
                    watch::play(&f, f.minutes, watch::Source::Archive(item));
                    Ok(format!("{name} is playing, from the Internet Archive."))
                }
                Ok((f, None)) => {
                    nav::go(&format!("film:{id}"));
                    Err(format!("{} isn't playing: it's not among the user's own files, and there's no copy that's free to show. Its page is on the screen, with where to look for it.", with_year(&f.title, &f.year)))
                }
            });
        },
    );
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their films (the watchlist, what they watched and when, their ratings), and everything about any film: story, cast, who made it, length, scores, series, somebody's films, what comes out"
    }
    fn at_once(&self) -> bool {
        true
    }
    fn also(&self) -> &'static str {
        "film, movie, cinema"
    }
    fn names(&self) -> Vec<String> {
        store::read(|d| mine(d).into_iter().filter_map(|id| d.briefs.get(&id).map(|b| b.title.clone())).collect())
    }
    fn lists(&self) -> &'static [List] {
        const LISTS: [List; 4] = [
            List { key: "watchlist", name: "the films on their watchlist", also: "watchlist, watch list, want to watch, to watch, plan to watch, planning to watch, planned, my list, list" },
            List { key: "watched", name: "the films they watched, the last one first", also: "watched, seen, diary, history, finished" },
            List { key: "rated", name: "the films they rated, the best first", also: "rated, ratings, rating, scores, highest rated" },
            List { key: "favourites", name: "their favourite films", also: "favourites, favorites, favourite, favorite" },
        ];
        &LISTS
    }
    fn list(&self, key: &str, most: usize, done: Done<Whole>) {
        let name = self.lists().iter().find(|l| l.key == key).map_or("", |l| l.name);
        done(Ok(store::read(|d| {
            let mut ids: Vec<(i64, i64)> = match key {
                "watched" => d.watched.iter().map(|(id, w)| (-w.iter().max().copied().unwrap_or(0), *id)).collect(),
                "rated" => d.ratings.iter().map(|m| (-(m.value as i64), m.id)).collect(),
                "favourites" => d.favourites.iter().map(|m| (-m.at, m.id)).collect(),
                _ => d.watchlist.iter().map(|m| (-m.at, m.id)).collect(),
            };
            ids.sort_unstable();
            Whole::list(name, ids.into_iter().filter_map(|(_, id)| found(d, id, &[])).collect(), most)
        })));
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        done(Ok(ranked(store::read(|d| mine(d).into_iter().filter_map(|id| found(d, id, &ask.words)).collect()), &ask)));
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // what you're in the middle of, then the watchlist, the newest first
        let all = store::read(|d| {
            let mut ids: Vec<(bool, i64, i64)> = d.places.iter().map(|(id, p)| (false, -p.at, *id)).chain(d.watchlist.iter().map(|m| (true, -m.at, m.id))).collect();
            ids.sort_unstable();
            let mut seen = HashSet::new();
            ids.into_iter().filter(|(_, _, id)| seen.insert(*id)).filter_map(|(_, _, id)| found(d, id, &[])).take(ask.most).collect()
        });
        done(Ok(all));
    }
    fn read(&self, id: &str, what: &str, done: Done<Whole>) {
        let (kind, id) = match parts(id) {
            Ok(("film", id)) => return read_film(id, about(what), done),
            Ok((kind, id)) => (kind.to_string(), id),
            Err(e) => return done(Err(e)),
        };
        pool::interactive(move || if kind == "person" { read_person(id) } else { read_series(id) }, move |r: Result<(String, Vec<One>), String>| done(r.map(|(text, within)| Whole { text, within: told(within) })));
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        let (kind, id) = parts(id)?;
        nav::go(&match kind {
            "person" => format!("film-person:{id}"),
            "series" => format!("film-set:series:{id}"),
            _ => format!("film:{id}"),
        });
        Ok(())
    }
    fn play(&self, id: &str, _which: Option<i64>, done: Done<String>) {
        match parts(id) {
            Ok(("film", id)) => play_it(id, done),
            _ => done(Err("Only a film can be played.".into())),
        }
    }
    fn pages(&self) -> Vec<Page> {
        let mut all = vec![
            Page::at("Films", "home, tonight, start", "films"),
            Page::at("Film calendar", "calendar, release dates, releases, coming out, upcoming, in cinemas, new releases", "films-calendar"),
            Page::with("Films by year", "years, decades, decade, 1920s, 1930s, 1940s, 1950s, 1960s, 1970s, 1980s, 1990s, 2000s, 2010s, 2020s, fifties, sixties, seventies, eighties, nineties", "a year or a decade", |all, _| years_page(all)).of_time(),
            Page::with("Search films", "search, find, browse", "a film's name", |_, rest| search_page(rest)),
        ];
        for (key, name, also) in [
            ("watchlist", "Film watchlist", "watchlist, want to watch, to watch, planned"),
            ("diary", "Film diary", "diary, watched, seen, history"),
            ("rated", "Rated films", "rated, ratings"),
            ("favourites", "Favourite films", "favourites, favorites, favourite"),
            ("numbers", "Film numbers", "numbers, statistics, stats"),
            ("folder", "Film files", "folder, folders, files, own films"),
        ] {
            all.push(Page::at(name, also, &format!("films-list:{key}")));
        }
        all
    }
    fn keep(&self, id: &str) -> Option<Value> {
        let f = known_or_brief(id.parse().ok()?);
        (!f.title.is_empty()).then(|| saved_item(&f))
    }
    fn afar(&self, id: &str) -> Option<Value> {
        let (kind, n) = parts(id).ok()?;
        Some(match kind {
            "person" => json!({ "route": format!("film-person:{n}") }),
            "series" => json!({ "route": format!("film-set:series:{n}") }),
            _ => self.keep(&n.to_string()).unwrap_or_else(|| json!({ "id": format!("wikidata:film:Q{n}"), "platform": "wikidata", "extra": { "kind": "film", "film_id": n } })),
        })
    }
    fn site(&self) -> Option<&'static str> {
        Some("Wikipedia's films")
    }
    fn facts(&self) -> &'static str {
        "directed, director, starred, stars in, oscar, oscars, box office, runtime"
    }
    fn asks(&self) -> &'static str {
        "Japanese horror from the 90s, directed by Agnès Varda, like Alien, coming out this week"
    }
    fn look_up(&self, words: &str, done: Done<Whole>) {
        let words = words.to_string();
        let (place, name) = (crate::regions::region_item(&region()), crate::regions::region_name(&region()));
        pool::interactive(move || search(&words, place, &name), move |r: Result<(String, Vec<Thing>), String>| done(r.map(|(text, all)| Whole { text, within: things(all) })));
    }
    fn by_name(&self, name: &str, done: Done<Vec<Found>>) {
        let name = name.to_string();
        pool::interactive(move || go_by(&name), move |r: Result<Vec<(f32, Thing)>, String>| done(r.map(|all| {
            let (scores, all): (Vec<f32>, Vec<Thing>) = all.into_iter().take(6).unzip();
            things(all).into_iter().zip(scores).map(|(f, score)| Found { score, ..f }).collect()
        })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shape::{Person, Release};

    #[test]
    fn a_wish_is_understood() {
        let p = |t: &str| plan(t, 2026);
        assert_eq!(p("science fiction films from the 1980s"), Plan::Films { kinds: vec!["science fiction film"], from: "", years: Some((1980, 1989)), newest: false });
        assert_eq!(p("best Japanese horror movies of the 90s"), Plan::Films { kinds: vec!["horror film"], from: "Japanese", years: Some((1990, 1999)), newest: false });
        assert_eq!(p("films by Akira Kurosawa"), Plan::By { name: "Akira Kurosawa".into(), jobs: vec!["P57"], years: None, newest: false });
        assert!(matches!(p("movies with Setsuko Hara from the 1950s"), Plan::By { name, jobs, years: Some((1950, 1959)), .. } if name == "Setsuko Hara" && jobs.contains(&"P161")));
        assert_eq!(p("Akira Kurosawa directed films"), Plan::By { name: "Akira Kurosawa".into(), jobs: vec!["P57"], years: None, newest: false });
        assert_eq!(p("films Joe Hisaishi composed music for"), Plan::By { name: "Joe Hisaishi".into(), jobs: vec!["P86"], years: None, newest: false });
        assert_eq!(p("horror films from Korea"), Plan::Films { kinds: vec!["horror film"], from: "South Korean", years: None, newest: false });
        assert_eq!(counted(&["Academy Award for Best Picture".into(), "Palme d'Or".into(), "Academy Award for Best Director".into()]), "2 Academy Awards (Best Picture, Best Director); Palme d'Or");
        assert_eq!(p("Seven Samurai"), Plan::Name("Seven Samurai".into()));
        assert!(matches!(p("Who directed Rashomon?"), Plan::Name(_)));
        assert_eq!(p("films like Alien"), Plan::Like("Alien".into()));
        assert!(matches!(plan_free("free films with Buster Keaton", 2026), (Plan::By { name, .. }, true) if name == "Buster Keaton"));
        assert!(matches!(plan_free("free horror films", 2026), (Plan::Films { .. }, true)));
        assert!(matches!(plan_free("Free Solo", 2026), (Plan::Name(n), false) if n == "Free Solo"));
        assert_eq!(p("films coming out this week"), Plan::Coming(0, 7, "this week".into()));
        assert_eq!(p("the Toy Story films in order series"), Plan::Series("Toy Story".into()));
    }

    #[test]
    fn films_are_asked_for_by_their_categories() {
        let (q, words, asked) = questions(&["science fiction film"], "Japanese", Some((1980, 1981)), 2027);
        assert_eq!(q, "hastemplate:\"Infobox film\" incategory:1980_films|1981_films deepcat:\"Japanese science fiction films\"");
        assert!(questions(&[], "Italian", Some((1960, 1969)), 2027).0.ends_with("deepcat:\"1960s Italian films\"") && questions(&[], "Italian", None, 2027).0.ends_with("deepcat:\"Italian films by decade\""));
        assert!(words.ends_with("\"science fiction film\" \"Japanese\"") && asked == "Category:1980 films|Category:1981 films");
        assert!(questions(&["romantic comedy"], "", None, 2027).0.ends_with("deepcat:\"romantic comedy films\""));
    }

    #[test]
    fn a_name_stays_a_name() {
        for n in ["Seven Samurai", "1917", "Tokyo Story", "Akira", "Drama", "The French Connection", "Blade Runner 2049"] {
            assert!(matches!(plan(n, 2026), Plan::Name(x) if ask::same(&x, n)), "{n}: {:?}", plan(n, 2026));
        }
        assert_eq!(plan("the film Psycho", 2026), Plan::Name("Psycho".into()));
    }

    #[test]
    fn a_film_is_told_in_sentences() {
        let who = |n: &str, r: &str| Person { name: n.into(), role: r.into(), ..Default::default() };
        let d = Details {
            film: F { title: "The Well".into(), year: "1961".into(), date: "1961-05-02".into(), minutes: 98, ..Default::default() },
            original: "Il pozzo".into(),
            releases: vec![Release { date: "1962-01-09".into(), precision: 11, places: vec![45] }],
            crew: vec![("Directed by".into(), vec![who("Ada Neri", "")])],
            cast: vec![who("Lina Sala", "Rosa"), who("Ugo Conti", "")],
            followed_by: Some((9, "The Well II".into())),
            ..Default::default()
        };
        let t = sheet(&d, "A film about a well.", "on your watchlist", false, ("Portugal", 45));
        for part in ["The Well (1961), in its own language Il pozzo", "It's 98 minutes long", "first shown 2 May 1961, came out in Portugal on 9 January 1962.", "Directed by: Ada Neri.", "With Lina Sala as Rosa, Ugo Conti.", "Followed by: The Well II.", "It can't be played here", "Wikipedia: A film about a well."] {
            assert!(t.contains(part), "no {part:?} in\n{t}");
        }
    }
}

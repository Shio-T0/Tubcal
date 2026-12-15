//! TMDB's answers, read into what the pages need. Pure functions only: they're
//! tested here against answers shaped as TMDB documents them.

use crate::api::Get;
use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use serde_json::Value;

/// A film as any list carries it.
#[derive(Clone, Default, Debug)]
pub struct Film {
    pub id: i64,
    pub title: String,
    pub original: String,
    pub date: String,
    pub year: String,
    pub poster: String,
    pub still: String,
    pub overview: String,
    pub vote: f64,
    pub votes: i64,
    pub genres: Vec<i64>,
    /// From a list about you: your rating (1–10, 0 none), and when it was added.
    pub mine: f64,
}

pub fn film(v: &Value) -> Film {
    let date = v.s("release_date").to_string();
    let title = if v.s("title").is_empty() { v.s("name") } else { v.s("title") }.to_string();
    let original = v.s("original_title").to_string();
    Film {
        id: v.i("id").unwrap_or(0),
        year: date.get(..4).unwrap_or("").to_string(),
        date,
        original: if original == title { String::new() } else { original },
        title,
        poster: v.s("poster_path").to_string(),
        still: v.s("backdrop_path").to_string(),
        overview: v.s("overview").trim().to_string(),
        vote: v.f("vote_average").unwrap_or(0.0),
        votes: v.i("vote_count").unwrap_or(0),
        genres: v.list("genre_ids").iter().filter_map(Value::as_i64).collect(),
        mine: v.f("rating").or_else(|| v.at("account_rating").f("value")).unwrap_or(0.0),
    }
}

/// The films of a page of results, leaving out the ones with nothing to show.
pub fn films(v: &Value) -> Vec<Film> {
    v.list("results").iter().map(film).filter(|f| f.id > 0 && !f.title.is_empty()).collect()
}

pub fn pages(v: &Value) -> (i64, i64) {
    (v.i("page").unwrap_or(1), v.i("total_pages").unwrap_or(1))
}

// ── one film in full ────────────────────────────────────────────────────────

#[derive(Clone, Default, Debug)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub face: String,
    pub department: String,
    pub order: i64,
}

#[derive(Clone, Default, Debug)]
pub struct Details {
    pub film: Film,
    pub runtime: i64,
    pub tagline: String,
    pub status: String,
    pub genres: Vec<(i64, String)>,
    pub budget: i64,
    pub revenue: i64,
    pub companies: Vec<(i64, String, String)>,
    pub countries: Vec<String>,
    pub languages: Vec<String>,
    pub collection: Option<(i64, String, String, String)>,
    pub imdb: String,
    pub wikidata: String,
    pub homepage: String,
    pub cast: Vec<Person>,
    pub crew: Vec<Person>,
    pub keywords: Vec<(i64, String)>,
    pub trailer: Option<(String, String)>,
    pub stills: Vec<String>,
    pub posters: Vec<String>,
    pub like_this: Vec<Film>,
    pub reviews: Vec<Review>,
    pub reviews_total: i64,
    pub releases: Value,
    pub providers: Value,
}

#[derive(Clone, Default, Debug)]
pub struct Review {
    pub author: String,
    pub rating: f64,
    pub text: String,
    pub at: String,
    pub url: String,
}

/// Someone as a search or a list carries them.
pub fn person(v: &Value) -> Person {
    Person {
        id: v.i("id").unwrap_or(0),
        name: v.s("name").to_string(),
        role: String::new(),
        face: v.s("profile_path").to_string(),
        department: v.s("known_for_department").to_string(),
        order: 0,
    }
}

pub fn details(v: &Value) -> Details {
    let mut f = film(v);
    f.genres = v.list("genres").iter().filter_map(|g| g.i("id")).collect();
    let credits = v.at("credits");
    let cast: Vec<Person> = credits
        .list("cast")
        .iter()
        .map(|c| Person {
            id: c.i("id").unwrap_or(0),
            name: c.s("name").into(),
            role: c.s("character").into(),
            face: c.s("profile_path").into(),
            department: "Acting".into(),
            order: c.i("order").unwrap_or(999),
        })
        .collect();
    let crew: Vec<Person> = credits
        .list("crew")
        .iter()
        .map(|c| Person {
            id: c.i("id").unwrap_or(0),
            name: c.s("name").into(),
            role: c.s("job").into(),
            face: c.s("profile_path").into(),
            department: c.s("department").into(),
            order: 0,
        })
        .collect();
    let trailer = pick_trailer(v.at("videos").list("results"));
    let images = v.at("images");
    let stills: Vec<String> = images.list("backdrops").iter().map(|b| b.s("file_path").to_string()).filter(|p| !p.is_empty()).collect();
    let posters: Vec<String> = images.list("posters").iter().map(|b| b.s("file_path").to_string()).filter(|p| !p.is_empty()).collect();
    let mut like_this = films(v.at("recommendations"));
    if like_this.len() < 6 {
        for s in films(v.at("similar")) {
            if !like_this.iter().any(|x| x.id == s.id) {
                like_this.push(s);
            }
        }
    }
    let col = v.at("belongs_to_collection");
    let collection = col
        .i("id")
        .map(|id| (id, col.s("name").to_string(), col.s("poster_path").to_string(), col.s("backdrop_path").to_string()));
    let reviews = v
        .at("reviews")
        .list("results")
        .iter()
        .map(|r| Review {
            author: if r.at("author_details").s("name").is_empty() { r.s("author").to_string() } else { r.at("author_details").s("name").to_string() },
            rating: r.at("author_details").f("rating").unwrap_or(0.0),
            text: r.s("content").trim().to_string(),
            at: r.s("created_at").get(..10).unwrap_or("").to_string(),
            url: r.s("url").to_string(),
        })
        .collect();
    Details {
        runtime: v.i("runtime").unwrap_or(0),
        tagline: v.s("tagline").trim().to_string(),
        status: v.s("status").to_string(),
        genres: v.list("genres").iter().map(|g| (g.i("id").unwrap_or(0), g.s("name").to_string())).collect(),
        budget: v.i("budget").unwrap_or(0),
        revenue: v.i("revenue").unwrap_or(0),
        companies: v
            .list("production_companies")
            .iter()
            .map(|c| (c.i("id").unwrap_or(0), c.s("name").to_string(), c.s("logo_path").to_string()))
            .collect(),
        countries: v.list("production_countries").iter().map(|c| c.s("name").to_string()).filter(|s| !s.is_empty()).collect(),
        languages: v
            .list("spoken_languages")
            .iter()
            .map(|c| if c.s("english_name").is_empty() { c.s("name") } else { c.s("english_name") }.to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        collection,
        imdb: if v.s("imdb_id").is_empty() { v.at("external_ids").s("imdb_id") } else { v.s("imdb_id") }.to_string(),
        wikidata: v.at("external_ids").s("wikidata_id").to_string(),
        homepage: v.s("homepage").to_string(),
        cast,
        crew,
        keywords: v.at("keywords").list("keywords").iter().map(|k| (k.i("id").unwrap_or(0), k.s("name").to_string())).collect(),
        trailer,
        stills,
        posters,
        like_this,
        reviews_total: v.at("reviews").i("total_results").unwrap_or(0),
        reviews,
        releases: v.at("release_dates").clone(),
        providers: v.at("watch/providers").at("results").clone(),
        film: f,
    }
}

/// The trailer to offer: an official one in English on YouTube first.
pub fn pick_trailer(videos: &[Value]) -> Option<(String, String)> {
    let yt: Vec<&Value> = videos.iter().filter(|x| x.s("site") == "YouTube" && !x.s("key").is_empty()).collect();
    let score = |x: &Value| -> i32 {
        let mut s = 0;
        if x.s("type") == "Trailer" {
            s += 8;
        } else if x.s("type") == "Teaser" {
            s += 4;
        }
        if x.b("official") {
            s += 2;
        }
        if x.s("iso_639_1") == "en" {
            s += 1;
        }
        s
    };
    yt.into_iter().filter(|x| matches!(x.s("type"), "Trailer" | "Teaser")).max_by_key(|x| score(x)).map(|x| (x.s("key").to_string(), x.s("name").to_string()))
}

/// The people who made it, by the job that names them on a poster.
pub fn makers(crew: &[Person], job: &str) -> Vec<Person> {
    let mut seen = std::collections::HashSet::new();
    crew.iter().filter(|c| c.role == job && seen.insert(c.id)).cloned().collect()
}

pub fn directors(crew: &[Person]) -> String {
    names(&makers(crew, "Director"))
}

/// "A", "A and B", "A, B and C".
pub fn names(people: &[Person]) -> String {
    let n: Vec<&str> = people.iter().map(|p| p.name.as_str()).collect();
    match n.len() {
        0 => String::new(),
        1 => n[0].to_string(),
        _ => format!("{} and {}", n[..n.len() - 1].join(", "), n[n.len() - 1]),
    }
}

/// The end credits: a role, and who did it, in the order credits run.
pub fn credit_lines(crew: &[Person]) -> Vec<(String, Vec<Person>)> {
    const ORDER: [(&str, &[&str]); 12] = [
        ("Directed by", &["Director"]),
        ("Written by", &["Screenplay", "Writer", "Story", "Novel", "Author"]),
        ("Produced by", &["Producer"]),
        ("Executive producers", &["Executive Producer"]),
        ("Director of photography", &["Director of Photography", "Cinematography"]),
        ("Edited by", &["Editor"]),
        ("Music by", &["Original Music Composer", "Music", "Composer"]),
        ("Production design", &["Production Design"]),
        ("Art direction", &["Art Direction"]),
        ("Costume design", &["Costume Design"]),
        ("Casting", &["Casting"]),
        ("Sound", &["Sound Designer", "Supervising Sound Editor", "Sound Re-Recording Mixer"]),
    ];
    let mut out = Vec::new();
    for (label, jobs) in ORDER {
        let mut seen = std::collections::HashSet::new();
        let people: Vec<Person> = crew.iter().filter(|c| jobs.contains(&c.role.as_str()) && seen.insert(c.id)).take(6).cloned().collect();
        if !people.is_empty() {
            out.push((label.to_string(), people));
        }
    }
    out
}

/// The certificate and the release date in a country ("PG-13", "2023-07-21").
pub fn certificate(releases: &Value, region: &str) -> (String, String) {
    for r in releases.list("results") {
        if r.s("iso_3166_1") != region {
            continue;
        }
        let dates = r.list("release_dates");
        // theatrical first (3, then 2), else whatever comes first
        let pick = dates
            .iter()
            .filter(|d| !d.s("certification").is_empty())
            .min_by_key(|d| match d.i("type").unwrap_or(9) {
                3 => 0,
                2 => 1,
                t => t + 2,
            })
            .or_else(|| dates.first());
        if let Some(d) = pick {
            return (d.s("certification").to_string(), d.s("release_date").get(..10).unwrap_or("").to_string());
        }
    }
    (String::new(), String::new())
}

/// The days a film comes out in a country, of the given kinds (2 a few
/// cinemas, 3 cinemas, 4 digital, 5 disc). `None`: TMDB has no dates for that
/// country at all (so the film's own date is the best guess).
pub fn regional_dates(releases: &Value, region: &str, kinds: &[i64]) -> Option<Vec<NaiveDate>> {
    let r = releases.list("results").iter().find(|r| r.s("iso_3166_1") == region)?;
    let mut out: Vec<NaiveDate> = r
        .list("release_dates")
        .iter()
        .filter(|d| kinds.contains(&d.i("type").unwrap_or(0)))
        .filter_map(|d| NaiveDate::parse_from_str(d.s("release_date").get(..10)?, "%Y-%m-%d").ok())
        .collect();
    out.sort();
    out.dedup();
    Some(out)
}

/// How each kind of release went in a country, for the details: (kind, date).
pub fn release_kinds(releases: &Value, region: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for r in releases.list("results") {
        if r.s("iso_3166_1") != region {
            continue;
        }
        for d in r.list("release_dates") {
            let kind = match d.i("type").unwrap_or(0) {
                1 => "Premiere",
                2 => "In a few cinemas",
                3 => "In cinemas",
                4 => "Digital",
                5 => "On disc",
                6 => "On television",
                _ => continue,
            };
            out.push((kind.to_string(), d.s("release_date").get(..10).unwrap_or("").to_string()));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// Where to watch it in a country: (how, service, logo), and the page that lists
/// them (TMDB's, from JustWatch).
pub fn providers(p: &Value, region: &str) -> (Vec<(String, String, String)>, String) {
    let r = p.at(region);
    let mut out = Vec::new();
    for (key, how) in [("flatrate", "Streaming"), ("free", "Free"), ("ads", "Free with ads"), ("rent", "To rent"), ("buy", "To buy")] {
        for x in r.list(key) {
            let name = x.s("provider_name").to_string();
            if !name.is_empty() && !out.iter().any(|(_, n, _): &(String, String, String)| *n == name) {
                out.push((how.to_string(), name, x.s("logo_path").to_string()));
            }
        }
    }
    (out, r.s("link").to_string())
}

// ── words ───────────────────────────────────────────────────────────────────

/// "1h 56m", "48m".
pub fn runtime(minutes: i64) -> String {
    if minutes <= 0 {
        return String::new();
    }
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// When a film of `minutes` started at `now` ends: "22:41", or "00:12 tomorrow".
pub fn ends_at(minutes: f64, now: i64) -> String {
    if minutes <= 0.0 {
        return String::new();
    }
    let start = chrono::Local.timestamp_opt(now, 0).single();
    let end = chrono::Local.timestamp_opt(now + (minutes * 60.0).round() as i64, 0).single();
    match (start, end) {
        (Some(s), Some(e)) => {
            let hm = format!("{:02}:{:02}", e.hour(), e.minute());
            if e.date_naive() != s.date_naive() { format!("{hm} tomorrow") } else { hm }
        }
        _ => String::new(),
    }
}

/// "12 January", or "12 January 2027" when it isn't this year.
pub fn day(date: &str, this_year: i32) -> String {
    let Ok(d) = NaiveDate::parse_from_str(date.get(..10).unwrap_or(""), "%Y-%m-%d") else { return String::new() };
    if d.year() == this_year { d.format("%-d %B").to_string() } else { d.format("%-d %B %Y").to_string() }
}

/// "$1.2 million", "$412 million", "$1.1 billion".
pub fn money(n: i64) -> String {
    if n <= 0 {
        return String::new();
    }
    let f = n as f64;
    if f >= 1e9 {
        format!("${:.1} billion", f / 1e9)
    } else if f >= 1e6 {
        let m = f / 1e6;
        if m >= 100.0 { format!("${m:.0} million") } else { format!("${m:.1} million") }
    } else {
        format!("${}", crate::fmt::grouped(n))
    }
}

/// TMDB's mean, to one place: "7.8".
pub fn vote(v: f64, votes: i64) -> String {
    if v <= 0.0 || votes < 3 { String::new() } else { format!("{v:.1}") }
}

/// A rating out of ten as stars of five, halves allowed: "★★★½".
pub fn stars(r: f64) -> String {
    if r <= 0.0 {
        return String::new();
    }
    let halves = r.round() as i64;
    let mut s = "★".repeat((halves / 2) as usize);
    if halves % 2 == 1 {
        s.push('½');
    }
    s
}

/// The names TMDB gives its film genres (asked once a month; these stand in
/// until then, and for a stand-in TMDB).
pub fn genre_name(id: i64) -> &'static str {
    match id {
        28 => "Action",
        12 => "Adventure",
        16 => "Animation",
        35 => "Comedy",
        80 => "Crime",
        99 => "Documentary",
        18 => "Drama",
        10751 => "Family",
        14 => "Fantasy",
        36 => "History",
        27 => "Horror",
        10402 => "Music",
        9648 => "Mystery",
        10749 => "Romance",
        878 => "Science fiction",
        10770 => "TV film",
        53 => "Thriller",
        10752 => "War",
        37 => "Western",
        _ => "",
    }
}

pub const GENRES: [i64; 19] = [28, 12, 16, 35, 80, 99, 18, 10751, 14, 36, 27, 10402, 9648, 10749, 878, 10770, 53, 10752, 37];

// ── your film files ─────────────────────────────────────────────────────────

/// What a file's name says it is: ("The Apartment", 1960) from
/// "The.Apartment.1960.1080p.BluRay.x264-GRP.mkv" or "The Apartment (1960).mkv".
pub fn name_of_file(name: &str) -> (String, i32) {
    let stem = match name.rfind('.') {
        Some(i) if name.len() - i <= 5 => &name[..i],
        _ => name,
    };
    let spaced: String = stem.chars().map(|c| if c == '.' || c == '_' { ' ' } else { c }).collect();
    let words: Vec<&str> = spaced.split_whitespace().collect();
    // the year is the last 19xx/20xx word that isn't the first (a film can be
    // called "1917" or "2001: A Space Odyssey")
    let year_at = words.iter().enumerate().rev().find(|(i, w)| {
        let w = w.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
        *i > 0 && w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()) && matches!(&w[..2], "19" | "20")
    });
    let (title_words, year) = match year_at {
        Some((i, w)) => (&words[..i], w.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']')).parse().unwrap_or(0)),
        None => {
            // no year: stop at the first word that's about the file, not the film
            let stop = words.iter().position(|w| is_file_word(w)).unwrap_or(words.len());
            (&words[..stop.max(1).min(words.len())], 0)
        }
    };
    let title = title_words.join(" ").trim_matches(|c: char| c == '-' || c == '(' || c == '[' || c.is_whitespace()).to_string();
    (title, year)
}

fn is_file_word(w: &str) -> bool {
    let l = w.to_ascii_lowercase();
    let l = l.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
    matches!(
        l,
        "1080p" | "720p" | "2160p" | "480p" | "4k" | "uhd" | "bluray" | "blu-ray" | "brrip" | "bdrip" | "webrip" | "web-dl" | "web" | "dvdrip" | "hdrip"
            | "x264" | "x265" | "h264" | "h265" | "hevc" | "remux" | "proper" | "repack" | "extended" | "unrated" | "hdr" | "10bit"
    )
}

pub fn is_film_file(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [".mkv", ".mp4", ".m4v", ".avi", ".mov", ".webm", ".ogv", ".wmv", ".mpg", ".mpeg", ".ts"].iter().any(|e| l.ends_with(e))
}

/// Titles compared without case, articles or punctuation.
pub fn same_title(a: &str, b: &str) -> bool {
    let n = |s: &str| -> String {
        let s: String = s.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        let words: Vec<&str> = s.split_whitespace().filter(|w| !matches!(*w, "the" | "a" | "an" | "and")).collect();
        words.join(" ")
    };
    let (x, y) = (n(a), n(b));
    !x.is_empty() && x == y
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn files_say_their_film() {
        assert_eq!(name_of_file("The.Apartment.1960.1080p.BluRay.x264-GRP.mkv"), ("The Apartment".into(), 1960));
        assert_eq!(name_of_file("The Apartment (1960).mkv"), ("The Apartment".into(), 1960));
        assert_eq!(name_of_file("1917.2019.2160p.mkv"), ("1917".into(), 2019));
        assert_eq!(name_of_file("2001 A Space Odyssey (1968) [1080p].mp4"), ("2001 A Space Odyssey".into(), 1968));
        assert_eq!(name_of_file("Nosferatu.mkv"), ("Nosferatu".into(), 0));
        assert_eq!(name_of_file("Metropolis 1080p WEB.mkv"), ("Metropolis".into(), 0));
        assert!(is_film_file("A.mkv") && !is_film_file("A.srt"));
    }

    #[test]
    fn titles_compare_loosely() {
        assert!(same_title("The General", "General"));
        assert!(same_title("Night of the Living Dead", "night of the living dead!"));
        assert!(!same_title("Detour", "The Detour Ahead"));
    }

    #[test]
    fn words_for_numbers() {
        assert_eq!(runtime(116), "1h 56m");
        assert_eq!(runtime(48), "48m");
        assert_eq!(runtime(120), "2h");
        assert_eq!(money(1_200_000), "$1.2 million");
        assert_eq!(money(412_000_000), "$412 million");
        assert_eq!(stars(7.0), "★★★½");
        assert_eq!(stars(10.0), "★★★★★");
        assert_eq!(vote(7.84, 1200), "7.8");
        assert_eq!(vote(7.0, 1), "");
    }

    #[test]
    fn a_film_in_full() {
        let v = json!({
            "id": 284, "title": "The Apartment", "original_title": "The Apartment", "release_date": "1960-06-21",
            "runtime": 125, "tagline": "Movie-wise, there has never been anything like it", "genres": [{"id": 35, "name": "Comedy"}, {"id": 18, "name": "Drama"}],
            "vote_average": 8.2, "vote_count": 2100, "poster_path": "/p.jpg", "backdrop_path": "/b.jpg",
            "belongs_to_collection": null, "imdb_id": "tt0053604",
            "credits": {"cast": [{"id": 1, "name": "Jack Lemmon", "character": "C.C. Baxter", "order": 0}],
                        "crew": [{"id": 2, "name": "Billy Wilder", "job": "Director", "department": "Directing"},
                                 {"id": 2, "name": "Billy Wilder", "job": "Screenplay", "department": "Writing"},
                                 {"id": 3, "name": "I.A.L. Diamond", "job": "Screenplay", "department": "Writing"},
                                 {"id": 2, "name": "Billy Wilder", "job": "Producer", "department": "Production"}]},
            "videos": {"results": [{"key": "k1", "site": "YouTube", "type": "Featurette", "official": true},
                                   {"key": "k2", "site": "YouTube", "type": "Trailer", "official": true, "iso_639_1": "en", "name": "Trailer"}]},
            "release_dates": {"results": [{"iso_3166_1": "US", "release_dates": [{"type": 3, "certification": "", "release_date": "1960-06-15T00:00:00.000Z"},
                                                                                  {"type": 5, "certification": "PG", "release_date": "1998-01-01T00:00:00.000Z"}]}]},
            "watch/providers": {"results": {"US": {"link": "https://www.themoviedb.org/movie/284/watch?locale=US",
                "flatrate": [{"provider_name": "Max", "logo_path": "/m.jpg"}], "rent": [{"provider_name": "Apple TV", "logo_path": "/a.jpg"}]}}},
            "recommendations": {"results": [{"id": 9, "title": "Some Like It Hot", "release_date": "1959-03-18"}]}
        });
        let d = details(&v);
        assert_eq!(d.film.year, "1960");
        assert_eq!(d.film.original, "");
        assert_eq!(directors(&d.crew), "Billy Wilder");
        assert_eq!(d.trailer.as_ref().map(|t| t.0.as_str()), Some("k2"));
        let lines = credit_lines(&d.crew);
        assert_eq!(lines[1].0, "Written by");
        assert_eq!(names(&lines[1].1), "Billy Wilder and I.A.L. Diamond");
        assert_eq!(certificate(&d.releases, "US"), ("PG".into(), "1998-01-01".into()));
        let (p, link) = providers(&d.providers, "US");
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].0, "Streaming");
        assert!(link.contains("/watch"));
        assert_eq!(d.like_this.len(), 1);
    }

    #[test]
    fn ends_at_says_tomorrow_past_midnight() {
        let today = chrono::Local::now().date_naive().and_hms_opt(23, 30, 0).unwrap();
        let t = chrono::Local.from_local_datetime(&today).single().unwrap().timestamp();
        assert_eq!(ends_at(60.0, t), "00:30 tomorrow");
        let early = chrono::Local::now().date_naive().and_hms_opt(20, 0, 0).unwrap();
        let t = chrono::Local.from_local_datetime(&early).single().unwrap().timestamp();
        assert_eq!(ends_at(116.0, t), "21:56");
    }

    #[test]
    fn days_it_comes_out_here() {
        let r = json!({ "results": [
            { "iso_3166_1": "GB", "release_dates": [
                { "type": 1, "release_date": "2026-11-02T00:00:00.000Z" },
                { "type": 3, "release_date": "2026-12-18T00:00:00.000Z", "certification": "15" },
                { "type": 4, "release_date": "2027-02-03T00:00:00.000Z" }
            ]},
            { "iso_3166_1": "US", "release_dates": [{ "type": 3, "release_date": "2026-12-12T00:00:00.000Z" }] }
        ]});
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(regional_dates(&r, "GB", &[2, 3]), Some(vec![d("2026-12-18")]));
        assert_eq!(regional_dates(&r, "GB", &[4, 5]), Some(vec![d("2027-02-03")]));
        assert_eq!(regional_dates(&r, "US", &[4, 5]), Some(vec![]));
        assert_eq!(regional_dates(&r, "FR", &[3]), None);
    }
}
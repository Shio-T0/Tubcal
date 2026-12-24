//! What somebody wants from AniList, out of their own words: "the best romance of
//! 2023 that isn't on my list" becomes the filters Browse has, "something like
//! Mushishi" a title to start from, "what airs tomorrow" two moments. What isn't
//! any of that is a name.

use super::shape;
use chrono::{DateTime, Datelike, Local, TimeZone};
use tubcal_core::ask::{Wish, same};

/// A name, unless what it's about says more.
#[derive(Debug, PartialEq)]
pub enum Plan {
    Titles(Wants),
    /// Something like a title.
    Like(String),
    /// Somebody's works, or a studio's.
    By(String, Wants),
    /// From one moment to another, and how that's called.
    Airing(i64, i64, String),
    /// A name. With what there was besides, when the name turns out to be nobody's.
    Name(String, Option<Wants>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wants {
    pub genres: Vec<String>,
    pub tags: Vec<String>,
    pub formats: Vec<String>,
    pub statuses: Vec<String>,
    pub season: String,
    pub years: Option<(i32, i32)>,
    pub episodes_min: i64,
    pub episodes_max: i64,
    pub country: String,
    /// "0": not on your list.
    pub on_list: String,
    pub sort: String,
    /// Words nothing here stands for.
    pub missed: String,
}

/// AniList's own words for kinds of story.
#[derive(Clone, Debug, Default)]
pub struct Vocabulary {
    pub genres: Vec<String>,
    pub tags: Vec<String>,
}

/// Its genres, for when it can't be asked.
pub const GENRES: [&str; 18] = [
    "Action", "Adventure", "Comedy", "Drama", "Ecchi", "Fantasy", "Horror", "Mahou Shoujo", "Mecha", "Music", "Mystery", "Psychological", "Romance", "Sci-Fi", "Slice of Life", "Sports", "Supernatural", "Thriller",
];

/// What people call them. The long ones first where one is in the other.
const ALSO: [(&str, &str); 45] = [
    ("science fiction", "Sci-Fi"),
    ("scifi", "Sci-Fi"),
    ("rom com", "Romance+Comedy"),
    ("romcom", "Romance+Comedy"),
    ("romantic comedy", "Romance+Comedy"),
    ("romantic comedies", "Romance+Comedy"),
    ("romantic", "Romance"),
    ("love story", "Romance"),
    ("love stories", "Romance"),
    ("magical girl", "Mahou Shoujo"),
    ("comedies", "Comedy"),
    ("funny", "Comedy"),
    ("scary", "Horror"),
    ("fantasies", "Fantasy"),
    ("mysteries", "Mystery"),
    ("sport", "Sports"),
    ("musical", "Music"),
    ("giant robot", "Mecha"),
    ("time travel", "Time Manipulation"),
    ("time loop", "Time Loop"),
    ("soccer", "Football"),
    ("boxing", "Boxing"),
    ("cooking", "Food"),
    ("pirate", "Pirates"),
    ("ghosts", "Ghost"),
    ("vampires", "Vampire"),
    ("zombies", "Zombie"),
    ("witches", "Witch"),
    ("ninjas", "Ninja"),
    ("samurais", "Samurai"),
    ("high school", "School"),
    ("another world", "Isekai"),
    ("post apocalypse", "Post-Apocalyptic"),
    ("dystopia", "Dystopian"),
    ("relaxing", "Iyashikei"),
    ("calming", "Iyashikei"),
    ("cosy", "Iyashikei"),
    ("cozy", "Iyashikei"),
    ("healing", "Iyashikei"),
    ("history", "Historical"),
    ("detectives", "Detective"),
    ("racing", "Cars"),
    ("yokai", "Youkai"),
    ("boys love", "Boys' Love"),
    ("lgbt", "LGBTQ+ Themes"),
];

/// Tags that are everyday words too.
const COMMON: [&str; 12] = ["Go", "Work", "Meta", "Foreign", "Bar", "Flash", "Kids", "Writing", "Rescue", "POV", "Band", "Language Barrier"];

const ENDS: [&str; 11] = ["from", "in", "since", "before", "after", "with", "that", "between", "until", "sorted", "not"];

const DAY: i64 = 86_400;

fn midnight(t: DateTime<Local>) -> i64 {
    t.date_naive().and_hms_opt(0, 0, 0).and_then(|d| Local.from_local_datetime(&d).earliest()).map_or(t.timestamp(), |d| d.timestamp())
}

fn airing(w: &mut Wish, now: DateTime<Local>) -> Option<(i64, i64, String)> {
    let asks = ["airing schedule", "schedule", "airs", "air", "airing", "episodes", "comes out", "come out", "coming out"];
    if !asks.iter().any(|a| w.has(a)) {
        return None;
    }
    let today = midnight(now);
    let mut out = None;
    for (words, from, days) in [("today", 0, 1), ("tonight", 0, 1), ("day after tomorrow", 2, 1), ("tomorrow", 1, 1), ("this week", 0, 7), ("next 7 days", 0, 7), ("next week", 7, 7), ("this weekend", (5 - now.weekday().num_days_from_monday() as i64).max(0), 2)] {
        if w.take(words) {
            out = Some((today + from * DAY, today + (from + days) * DAY, words.to_string()));
            break;
        }
    }
    if out.is_none() {
        for (i, day) in ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"].iter().enumerate() {
            if w.take(day) {
                let from = (i as i64 - now.weekday().num_days_from_monday() as i64).rem_euclid(7);
                out = Some((today + from * DAY, today + (from + 1) * DAY, format!("on {}{}", day[..1].to_uppercase(), &day[1..])));
                break;
            }
        }
    }
    if out.is_none() && w.has("schedule") {
        out = Some((today, today + 7 * DAY, "this week".into()));
    }
    out
}

/// The season a word stands for: the one that comes next if it's next, else the
/// latest there was.
fn season_near(season: &str, now: DateTime<Local>) -> i32 {
    let (s, y) = shape::season_of(now.month(), now.year());
    let order = ["WINTER", "SPRING", "SUMMER", "FALL"];
    let at = |s: &str| order.iter().position(|o| *o == s).unwrap_or(0);
    let (next, year) = shape::step_season(s, y, 1);
    if next == season {
        return year;
    }
    if at(season) <= at(s) { y } else { y - 1 }
}

fn wants(w: &mut Wish, v: &Vocabulary, now: DateTime<Local>) -> Wants {
    let mut out = Wants::default();
    if w.any(&["not on my list", "isn't on my list", "not in my list", "haven't seen", "haven't watched", "have not seen", "new to me", "don't have on my list"]) {
        out.on_list = "0".into();
    }
    // when
    let (s, y) = shape::season_of(now.month(), now.year());
    for (words, by) in [("this season", 0), ("current season", 0), ("of the season", 0), ("next season", 1), ("last season", -1), ("previous season", -1)] {
        if w.take(words) {
            let (s, y) = shape::step_season(s, y, by);
            (out.season, out.years) = (s.into(), Some((y, y)));
            break;
        }
    }
    if out.season.is_empty() {
        for (word, s) in [("winter", "WINTER"), ("spring", "SPRING"), ("summer", "SUMMER"), ("fall", "FALL"), ("autumn", "FALL")] {
            if w.take(word) {
                out.season = s.into();
                w.take("season");
                break;
            }
        }
        out.years = w.years(now.year());
        if !out.season.is_empty() && out.years.is_none() {
            let y = season_near(&out.season, now);
            out.years = Some((y, y));
        }
    }
    // how far it is
    for (words, s) in [
        ("airing right now", "RELEASING"),
        ("airing now", "RELEASING"),
        ("currently airing", "RELEASING"),
        ("still airing", "RELEASING"),
        ("ongoing", "RELEASING"),
        ("airing", "RELEASING"),
        ("not out yet", "NOT_YET_RELEASED"),
        ("coming out", "NOT_YET_RELEASED"),
        ("coming soon", "NOT_YET_RELEASED"),
        ("upcoming", "NOT_YET_RELEASED"),
        ("announced", "NOT_YET_RELEASED"),
        ("finished", "FINISHED"),
        ("completed", "FINISHED"),
    ] {
        if w.take(words) {
            out.statuses = vec![s.into()];
            break;
        }
    }
    // how long
    for (words, lo, hi) in [("one cour", 2, 13), ("long running", 50, 0)] {
        if w.take(words) {
            (out.episodes_min, out.episodes_max) = (lo, hi);
        }
    }
    for (lead, over) in [("fewer than", false), ("less than", false), ("under", false), ("at most", false), ("up to", false), ("more than", true), ("over", true), ("at least", true)] {
        if let Some(n) = (1..=200).find(|n| ["episodes", "episode", "eps"].iter().any(|e| w.has(&format!("{lead} {n} {e}")))) {
            w.any(&[&format!("{lead} {n} episodes"), &format!("{lead} {n} eps")]);
            match (over, lead) {
                (false, "at most" | "up to") => out.episodes_max = n,
                (false, _) => out.episodes_max = n - 1,
                (true, "at least") => out.episodes_min = n,
                (true, _) => out.episodes_min = n + 1,
            }
            break;
        }
    }
    // in what order
    for (words, s) in [
        ("most popular", "popular"),
        ("best known", "popular"),
        ("popular", "popular"),
        ("famous", "popular"),
        ("highest rated", "score"),
        ("highest scored", "score"),
        ("highest scoring", "score"),
        ("best rated", "score"),
        ("top rated", "score"),
        ("best", "score"),
        ("top", "score"),
        ("greatest", "score"),
        ("masterpieces", "score"),
        ("trending", "trending"),
        ("right now", "trending"),
        ("most loved", "favourites"),
        ("newest", "newest"),
        ("latest", "newest"),
        ("most recent", "newest"),
        ("recent", "newest"),
        ("new", "newest"),
        ("oldest", "oldest"),
    ] {
        if w.take(words) && out.sort.is_empty() {
            out.sort = s.into();
        }
    }
    // what it's about: the longest names first, "Slice of Life" before "Life"
    let is_genre = |g: &str| if v.genres.is_empty() { GENRES.contains(&g) } else { v.genres.iter().any(|x| x == g) };
    let mut add = |name: &str| {
        for name in name.split('+') {
            let to = if is_genre(name) { &mut out.genres } else { &mut out.tags };
            if !to.iter().any(|x| x == name) {
                to.push(name.to_string());
            }
        }
    };
    for (words, name) in ALSO {
        if w.take(words) {
            add(name);
        }
    }
    let own: Vec<String> = GENRES.iter().map(|g| g.to_string()).collect();
    let mut all: Vec<&String> = if v.genres.is_empty() { own.iter().collect() } else { v.genres.iter().collect() };
    all.extend(v.tags.iter().filter(|t| !COMMON.contains(&t.as_str())));
    all.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    for name in all {
        if w.take(name) {
            add(name);
        }
    }
    // what it is
    for (words, f) in [("movies", "MOVIE"), ("movie", "MOVIE"), ("films", "MOVIE"), ("film", "MOVIE"), ("ovas", "OVA"), ("ova", "OVA"), ("tv series", "TV"), ("tv shows", "TV"), ("tv", "TV"), ("specials", "SPECIAL")] {
        if w.take(words) && !out.formats.iter().any(|x| x == f) {
            out.formats.push(f.into());
        }
    }
    for (words, c) in [("chinese", "CN"), ("donghua", "CN"), ("korean", "KR"), ("japanese", "JP")] {
        if w.take(words) {
            out.country = c.into();
        }
    }
    out
}

impl Wants {
    pub fn anything(&self) -> bool {
        *self != Wants::default()
    }

    /// As the backend is asked.
    pub fn asked(&self) -> Vec<(&'static str, String)> {
        let sort = if self.sort.is_empty() { "popular" } else { &self.sort };
        let mut q = vec![("sort", sort.to_string())];
        let mut add = |k: &'static str, v: String| {
            if !v.is_empty() && v != "0" {
                q.push((k, v));
            }
        };
        add("genres", self.genres.join(","));
        add("tags", self.tags.join(","));
        add("formats", self.formats.join(","));
        // what isn't out yet has no place among the newest
        add("statuses", if self.statuses.is_empty() && sort == "newest" { "RELEASING,FINISHED".into() } else { self.statuses.join(",") });
        add("season", self.season.clone());
        if let Some((a, b)) = self.years {
            if self.season.is_empty() || a != b {
                add("year_from", a.to_string());
                add("year_to", b.to_string());
            } else {
                // a winter begins in December
                add("season_year", a.to_string());
            }
        }
        add("episodes_min", self.episodes_min.to_string());
        add("episodes_max", self.episodes_max.to_string());
        add("country", self.country.clone());
        if !self.on_list.is_empty() {
            q.push(("on_list", self.on_list.clone()));
        }
        // One Piece has some cooking in it, and isn't about that
        if !self.tags.is_empty() {
            q.push(("tag_rank", "65".into()));
        }
        // three people's favourite isn't the best there is
        q.push(("popularity_min", if matches!(sort, "score" | "newest") { "3000" } else { "1000" }.into()));
        q
    }

    /// "romance, comedy, from 2023, not on your list; the best rated first"
    pub fn said(&self) -> String {
        let mut out: Vec<String> = self.genres.iter().chain(&self.tags).cloned().collect();
        out.extend(self.formats.iter().map(|f| match f.as_str() {
            "MOVIE" => "films".to_string(),
            "SPECIAL" => "specials".into(),
            f => f.into(),
        }));
        if let Some(c) = [("CN", "Chinese"), ("KR", "Korean"), ("JP", "Japanese")].iter().find(|c| c.0 == self.country) {
            out.push(c.1.into());
        }
        out.extend(self.statuses.iter().map(|s| match s.as_str() {
            "RELEASING" => "airing now".to_string(),
            "FINISHED" => "finished".into(),
            _ => "not out yet".into(),
        }));
        if let Some((a, b)) = self.years {
            let years = if a == b {
                a.to_string()
            } else if a <= 1900 {
                format!("until {b}")
            } else if b > Local::now().year() {
                format!("since {a}")
            } else {
                format!("{a} to {b}")
            };
            out.push([shape::season_word(&self.season), &years].join(" ").trim().to_string());
        }
        match (self.episodes_min, self.episodes_max) {
            (0, 0) => {}
            (lo, 0) => out.push(format!("{lo} episodes or more")),
            (0, hi) => out.push(format!("{hi} episodes or fewer")),
            (lo, hi) => out.push(format!("{lo} to {hi} episodes")),
        }
        if self.on_list == "0" {
            out.push("not on the user's list".into());
        }
        let order = match self.sort.as_str() {
            "score" => "the best rated first",
            "trending" => "what's watched most right now first",
            "newest" => "the newest first",
            "oldest" => "the oldest first",
            "favourites" => "the most loved first",
            _ => "the most popular first",
        };
        if out.is_empty() { order.to_string() } else { format!("{}; {order}", out.join(", ")) }
    }

    /// Whether a title is one of these, for a list that can't be asked for them.
    pub fn takes(&self, year: i64, format: &str) -> bool {
        self.years.is_none_or(|(a, b)| (a as i64..=b as i64).contains(&year)) && (self.formats.is_empty() || self.formats.iter().any(|f| f == format))
    }
}

/// Words for anime itself.
const ANIME: [&str; 8] = ["anime series", "anime shows", "anime", "animes", "series", "shows", "titles", "cartoons"];

pub fn plan(words: &str, v: &Vocabulary, now: DateTime<Local>) -> Plan {
    let mut w = Wish::of(words);
    let name = |w: &Wish| {
        let mut w = w.clone();
        // the small words stay: "Attack Titan" is no title
        if w.any(&["anime series", "anime show", "anime"]) && w.rest().is_empty() { String::new() } else { w.name() }
    };
    let whole = name(&w);
    // it's called like a kind of story, and nothing else was said
    let bare = !ANIME.iter().any(|a| w.has(a));
    if let Some(x) = w.after(&["similar to", "in the style of", "reminds of", "something like", "anime like", "shows like", "series like", "films like", "movies like", "like"], &["but", "from", "since", "that", "not"]) {
        return Plan::Like(x);
    }
    if let Some((a, b, said)) = airing(&mut w, now) {
        return Plan::Airing(a, b, said);
    }
    let by = w.after(
        &["directed by", "made by", "produced by", "animated by", "written by", "voiced by", "with the voice of", "with the voice actor", "starring", "music by", "composed by", "from the studio", "by the studio", "from studio", "by studio", "works of", "roles of", "by"],
        &ENDS,
    );
    let mut wants = wants(&mut w, v, now);
    w.any(&ANIME);
    if let Some(x) = by {
        wants.missed = w.rest();
        return Plan::By(x, wants);
    }
    let rest = w.rest();
    if rest.is_empty() && wants.anything() {
        // "Vampire" could be a title: what's of that kind has it too, if it's well known
        let one = bare && wants.genres.len() + wants.tags.len() == 1 && wants == (Wants { genres: wants.genres.clone(), tags: wants.tags.clone(), ..Default::default() });
        if !(one && !wants.genres.iter().chain(&wants.tags).any(|g| same(g, &whole))) {
            return Plan::Titles(wants);
        }
    }
    wants.missed = rest;
    let some = wants.genres.len() + wants.tags.len() > 0 || wants.years.is_some() || !wants.sort.is_empty() || !wants.statuses.is_empty();
    Plan::Name(whole, some.then_some(wants))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(words: &str) -> Plan {
        let v = Vocabulary {
            genres: GENRES.iter().map(|g| g.to_string()).collect(),
            tags: ["Time Manipulation", "School", "Vampire", "Samurai", "Space", "Football", "Iyashikei", "Go", "Work", "Isekai", "Marriage"].iter().map(|s| s.to_string()).collect(),
        };
        // a Wednesday
        plan(words, &v, Local.with_ymd_and_hms(2026, 12, 23, 15, 0, 0).unwrap())
    }
    fn titles(words: &str) -> Wants {
        match at(words) {
            Plan::Titles(w) => w,
            p => panic!("{words}: {p:?}"),
        }
    }

    #[test]
    fn a_wish_becomes_filters() {
        let w = titles("romance anime from 2023");
        assert_eq!((w.genres.as_slice(), w.years), (["Romance".to_string()].as_slice(), Some((2023, 2023))));
        let w = titles("the best sci-fi movies of the 90s about time travel");
        assert_eq!((w.genres[0].as_str(), w.tags[0].as_str(), w.formats[0].as_str(), w.sort.as_str(), w.years), ("Sci-Fi", "Time Manipulation", "MOVIE", "score", Some((1990, 1999))));
        let w = titles("popular romcoms that aren't too long, fewer than 13 episodes".replace("that aren't too long, ", "").as_str());
        assert_eq!((w.genres.join("+"), w.episodes_max), ("Romance+Comedy".into(), 12));
        assert_eq!(titles("relaxing anime not on my list").on_list, "0");
        assert_eq!(titles("top anime").sort, "score");
        assert_eq!(titles("upcoming anime").statuses, ["NOT_YET_RELEASED"]);
    }

    #[test]
    fn seasons_are_the_ones_meant() {
        // December is winter already
        let s = |t: &str| {
            let w = titles(t);
            (w.season, w.years.unwrap().0)
        };
        assert_eq!(s("anime of this season"), ("WINTER".into(), 2027));
        assert_eq!(s("next season's anime".replace("'s", "").as_str()), ("SPRING".into(), 2027));
        assert_eq!(s("winter 2026 anime"), ("WINTER".into(), 2026));
        assert_eq!(s("spring anime"), ("SPRING".into(), 2027));
        assert_eq!(s("autumn anime"), ("FALL".into(), 2026));
        let q = titles("winter 2026 anime").asked();
        assert!(q.contains(&("season_year", "2026".into())) && !q.iter().any(|x| x.0 == "year_from"));
    }

    #[test]
    fn a_name_stays_a_name() {
        for n in ["Frieren", "Space Dandy", "Samurai Champloo", "My Happy Marriage", "Vampire Hunter D", "86"] {
            assert!(matches!(at(n), Plan::Name(x, _) if tubcal_core::ask::fold(n).contains(&tubcal_core::ask::fold(&x))), "{n}: {:?}", at(n));
        }
        // nothing by that name: there's still the rest of it
        assert!(matches!(at("romance anime with penguins"), Plan::Name(_, Some(w)) if w.missed == "penguins" && w.genres == ["Romance"]));
    }

    #[test]
    fn whose_and_like_what() {
        assert!(matches!(at("anime by the studio MAPPA since 2020"), Plan::By(n, w) if n == "MAPPA" && w.years == Some((2020, 2027))));
        assert!(matches!(at("films directed by Hayao Miyazaki"), Plan::By(n, w) if n == "Hayao Miyazaki" && w.formats == ["MOVIE"]));
        assert_eq!(at("something like Mushishi"), Plan::Like("Mushishi".into()));
        assert_eq!(at("anime similar to Attack on Titan"), Plan::Like("Attack on Titan".into()));
    }

    #[test]
    fn what_airs_when() {
        let Plan::Airing(a, b, said) = at("what airs tomorrow") else { panic!() };
        assert_eq!((b - a, said.as_str()), (DAY, "tomorrow"));
        assert_eq!(Local.timestamp_opt(a, 0).unwrap().day(), 24);
        let Plan::Airing(a, _, _) = at("anime airing on Friday") else { panic!() };
        assert_eq!(Local.timestamp_opt(a, 0).unwrap().day(), 25);
        // "airing" alone is what's on now
        assert_eq!(titles("anime airing now").statuses, ["RELEASING"]);
    }

    #[test]
    fn it_says_what_was_asked() {
        assert_eq!(titles("best romance anime from 2023").said(), "Romance, 2023; the best rated first");
        assert_eq!(titles("winter 2026 anime").said(), "Winter 2026; the most popular first");
    }
}

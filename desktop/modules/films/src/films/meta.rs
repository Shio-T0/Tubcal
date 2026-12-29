//! What a Stremio add-on says of a film or a series, read into plain shapes.
//! Everything here was written by somebody else's server: words are cleaned and
//! cut, pictures are only taken from public HTTPS addresses, and what doesn't
//! make sense is left out. Nothing here asks for anything.

use crate::api::Get;
use chrono::{DateTime, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// The two kinds the room shows. Add-ons have others (channels, live TV).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Movie,
    Series,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Movie => "movie",
            Kind::Series => "series",
        }
    }

    pub fn of(s: &str) -> Option<Self> {
        match s {
            "movie" => Some(Kind::Movie),
            "series" => Some(Kind::Series),
            _ => None,
        }
    }
}

/// What a title is known by everywhere in the room: "movie:tt0047478".
pub fn key(kind: Kind, id: &str) -> String {
    format!("{}:{id}", kind.word())
}

/// A key taken apart. An id can hold colons of its own ("kitsu:1").
pub fn parts(key: &str) -> Option<(Kind, &str)> {
    let (kind, id) = key.split_once(':')?;
    Some((Kind::of(kind)?, id)).filter(|(_, id)| fit(id))
}

/// An id that can be asked for, written down and put in a route.
pub fn fit(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && !id.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Words without line breaks, control signs or signs that turn the writing round.
/// Some catalogues write "O&apos;Dea".
pub fn clean(s: &str, most: usize) -> String {
    let said = if s.contains('&') {
        let some = [("&apos;", "'"), ("&#39;", "'"), ("&#x27;", "'"), ("&quot;", "\""), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&amp;", "&")];
        some.iter().fold(s.to_string(), |s, (sign, is)| s.replace(sign, is))
    } else {
        s.to_string()
    };
    let plain: String = said
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .collect();
    let plain = plain.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if plain.chars().count() <= most { plain } else { plain.chars().take(most.saturating_sub(1)).collect::<String>().trim_end().to_string() + "…" }
}

fn picture(v: &Value, name: &str) -> String {
    tubcal_core::backend::public_media_url(v.s(name)).map(String::from).unwrap_or_default()
}

/// A film or a series: a line of a catalogue has some of it, its page all of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Title {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    /// "1954", "2011–2019", "2022–"
    pub year: String,
    pub poster: String,
    pub still: String,
    pub logo: String,
    pub overview: String,
    pub genres: Vec<String>,
    pub minutes: i64,
    /// IMDb's, out of ten; 0 when it isn't known.
    pub score: f64,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    pub writers: Vec<String>,
    pub country: String,
    pub awards: String,
    /// YouTube's id.
    pub trailer: String,
    /// It's still being made.
    pub going: bool,
    /// When it came out, in unix seconds; 0 when nobody says.
    pub released: i64,
    pub episodes: Vec<Episode>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Episode {
    /// What streams are asked for by: "tt0944947:1:2".
    pub id: String,
    /// 0: the specials.
    pub season: i64,
    pub number: i64,
    pub name: String,
    pub overview: String,
    pub still: String,
    /// In unix seconds; 0 when nobody says.
    pub released: i64,
}

impl Title {
    pub fn key(&self) -> String {
        key(self.kind, &self.id)
    }

    /// The number IMDb knows it by.
    pub fn imdb(&self) -> Option<&str> {
        imdb(&self.id)
    }

    /// The seasons there are, the specials last.
    pub fn seasons(&self) -> Vec<i64> {
        let mut all: Vec<i64> = Vec::new();
        for e in &self.episodes {
            if !all.contains(&e.season) {
                all.push(e.season);
            }
        }
        all
    }
}

pub fn imdb(id: &str) -> Option<&str> {
    let n = id.strip_prefix("tt")?;
    ((7..=10).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// "142 min", "2h 22min", "1h30", "45".
pub fn minutes(s: &str) -> i64 {
    let (mut total, mut n, mut any, mut hours) = (0i64, 0i64, false, false);
    for c in s.chars().take(24) {
        if let Some(d) = c.to_digit(10) {
            n = (n * 10 + i64::from(d)).min(100_000);
            any = true;
        } else if any && (c == 'h' || c == 'H') {
            total += n * 60;
            (n, any, hours) = (0, false, true);
        } else if any && (c == 'm' || c == 'M') {
            return Some(total + n).filter(|m| *m < 3000).unwrap_or(0);
        }
    }
    if any && (hours || n > 0) {
        total += n;
    }
    if total < 3000 { total } else { 0 }
}

/// A moment, or a day on its own.
pub fn when(s: &str) -> i64 {
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return t.timestamp();
    }
    s.get(..10).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).and_then(|d| d.and_hms_opt(0, 0, 0)).map(|t| t.and_utc().timestamp()).unwrap_or(0)
}

/// "2011-2019" and "2022-" with the dash that belongs there.
fn years(v: &Value) -> String {
    let said = match (v.s("releaseInfo"), v.s("year")) {
        ("", "") => v.i("releaseInfo").or_else(|| v.i("year")).map(|y| y.to_string()).unwrap_or_default(),
        ("", y) => y.to_string(),
        (r, _) => r.to_string(),
    };
    let said = clean(&said, 20).replace(['-', '—'], "–").replace(' ', "");
    let ok = said.chars().all(|c| c.is_ascii_digit() || c == '–') && said.chars().take(4).filter(char::is_ascii_digit).count() == 4;
    if ok {
        return said;
    }
    v.s("released").get(..4).filter(|y| y.bytes().all(|b| b.is_ascii_digit())).unwrap_or_default().to_string()
}

/// Names, whether they came as a list, as one line, or as links of that kind.
fn names(v: &Value, field: &str, link: &str, most: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let s = clean(s, 80);
        if !s.is_empty() && !out.contains(&s) && out.len() < most {
            out.push(s);
        }
    };
    v.list(field).iter().filter_map(Value::as_str).for_each(&mut add);
    v.s(field).split(',').for_each(&mut add);
    v.list("links").iter().filter(|l| l.s("category").eq_ignore_ascii_case(link)).for_each(|l| add(l.s("name")));
    out
}

fn number(v: &Value, field: &str) -> Option<i64> {
    v.i(field).or_else(|| v.s(field).trim().parse().ok())
}

fn trailer(v: &Value) -> String {
    let listed = v.list("trailers").iter().map(|t| t.s("source"));
    let streams = v.list("trailerStreams").iter().map(|t| t.s("ytId"));
    let id = |s: &&str| s.len() == 11 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    listed.chain(streams).find(id).unwrap_or_default().to_string()
}

/// A line of a catalogue, or the whole of a title's page. None: it isn't one the
/// room can show. `kind` is what was asked for, when the answer doesn't say.
pub fn title(v: &Value, kind: Kind) -> Option<Title> {
    let kind = match v.s("type") {
        "" => kind,
        "anime" => Kind::Series,
        other => Kind::of(other)?,
    };
    let id = [v.s("id"), v.s("imdb_id")].into_iter().find(|s| fit(s))?.to_string();
    let name = clean(v.s("name"), 200);
    if name.is_empty() || v.at("behaviorHints").b("adult") {
        return None;
    }
    let score = v.f("imdbRating").or_else(|| v.s("imdbRating").trim().parse().ok()).filter(|s| (0.1..=10.0).contains(s)).unwrap_or(0.0);
    let mut genres = names(v, "genres", "genres", 12);
    if genres.is_empty() {
        genres = names(v, "genre", "genres", 12);
    }
    Some(Title {
        kind,
        id,
        name,
        year: years(v),
        poster: picture(v, "poster"),
        still: picture(v, "background"),
        logo: picture(v, "logo"),
        overview: clean(v.s("description"), 4000),
        genres,
        minutes: minutes(v.s("runtime")),
        score,
        cast: names(v, "cast", "cast", 24),
        directors: names(v, "director", "directors", 8),
        writers: names(v, "writer", "writers", 8),
        country: clean(v.s("country"), 120),
        awards: clean(v.s("awards"), 200),
        trailer: trailer(v),
        going: matches!(v.s("status").to_ascii_lowercase().as_str(), "continuing" | "returning series" | "ongoing"),
        released: when(v.s("released")),
        episodes: if kind == Kind::Series { episodes(v.list("videos")) } else { Vec::new() },
    })
}

/// A series' episodes in the order they're watched: season after season, each
/// once, the specials at the end.
pub fn episodes(videos: &[Value]) -> Vec<Episode> {
    let mut seen = HashSet::new();
    let mut out: Vec<Episode> = videos
        .iter()
        .take(6000)
        .filter_map(|v| {
            let id = v.s("id");
            let season = number(v, "season").unwrap_or(1);
            let number = number(v, "episode").or_else(|| number(v, "number"))?;
            if !fit(id) || !(0..=3000).contains(&season) || !(0..=20_000).contains(&number) || !seen.insert(id.to_string()) {
                return None;
            }
            let said = [v.s("name"), v.s("title")].into_iter().map(|s| clean(s, 200)).find(|s| !s.is_empty()).unwrap_or_default();
            // "Episode 4" says no more than its number does
            let name = if said.to_lowercase() == format!("episode {number}") { String::new() } else { said };
            let released = [v.s("released"), v.s("firstAired")].into_iter().map(when).find(|t| *t != 0).unwrap_or(0);
            let overview = [v.s("overview"), v.s("description")].into_iter().map(|s| clean(s, 1200)).find(|s| !s.is_empty()).unwrap_or_default();
            Some(Episode { id: id.into(), season, number, name, overview, still: picture(v, "thumbnail"), released })
        })
        .collect();
    out.sort_by_key(|e| (e.season == 0, e.season, e.number));
    out
}

/// It's out, or nobody says when it was.
pub fn out(e: &Episode, now: i64) -> bool {
    e.released <= now
}

/// The episode to watch now: the one after the last you've seen, once it's out.
/// One you skipped on the way isn't gone back to, and the specials are watched
/// only when they're chosen.
pub fn next<'a>(episodes: &'a [Episode], seen: &dyn Fn(&str) -> bool, now: i64) -> Option<&'a Episode> {
    let all: Vec<&Episode> = episodes.iter().filter(|e| e.season > 0).collect();
    let from = all.iter().rposition(|e| seen(&e.id)).map_or(0, |i| i + 1);
    all.get(from).copied().filter(|e| out(e, now))
}

/// What follows an episode by itself, if it's out.
pub fn after<'a>(episodes: &'a [Episode], id: &str, now: i64) -> Option<&'a Episode> {
    let i = episodes.iter().position(|e| e.id == id)?;
    let e = episodes.get(i + 1)?;
    // the last episode isn't followed by a special
    ((e.season == 0) == (episodes[i].season == 0) && out(e, now)).then_some(e)
}

/// The first one that isn't out yet and has a day.
pub fn coming(episodes: &[Episode], now: i64) -> Option<&Episode> {
    episodes.iter().filter(|e| e.season > 0 && e.released > now).min_by_key(|e| e.released)
}

/// "S2 E5", as short as it's still clear.
pub fn place(e: &Episode) -> String {
    if e.season == 0 { format!("Special {}", e.number) } else { format!("S{} E{}", e.season, e.number) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn series() -> Vec<Episode> {
        episodes(&[
            json!({ "id": "tt1:0:1", "season": 0, "episode": 1, "name": "Behind it", "released": "2020-01-01T00:00:00.000Z" }),
            json!({ "id": "tt1:2:1", "season": 2, "number": 1, "name": "Back", "firstAired": "2021-01-01T00:00:00.000Z" }),
            json!({ "id": "tt1:1:2", "season": 1, "episode": 2, "title": "Episode 2", "released": "2020-01-09" }),
            json!({ "id": "tt1:1:1", "season": 1, "episode": 1, "name": "First\n one", "released": "2020-01-02T01:00:00.000Z" }),
            json!({ "id": "tt1:1:1", "season": 1, "episode": 1, "name": "Again" }),
            json!({ "id": "tt1:2:2", "season": 2, "episode": 2, "released": "2999-01-01T00:00:00.000Z" }),
            json!({ "id": "bad id", "season": 1, "episode": 3 }),
            json!({ "id": "tt1:1:9", "season": 1 }),
        ])
    }

    #[test]
    fn words_come_without_a_page_s_signs() {
        assert_eq!(clean("Judith O&apos;Dea", 80), "Judith O'Dea");
        assert_eq!(clean("Fast &amp; Furious\n  6", 80), "Fast & Furious 6");
        assert_eq!(clean("R&D", 80), "R&D");
    }

    #[test]
    fn keys_are_taken_apart_as_they_were_put_together() {
        assert_eq!(parts(&key(Kind::Series, "kitsu:12")), Some((Kind::Series, "kitsu:12")));
        for bad in ["tt0047478", "channel:abc", "movie:", "movie:a b", "movie:a\nb"] {
            assert!(parts(bad).is_none(), "{bad:?}");
        }
        assert_eq!(imdb("tt0047478"), Some("tt0047478"));
        assert!(imdb("tt00").is_none() && imdb("kitsu:12").is_none() && imdb("tt0047478:1:1").is_none());
    }

    #[test]
    fn a_line_of_a_catalogue_is_read_and_cleaned() {
        let t = title(
            &json!({
                "id": "tt0047478", "type": "movie", "name": "Seven\u{202e} Samurai ", "releaseInfo": "1954", "imdbRating": "8.6", "runtime": "207 min",
                "poster": "https://images.metahub.space/poster/small/tt0047478/img", "background": "http://127.0.0.1/x", "genres": ["Action", "Drama", "Action"],
                "director": ["Akira Kurosawa"], "links": [{ "category": "Cast", "name": "Toshirô Mifune", "url": "stremio:///search?search=x" }],
                "trailers": [{ "source": "not an id", "type": "Trailer" }], "trailerStreams": [{ "ytId": "wJ1TOratCTo" }],
            }),
            Kind::Series,
        )
        .unwrap();
        assert_eq!((t.kind, t.name.as_str(), t.year.as_str(), t.minutes, t.score), (Kind::Movie, "Seven Samurai", "1954", 207, 8.6));
        assert!(t.poster.starts_with("https://images.metahub.space/") && t.still.is_empty(), "a private address isn't a picture");
        assert_eq!((t.genres.len(), t.cast.as_slice(), t.trailer.as_str()), (2, &["Toshirô Mifune".to_string()][..], "wJ1TOratCTo"));
        assert!(title(&json!({ "id": "x", "type": "channel", "name": "A channel" }), Kind::Movie).is_none());
        assert!(title(&json!({ "id": "x", "name": " " }), Kind::Movie).is_none());
    }

    #[test]
    fn years_and_lengths_come_in_many_ways() {
        let year = |v: Value| years(&v);
        assert_eq!(year(json!({ "releaseInfo": "2011-2019" })), "2011–2019");
        assert_eq!(year(json!({ "releaseInfo": "2022-" })), "2022–");
        assert_eq!(year(json!({ "releaseInfo": 1999 })), "1999");
        assert_eq!(year(json!({ "releaseInfo": "soon", "released": "2027-05-01T00:00:00.000Z" })), "2027");
        assert_eq!(year(json!({})), "");
        for (said, meant) in [("142 min", 142), ("2h 22min", 142), ("1h30", 90), ("2h", 120), ("45", 45), ("", 0), ("N/A", 0), ("99999999999 min", 0)] {
            assert_eq!(minutes(said), meant, "{said}");
        }
    }

    #[test]
    fn episodes_stand_in_the_order_they_are_watched() {
        let all = series();
        let ids: Vec<_> = all.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["tt1:1:1", "tt1:1:2", "tt1:2:1", "tt1:2:2", "tt1:0:1"]);
        assert_eq!((all[0].name.as_str(), all[1].name.as_str()), ("First one", ""));
        assert_eq!((place(&all[2]), place(&all[4])), ("S2 E1".into(), "Special 1".into()));
        let t = Title { episodes: all, ..Default::default() };
        assert_eq!(t.seasons(), [1, 2, 0]);
    }

    #[test]
    fn the_next_episode_is_the_one_after_the_last_you_saw() {
        let all = series();
        let now = when("2026-01-01");
        let next = |seen: &[&str]| next(&all, &|id| seen.contains(&id), now).map(|e| e.id.clone());
        assert_eq!(next(&[]).as_deref(), Some("tt1:1:1"));
        assert_eq!(next(&["tt1:1:1"]).as_deref(), Some("tt1:1:2"));
        assert_eq!(next(&["tt1:1:2"]).as_deref(), Some("tt1:2:1"), "one that was skipped isn't gone back to");
        assert_eq!(next(&["tt1:0:1"]).as_deref(), Some("tt1:1:1"), "a special doesn't count");
        assert_eq!(next(&["tt1:2:1"]), None, "the one after it isn't out yet");
        assert_eq!(after(&all, "tt1:1:2", now).unwrap().id, "tt1:2:1");
        assert!(after(&all, "tt1:2:1", now).is_none() && after(&all, "tt1:2:2", i64::MAX).is_none());
        assert_eq!(coming(&all, now).unwrap().id, "tt1:2:2");
    }
}

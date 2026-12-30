//! Manga from the shared AniList client: your lists, a title with all that's known of it,
//! and what there is to read. A book of a source is the title that has its name.

use super::model::{Card, Kind, mostly_cjk};
use crate::api::{api, query};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Entry {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub progress: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Link {
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub url: String,
}

/// Somebody who made it, or somebody in it.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Person {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub native: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Tag {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub rank: i64,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Ranking {
    #[serde(default)]
    pub rank: i64,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default, rename = "allTime")]
    pub all_time: Option<bool>,
}

/// Another title and how it belongs to this one.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Near {
    #[serde(default)]
    pub relation: String,
    pub media: Media,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Media {
    pub id: i64,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_romaji: Option<String>,
    #[serde(default)]
    pub title_native: Option<String>,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub chapters: Option<i64>,
    #[serde(default)]
    pub volumes: Option<i64>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub score: Option<i64>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub adult: bool,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub authors: Vec<Person>,
    #[serde(default)]
    pub entry: Option<Entry>,
    /// ANIME for what's in a title's relations.
    #[serde(default, rename = "type")]
    pub what: String,
    // the rest is only there for a title asked for by itself
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub start_date: Option<String>,
    /// The first of a month (and January) may only stand for what isn't known.
    #[serde(default)]
    pub start_month: bool,
    #[serde(default)]
    pub end_date: Option<String>,
    #[serde(default)]
    pub end_month: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub popularity: Option<i64>,
    #[serde(default)]
    pub site_url: Option<String>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub rankings: Vec<Ranking>,
    #[serde(default)]
    pub characters: Vec<Person>,
    #[serde(default)]
    pub staff: Vec<Person>,
    #[serde(default)]
    pub relations: Vec<Near>,
    #[serde(default)]
    pub recommendations: Vec<Near>,
}

impl Media {
    pub fn key(&self) -> String {
        format!("anilist:{}", self.id)
    }

    /// A webtoon is what's drawn for a phone: Korean and Chinese titles, unless they were
    /// printed (their source then says how its pages go).
    pub fn kind(&self) -> Kind {
        if self.format.as_deref() == Some("NOVEL") {
            return Kind::Novel;
        }
        let webtoon_link = self.links.iter().any(|l| l.site.eq_ignore_ascii_case("WEBTOON"));
        if webtoon_link || matches!(self.country.as_deref(), Some("KR") | Some("CN")) { Kind::Webtoon } else { Kind::Manga }
    }

    /// The title's own facts, for a list and for what's kept of it.
    pub fn card(&self) -> Card {
        Card { key: self.key(), title: self.title.clone(), native: self.native(), author: self.author_line(), cover: self.cover(), kind: self.kind(), line: String::new(), adult: self.adult }
    }

    pub fn finished(&self) -> bool {
        matches!(self.status.as_deref(), Some("FINISHED" | "CANCELLED"))
    }

    pub fn cover(&self) -> String {
        self.cover.clone().unwrap_or_default()
    }

    pub fn native(&self) -> String {
        self.title_native.clone().unwrap_or_default()
    }

    /// Every name it goes by, for matching.
    pub fn names(&self) -> Vec<String> {
        let mut out = vec![self.title.clone()];
        out.extend(self.title_romaji.clone());
        out.extend(self.title_native.clone());
        out.extend(self.synonyms.iter().cloned());
        out.into_iter().filter(|s| !s.trim().is_empty()).collect()
    }

    /// Who wrote and drew it: not the assistants, nor who lettered a translation.
    pub fn makers(&self) -> Vec<&Person> {
        let role = |p: &&Person, of: &[&str]| p.role.as_deref().is_some_and(|r| of.iter().any(|w| r.starts_with(w)));
        let mut all: Vec<&Person> = self.authors.iter().filter(|p| role(p, &["Story", "Original", "Art"]) && p.role.as_deref().is_none_or(|r| !r.contains("Assist"))).collect();
        if all.is_empty() {
            all = self.authors.iter().take(1).collect();
        }
        let mut seen: Vec<&str> = Vec::new();
        all.retain(|p| p.name.as_deref().is_some_and(|n| !n.is_empty() && !seen.contains(&n) && { seen.push(n); true }));
        all.truncate(4);
        all
    }

    pub fn author_line(&self) -> String {
        self.makers().iter().filter_map(|p| p.name.as_deref()).collect::<Vec<_>>().join(", ")
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct List {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub entries: Vec<Media>,
}

/// Why the list couldn't be had.
pub enum Trouble {
    /// No account linked (or its token expired): say how to link one.
    NotLinked,
    Other(String),
}

/// What AniList doesn't know is null, wherever it is: the same as not there.
fn without_nulls(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.retain(|_, x| !x.is_null());
            o.values_mut().for_each(without_nulls);
        }
        Value::Array(a) => a.iter_mut().for_each(without_nulls),
        _ => {}
    }
}

/// An answer as what it's about: the phone's come this way too.
pub fn shaped<T: serde::de::DeserializeOwned>(mut v: Value) -> Result<T, String> {
    without_nulls(&mut v);
    serde_json::from_value(v).map_err(|e| {
        if cfg!(debug_assertions) {
            eprintln!("read: AniList's answer: {e}");
        }
        "AniList's answer couldn't be read.".into()
    })
}

pub fn lists() -> Result<Vec<List>, Trouble> {
    match api().get("/anime/reading") {
        Ok(v) => shaped(v["lists"].clone()).map_err(Trouble::Other),
        Err(e) => {
            let low = e.to_lowercase();
            if low.starts_with("anilist") && (low.contains("not connected") || low.contains("reconnect")) {
                Err(Trouble::NotLinked)
            } else {
                Err(Trouble::Other(e))
            }
        }
    }
}

pub fn media(id: i64) -> Result<Media, String> {
    let v = api().get(&format!("/anime/reading/{id}"))?;
    shaped(v)
}

/// A page of titles: how many are asked for, and whether there are more.
#[derive(Default, Debug)]
pub struct Wall {
    pub titles: Vec<Media>,
    pub more: bool,
}

/// The walls to look along when there's nothing to search for.
pub const WALLS: [(&str, &str); 4] = [("trending", "Trending"), ("popular", "Popular"), ("score", "Best rated"), ("new", "New")];
pub const GENRES: [&str; 16] = ["Action", "Adventure", "Comedy", "Drama", "Ecchi", "Fantasy", "Horror", "Mystery", "Music", "Psychological", "Romance", "Sci-Fi", "Slice of Life", "Sports", "Supernatural", "Thriller"];

/// What AniList is asked for a wall (`q` empty) or a search.
pub fn wall_query(wall: &str, q: &str, genre: &str, page: i64, year: i64) -> Vec<(&'static str, String)> {
    let mut out = vec![("page", page.max(1).to_string())];
    if !q.trim().is_empty() {
        out.push(("q", q.trim().to_string()));
    } else {
        // what's new is what people took up of what began lately
        out.push(("sort", if wall == "new" { "popular" } else { wall }.to_string()));
        if wall == "new" {
            out.push(("year_from", (year - 1).to_string()));
        }
    }
    if !genre.is_empty() {
        out.push(("genres", genre.to_string()));
    }
    out
}

pub fn wall_of(v: &Value) -> Result<Wall, String> {
    let titles = shaped(v["items"].clone())?;
    Ok(Wall { titles, more: v["has_next"].as_bool() == Some(true) })
}

pub fn wall(wall: &str, q: &str, genre: &str, page: i64) -> Result<Wall, String> {
    let pairs = wall_query(wall, q, genre, page, crate::fmt::year_now());
    let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    wall_of(&api().get(&format!("/anime/reading/search{}", query(&pairs)))?)
}

pub fn search(q: &str, format: Option<&str>) -> Result<Vec<Media>, String> {
    let mut pairs = vec![("q", q)];
    if let Some(f) = format {
        pairs.push(("format", f));
    }
    wall_of(&api().get(&format!("/anime/reading/search{}", query(&pairs)))?).map(|w| w.titles)
}

/// A title squashed for comparing: lower case, letters and digits only.
pub fn squash(s: &str) -> String {
    s.chars().map(|c| if c == '×' { 'x' } else { c }).filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The AniList entry a book is, by its title: one whose name is the book's,
/// of the right kind. None when nothing matches closely.
pub fn best_match(title: &str, native: &str, kind: Kind, found: &[Media]) -> Option<Media> {
    let wanted: Vec<String> = [title, native].iter().map(|s| squash(s)).filter(|s| s.chars().count() >= 2).collect();
    if wanted.is_empty() {
        return None;
    }
    let fits_kind = |m: &Media| match kind {
        Kind::Novel => m.format.as_deref() == Some("NOVEL"),
        _ => m.format.as_deref() != Some("NOVEL"),
    };
    found.iter().find(|m| fits_kind(m) && m.names().iter().any(|n| wanted.contains(&squash(n)))).cloned()
}

/// Look for a book's AniList entry. Ok(None): looked, none found.
pub fn find(title: &str, native: &str, kind: Kind) -> Result<Option<Media>, String> {
    let format = match kind {
        Kind::Novel => Some("NOVEL"),
        _ => None,
    };
    let q = if !native.is_empty() { native } else { title };
    let mut found = search(q, format)?;
    if found.is_empty() && q != title && !title.is_empty() {
        found = search(title, format)?;
    }
    Ok(best_match(title, native, kind, &found))
}

/// Your progress to `chapter` on AniList, if that's further than it is:
/// never back. Planning (or not on the list) becomes Reading. Returns the
/// entry as it is now.
pub fn advance(media_id: i64, chapter: i64, known: Option<&Entry>) -> Result<Option<Entry>, String> {
    if media_id <= 0 || chapter <= 0 {
        return Ok(None);
    }
    if let Some(e) = known {
        if e.progress >= chapter && e.status != "PLANNING" {
            return Ok(None);
        }
    }
    let mut body = json!({ "media_id": media_id, "progress": chapter });
    let status = known.map(|e| e.status.as_str()).unwrap_or("");
    if status.is_empty() || status == "PLANNING" || status == "PAUSED" || status == "DROPPED" {
        body["status"] = json!("CURRENT");
    }
    let v = api().post("/anime/list", &body)?;
    Ok(Some(Entry {
        status: v.get("status").and_then(Value::as_str).unwrap_or("CURRENT").to_string(),
        progress: v.get("progress").and_then(Value::as_i64).unwrap_or(chapter),
        ..Default::default()
    }))
}

/// Put a title on a shelf of yours (Planning, Reading…).
pub fn set_status(media_id: i64, status: &str) -> Result<(), String> {
    api().post("/anime/list", &json!({ "media_id": media_id, "status": status })).map(|_| ())
}

pub fn status_word(s: &str) -> &'static str {
    match s {
        "CURRENT" => "Reading",
        "PLANNING" => "Planning",
        "COMPLETED" => "Finished",
        "PAUSED" => "Paused",
        "DROPPED" => "Dropped",
        "REPEATING" => "Rereading",
        _ => "",
    }
}

/// The title in Japanese (or Korean, or Chinese) script.
pub fn own_script(m: &Media) -> Option<String> {
    m.title_native.clone().filter(|t| mostly_cjk(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: i64, title: &str, native: &str, format: &str) -> Media {
        Media { id, title: title.into(), title_native: Some(native.into()), format: Some(format.into()), ..Default::default() }
    }

    #[test]
    fn matching_by_title() {
        let found = vec![m(1, "One Piece Party", "ワンピースパーティー", "MANGA"), m(2, "ONE PIECE", "ONE PIECE", "MANGA"), m(3, "One Piece Novel", "ONE PIECE novel", "NOVEL")];
        assert_eq!(best_match("One Piece", "", Kind::Manga, &found).map(|m| m.id), Some(2));
        assert_eq!(best_match("One Piece Novel", "", Kind::Novel, &found).map(|m| m.id), Some(3));
        assert_eq!(best_match("Naruto", "", Kind::Manga, &found).map(|m| m.id), None);
        let jp = vec![m(9, "Re:ZERO", "Re:ゼロから始める異世界生活", "NOVEL")];
        assert_eq!(best_match("", "Re:ゼロから始める異世界生活", Kind::Novel, &jp).map(|m| m.id), Some(9));
    }

    #[test]
    fn kinds() {
        let mut x = m(1, "Tower of God", "신의 탑", "MANGA");
        x.country = Some("KR".into());
        assert_eq!((x.kind(), x.key().as_str()), (Kind::Webtoon, "anilist:1"));
        assert_eq!(m(2, "x", "y", "NOVEL").kind(), Kind::Novel);
        // a Japanese manga that's sold on a Korean site stays a manga
        let mut b = m(3, "Berserk", "ベルセルク", "MANGA");
        b.country = Some("JP".into());
        b.links = vec![Link { site: "Naver Series".into(), url: String::new() }];
        assert_eq!(b.kind(), Kind::Manga);
    }

    #[test]
    fn who_made_it() {
        let p = |name: &str, role: &str| Person { name: Some(name.into()), role: Some(role.into()), ..Default::default() };
        let mut x = m(1, "A", "", "MANGA");
        x.authors = vec![p("One", "Story"), p("Yusuke Murata", "Art"), p("Someone", "Assistant (vol 1)"), p("One", "Original Creator"), p("A Letterer", "Lettering (English)")];
        assert_eq!(x.author_line(), "One, Yusuke Murata");
    }

    #[test]
    fn what_anilist_does_not_know_is_not_there() {
        let m: Media = shaped(json!({ "id": 7, "title": "A", "genres": null, "country": null, "relations": [{ "relation": null, "media": { "id": 8, "synonyms": null, "type": null } }] })).unwrap();
        assert_eq!((m.genres.len(), m.country, m.relations[0].media.id), (0, None, 8));
        assert!(shaped::<Vec<Media>>(Value::Null).is_err(), "no list at all is another matter");
    }

    #[test]
    fn what_a_wall_asks() {
        let q = |w: &str, q: &str| wall_query(w, q, "Drama", 2, 2026).iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
        assert_eq!(q("new", ""), "page=2 sort=popular year_from=2025 genres=Drama");
        assert_eq!(q("score", " vinland "), "page=2 q=vinland genres=Drama", "a search has the best match first");
    }
}

//! Manga and novels from the shared AniList client.
//!
//! A book on a site is matched to its AniList entry by the links AniList
//! keeps ("where to read": MANGA Plus, WEBTOON), else by its title.

use super::model::{Kind, mostly_cjk};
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

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Person {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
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
}

impl Media {
    pub fn kind(&self) -> Kind {
        let fmt = self.format.as_deref().unwrap_or("");
        if fmt == "NOVEL" {
            return Kind::Novel;
        }
        // Tapas and Naver sell translations of Japanese manga too
        let japanese = self.country.as_deref() == Some("JP");
        let webtoon_link = self.links.iter().any(|l| l.site.eq_ignore_ascii_case("WEBTOON") || !japanese && (l.site.contains("Tapas") || l.site.contains("Naver")));
        if webtoon_link || matches!(self.country.as_deref(), Some("KR") | Some("CN")) {
            Kind::Webtoon
        } else {
            Kind::Manga
        }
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

    pub fn author_line(&self) -> String {
        let story: Vec<&str> = self.authors.iter().filter(|p| p.role.contains("Story") || p.role.contains("Original")).map(|p| p.name.as_str()).collect();
        let names: Vec<&str> = if story.is_empty() { self.authors.iter().take(2).map(|p| p.name.as_str()).collect() } else { story };
        let mut seen = Vec::new();
        for n in names {
            if !seen.contains(&n) {
                seen.push(n);
            }
        }
        seen.join(", ")
    }

    /// The book on a site that AniList's links point to, if any of them is
    /// one the room reads.
    pub fn book_key(&self) -> Option<String> {
        self.links.iter().filter_map(|l| super::source::key_of_url(&l.url)).next()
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

pub fn lists() -> Result<Vec<List>, Trouble> {
    match api().get("/anime/reading") {
        Ok(v) => serde_json::from_value(v.get("lists").cloned().unwrap_or(Value::Null)).map_err(|_| Trouble::Other("AniList's list couldn't be read.".into())),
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
    serde_json::from_value(v).map_err(|_| "AniList's answer couldn't be read.".to_string())
}

pub fn search(q: &str, format: Option<&str>) -> Result<Vec<Media>, String> {
    let mut pairs = vec![("q", q)];
    if let Some(f) = format {
        pairs.push(("format", f));
    }
    let v = api().get(&format!("/anime/reading/search{}", query(&pairs)))?;
    serde_json::from_value(v.get("items").cloned().unwrap_or(Value::Null)).map_err(|_| "AniList's answer couldn't be read.".to_string())
}

/// A title squashed for comparing: lower case, letters and digits only.
pub fn squash(s: &str) -> String {
    s.chars().map(|c| if c == '×' { 'x' } else { c }).filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Two names of one book: the same letters, or one is the other without its
/// subtitle ("Frieren" and "Frieren: Beyond Journey's End"). A name that only
/// begins alike ("Berserk Bassoonist") is another book.
pub fn same_name(a: &str, b: &str) -> bool {
    let head = |s: &str| -> Vec<String> {
        let marks = [":", "：", "(", "（", "[", "【", "~", "〜", "～", " - ", " – ", " — "];
        marks.iter().filter_map(|m| s.find(m)).map(|i| squash(&s[..i])).filter(|h| h.chars().count() >= 4).collect()
    };
    let (x, y) = (squash(a), squash(b));
    !x.is_empty() && !y.is_empty() && (x == y || head(a).contains(&y) || head(b).contains(&x))
}

/// The AniList entry a book is, by its title: one whose name is the book's,
/// of the right kind. None when nothing matches closely.
pub fn best_match(title: &str, native: &str, kind: Kind, found: &[Media]) -> Option<Media> {
    let wanted: Vec<String> = [title, native].iter().map(|s| squash(s)).filter(|s| s.chars().count() >= 2).collect();
    if wanted.is_empty() {
        return None;
    }
    let fits_kind = |m: &Media| match kind {
        Kind::Novel | Kind::WebNovel => m.format.as_deref() == Some("NOVEL"),
        _ => m.format.as_deref() != Some("NOVEL"),
    };
    found.iter().find(|m| fits_kind(m) && m.names().iter().any(|n| wanted.contains(&squash(n)))).cloned()
}

/// Look for a book's AniList entry. Ok(None): looked, none found.
pub fn find(title: &str, native: &str, kind: Kind) -> Result<Option<Media>, String> {
    let format = match kind {
        Kind::Novel | Kind::WebNovel => Some("NOVEL"),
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

/// Whether a title is better searched for in Japanese.
pub fn japanese_title(m: &Media) -> Option<String> {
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
        assert_eq!(best_match("", "Re:ゼロから始める異世界生活", Kind::WebNovel, &jp).map(|m| m.id), Some(9));
    }

    #[test]
    fn kinds_and_links() {
        let mut x = m(1, "Tower of God", "신의 탑", "MANGA");
        x.country = Some("KR".into());
        x.links = vec![Link { site: "WEBTOON".into(), url: "https://www.webtoons.com/en/fantasy/tower-of-god/list?title_no=95".into() }];
        assert_eq!(x.kind(), Kind::Webtoon);
        assert_eq!(x.book_key().as_deref(), Some("webtoon:95"));
        assert_eq!(m(2, "x", "y", "NOVEL").kind(), Kind::Novel);
        // a Japanese manga that's sold on a Korean site stays a manga
        let mut b = m(3, "Berserk", "ベルセルク", "MANGA");
        b.country = Some("JP".into());
        b.links = vec![Link { site: "Naver Series".into(), url: String::new() }];
        assert_eq!(b.kind(), Kind::Manga);
    }

    #[test]
    fn names_of_one_book() {
        for (a, b) in [("SPY×FAMILY", "Spy x Family"), ("Frieren: Beyond Journey's End", "Frieren"), ("Lore", "LORE"), ("Tower of God (Official)", "Tower of God"), ("無職転生 - 異世界行ったら本気だす -", "無職転生")] {
            assert!(same_name(a, b), "{a} / {b}");
        }
        for (a, b) in [("Berserk", "Berserk Bassoonist"), ("Berserk", "BERSERK/KENTARO MIURA TRIBUTE"), ("Berserk", "Berserker"), ("Re:Zero", "Re"), ("", "")] {
            assert!(!same_name(a, b), "{a} / {b}");
        }
    }
}

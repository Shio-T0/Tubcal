//! What a title's page says of it, from AniList: the words, their order, and how much of
//! each. Nothing here knows the window, so the phone's page says the same.

use super::anilist::{Media, Person, own_script};
use super::gather;
use super::model::{Kind, mostly_cjk};
use crate::fmt;
use serde::Serialize;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Fact {
    pub label: &'static str,
    pub value: String,
    /// A second, quieter line.
    pub sub: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Someone {
    pub id: i64,
    pub name: String,
    pub native: String,
    pub image: String,
    pub role: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Neighbour {
    /// `anilist:<id>` opens here, `anime:<id>` in the Anime, anything else on the web.
    pub key: String,
    /// "Sequel", "Anime"…: how it belongs to this one.
    pub relation: String,
    pub title: String,
    pub cover: String,
    /// "Manga · 2016".
    pub line: String,
    pub adult: bool,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub name: String,
    pub url: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub key: String,
    pub id: i64,
    pub title: String,
    pub romaji: String,
    pub native: String,
    /// Its own title can stand upright, like on a book's spine.
    pub upright: bool,
    pub cover: String,
    pub banner: String,
    /// "Manga · Japan · 1997 –".
    pub over: String,
    /// "Ongoing", and 連載中 for its stamp.
    pub status: &'static str,
    pub stamp: &'static str,
    pub makers: Vec<Someone>,
    pub summary: String,
    pub facts: Vec<Fact>,
    pub genres: Vec<String>,
    pub themes: Vec<String>,
    pub aka: Vec<String>,
    pub characters: Vec<Someone>,
    pub related: Vec<Neighbour>,
    pub liked: Vec<Neighbour>,
    pub links: Vec<Link>,
    pub site: String,
    pub adult: bool,
    pub novel: bool,
}

fn state(s: Option<&str>) -> (&'static str, &'static str) {
    match s {
        Some("RELEASING") => ("Ongoing", "連載中"),
        Some("FINISHED") => ("Complete", "完結"),
        Some("HIATUS") => ("On hiatus", "休載中"),
        Some("CANCELLED") => ("Cancelled", "打切"),
        Some("NOT_YET_RELEASED") => ("Not out yet", "近刊"),
        _ => ("", ""),
    }
}

fn format_word(m: &Media) -> &'static str {
    match (m.format.as_deref().unwrap_or(""), m.country.as_deref()) {
        ("MANGA", Some("KR")) => "Manhwa",
        ("MANGA", Some("CN" | "TW")) => "Manhua",
        ("MANGA", _) => "Manga",
        ("ONE_SHOT", _) => "One-shot",
        ("NOVEL", _) => "Novel",
        ("TV", _) => "TV series",
        ("TV_SHORT", _) => "TV short",
        ("MOVIE", _) => "Film",
        ("SPECIAL", _) => "Special",
        ("OVA", _) => "OVA",
        ("ONA", _) => "Web series",
        ("MUSIC", _) => "Music",
        _ => "",
    }
}

fn country(c: Option<&str>) -> &'static str {
    match c {
        Some("JP") => "Japan",
        Some("KR") => "South Korea",
        Some("CN") => "China",
        Some("TW") => "Taiwan",
        _ => "",
    }
}

fn year(d: &Option<String>) -> Option<String> {
    d.as_deref().and_then(|d| d.get(..4)).filter(|y| *y > "1000").map(str::to_string)
}

/// "Jul 1997", or the year when the month isn't known.
fn month(d: &Option<String>, sure: bool) -> Option<String> {
    let y = year(d)?;
    let m = d.as_deref().and_then(|d| d.get(5..7)).and_then(|m| m.parse::<usize>().ok()).filter(|m| sure && (1..=12).contains(m));
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    Some(m.map_or(y.clone(), |m| format!("{} {y}", NAMES[m - 1])))
}

fn span(from: Option<String>, to: Option<String>, over: bool) -> String {
    match (from, to) {
        (Some(a), Some(b)) if a == b => a,
        (Some(a), Some(b)) => format!("{a} – {b}"),
        (Some(a), None) if over => a,
        (Some(a), None) => format!("{a} –"),
        _ => String::new(),
    }
}

/// "#3 of all time", the best it does in one kind of ranking.
fn ranked(m: &Media, kind: &str) -> String {
    let all = m.rankings.iter().filter(|r| r.kind == kind && r.rank > 0);
    match all.clone().find(|r| r.all_time == Some(true)) {
        Some(r) => format!("#{} of all time", r.rank),
        None => all.filter(|r| r.year.is_some()).min_by_key(|r| r.rank).map(|r| format!("#{} of {}", r.rank, r.year.unwrap_or(0))).unwrap_or_default(),
    }
}

fn from_word(s: &str) -> &'static str {
    match s {
        "LIGHT_NOVEL" => "A light novel",
        "WEB_NOVEL" => "A web novel",
        "NOVEL" => "A novel",
        "VIDEO_GAME" | "GAME" => "A game",
        "VISUAL_NOVEL" => "A visual novel",
        "ANIME" => "An anime",
        "MANGA" => "A manga",
        "DOUJINSHI" => "A doujinshi",
        "COMIC" => "A comic",
        "LIVE_ACTION" => "A live-action series",
        "PICTURE_BOOK" => "A picture book",
        "MULTIMEDIA_PROJECT" => "A multimedia project",
        _ => "",
    }
}

fn role(r: &str) -> String {
    // "Story & Art (chs 1-364)"
    match r.split(" (").next().unwrap_or(r).trim() {
        "Story & Art" => "Story and art".into(),
        r => r.into(),
    }
}

fn someone(p: &Person) -> Option<Someone> {
    let name = p.name.clone().filter(|n| !n.trim().is_empty())?;
    let native = p.native.clone().filter(|n| *n != name).unwrap_or_default();
    Some(Someone { id: p.id, name, native, image: p.image.clone().filter(|i| !i.ends_with("default.jpg")).unwrap_or_default(), role: role(p.role.as_deref().unwrap_or("")) })
}

/// Where a relation stands in the row, and what it's called. An adaptation is called what
/// it is.
fn relation(r: &str, m: &Media) -> Option<(u8, String)> {
    let anime = m.what == "ANIME";
    Some(match r {
        "PREQUEL" => (0, "Prequel".into()),
        "SEQUEL" => (1, "Sequel".into()),
        "PARENT" => (2, "Main story".into()),
        "SOURCE" => (3, "Based on".into()),
        "ADAPTATION" if anime => (4, "Anime".into()),
        "ADAPTATION" => (4, "Adaptation".into()),
        "SIDE_STORY" => (5, "Side story".into()),
        "SPIN_OFF" => (6, "Spin-off".into()),
        "ALTERNATIVE" => (7, "Another version".into()),
        "SUMMARY" => (8, "Summary".into()),
        "COMPILATION" | "CONTAINS" => (9, "Collection".into()),
        "OTHER" => (10, "Other".into()),
        // somebody from it turns up there
        _ => return None,
    })
}

fn neighbour(relation: String, m: &Media) -> Neighbour {
    let key = match (m.what.as_str(), m.format.as_deref()) {
        ("ANIME", _) => format!("anime:{}", m.id),
        (_, Some("NOVEL")) => format!("https://anilist.co/manga/{}", m.id),
        _ => m.key(),
    };
    let line = [format_word(m).to_string(), m.year.map(|y| y.to_string()).or_else(|| year(&m.start_date)).unwrap_or_default()];
    Neighbour { key, relation, title: m.title.clone(), cover: m.cover(), line: line.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · "), adult: m.adult }
}

/// "Manga · 1997": a title in a list.
pub fn line(m: &Media) -> String {
    [format_word(m).to_string(), m.year.map(|y| y.to_string()).unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Whether a title can be set upright: only kana and kanji, and not too many of them.
fn stands(s: &str) -> bool {
    let n = s.chars().count();
    (2..=16).contains(&n) && s.chars().all(|c| matches!(c, '\u{3041}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '々' | '〆' | '！' | '？' | '、' | '。'))
}

/// A sign as it's written in an upright line: a long mark stands up with it.
pub fn upright(c: char) -> char {
    match c {
        'ー' => '︱',
        '、' => '︑',
        '。' => '︒',
        c => c,
    }
}

pub fn sheet(m: &Media) -> Sheet {
    let (status, stamp) = state(m.status.as_deref());
    let over_now = m.finished();
    let years = span(year(&m.start_date), year(&m.end_date), over_now);
    let native = own_script(m).unwrap_or_default();
    let romaji = m.title_romaji.clone().filter(|r| super::anilist::squash(r) != super::anilist::squash(&m.title)).unwrap_or_default();
    let mut facts: Vec<Fact> = Vec::new();
    let mut fact = |label: &'static str, value: String, sub: String| {
        if !value.is_empty() {
            facts.push(Fact { label, value, sub });
        }
    };
    fact("Published", span(month(&m.start_date, m.start_month), month(&m.end_date, m.end_month), over_now), String::new());
    let count = |n: Option<i64>, one: &str, many: &str| n.filter(|n| *n > 0).map(|n| fmt::plural_of(n as usize, one, many)).unwrap_or_default();
    let (volumes, chapters) = (count(m.volumes, "volume", "volumes"), count(m.chapters, "chapter", "chapters"));
    if volumes.is_empty() { fact("Length", chapters, String::new()) } else { fact("Length", volumes, chapters) }
    fact("Score", m.score.filter(|s| *s > 0).map(|s| format!("{s} %")).unwrap_or_default(), ranked(m, "RATED"));
    fact("Readers", m.popularity.filter(|n| *n > 0).map(fmt::grouped).unwrap_or_default(), ranked(m, "POPULAR"));
    fact("Based on", from_word(m.source.as_deref().unwrap_or("")).into(), String::new());

    let mut related: Vec<(u8, Neighbour)> = m.relations.iter().filter_map(|r| relation(&r.relation, &r.media).map(|(at, w)| (at, neighbour(w, &r.media)))).collect();
    related.sort_by_key(|x| x.0);
    let mut aka: Vec<String> = Vec::new();
    for n in &m.synonyms {
        let n = n.trim();
        if !n.is_empty() && n != m.title && !aka.iter().any(|a| a == n) && aka.len() < 5 {
            aka.push(n.to_string());
        }
    }
    let mut links: Vec<Link> = Vec::new();
    for l in &m.links {
        if l.url.starts_with("https://") && !links.iter().any(|x| x.name == l.site) && links.len() < 6 {
            links.push(Link { name: l.site.clone(), url: l.url.clone() });
        }
    }
    let first = m.makers();
    Sheet {
        key: m.key(),
        id: m.id,
        title: m.title.clone(),
        romaji,
        upright: stands(&native) && mostly_cjk(&native),
        native: Some(native).filter(|n| *n != m.title).unwrap_or_default(),
        cover: m.cover(),
        banner: m.banner.clone().unwrap_or_default(),
        over: [format_word(m), country(m.country.as_deref()), &years].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · "),
        status,
        stamp,
        makers: first.iter().filter_map(|p| someone(p)).collect(),
        summary: gather::story_part(&gather::clean_description(m.description.as_deref().unwrap_or(""))).to_string(),
        facts,
        genres: m.genres.clone(),
        themes: m.tags.iter().filter(|t| t.rank >= 60 && !m.genres.contains(&t.name)).take(8).map(|t| t.name.clone()).collect(),
        aka,
        characters: m.characters.iter().filter_map(someone).map(|mut c| {
            c.role = match c.role.as_str() {
                "MAIN" => "Main",
                "SUPPORTING" => "Supporting",
                _ => "",
            }
            .into();
            c
        }).collect(),
        related: related.into_iter().map(|x| x.1).collect(),
        liked: m.recommendations.iter().filter(|r| r.media.format.as_deref() != Some("NOVEL")).map(|r| neighbour(String::new(), &r.media)).collect(),
        links,
        site: m.site_url.clone().unwrap_or_else(|| format!("https://anilist.co/manga/{}", m.id)),
        adult: m.adult,
        novel: m.kind() == Kind::Novel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one_piece() -> Media {
        serde_json::from_value(json!({
            "id": 30013, "type": "MANGA", "format": "MANGA", "status": "RELEASING", "country": "JP", "title": "One Piece", "title_romaji": "ONE PIECE", "title_native": "ワンピース",
            "start_date": "1997-07-22", "start_month": true, "end_date": null, "end_month": false, "score": 92, "popularity": 251234, "adult": false, "source": "ORIGINAL", "year": 1997,
            "rankings": [{ "rank": 4, "type": "RATED", "year": 2024, "allTime": false }, { "rank": 3, "type": "RATED", "year": null, "allTime": true }, { "rank": 7, "type": "POPULAR", "year": 1997, "allTime": false }],
            "tags": [{ "name": "Pirates", "rank": 97 }, { "name": "Guns", "rank": 40 }],
            "authors": [{ "name": "Eiichiro Oda", "native": "尾田栄一郎", "role": "Story & Art" }],
            "characters": [{ "id": 40, "name": "Monkey D. Luffy", "native": "モンキー・D・ルフィ", "role": "MAIN", "image": "https://s4.anilist.co/file/b40.png" }],
            "relations": [{ "relation": "CHARACTER", "media": { "id": 1, "type": "ANIME", "format": "MOVIE", "title": "A crossover" } }, { "relation": "ADAPTATION", "media": { "id": 21, "type": "ANIME", "format": "TV", "title": "ONE PIECE", "year": null, "start_date": "1999-10-20" } }, { "relation": "PREQUEL", "media": { "id": 5, "type": "MANGA", "format": "ONE_SHOT", "title": "ROMANCE DAWN", "year": 1996 } }],
            "recommendations": [{ "media": { "id": 9, "type": "MANGA", "format": "MANGA", "title": "Fairy Tail" }, "rating": 5 }]
        }))
        .unwrap()
    }

    #[test]
    fn what_the_page_says() {
        let s = sheet(&one_piece());
        assert_eq!((s.over.as_str(), s.status, s.stamp, s.romaji.as_str()), ("Manga · Japan · 1997 –", "Ongoing", "連載中", ""));
        let f: Vec<(&str, &str, &str)> = s.facts.iter().map(|f| (f.label, f.value.as_str(), f.sub.as_str())).collect();
        assert_eq!(f, [("Published", "Jul 1997 –", ""), ("Score", "92 %", "#3 of all time"), ("Readers", "251,234", "#7 of 1997")]);
        assert_eq!(s.themes, ["Pirates"]);
        assert_eq!((s.makers[0].native.as_str(), s.makers[0].role.as_str()), ("尾田栄一郎", "Story and art"));
        assert_eq!(s.related.iter().map(|r| (r.key.as_str(), r.relation.as_str(), r.line.as_str())).collect::<Vec<_>>(), [("anilist:5", "Prequel", "One-shot · 1996"), ("anime:21", "Anime", "TV series · 1999")]);
        assert_eq!((s.characters[0].role.as_str(), s.liked.len(), s.upright), ("Main", 1, true));
    }

    #[test]
    fn a_finished_one() {
        let mut m = one_piece();
        (m.status, m.end_date, m.end_month) = (Some("FINISHED".into()), Some("2004-03-01".into()), true);
        (m.volumes, m.chapters) = (Some(12), Some(1));
        let s = sheet(&m);
        assert_eq!((s.over.as_str(), s.stamp), ("Manga · Japan · 1997 – 2004", "完結"));
        let f = |l: &str| s.facts.iter().find(|f| f.label == l).map(|f| (f.value.clone(), f.sub.clone())).unwrap();
        assert_eq!(f("Published").0, "Jul 1997 – Mar 2004");
        assert_eq!(f("Length"), ("12 volumes".into(), "1 chapter".into()));
    }

    #[test]
    fn a_title_that_can_stand() {
        assert!(stands("葬送のフリーレン") && stands("進撃の巨人"));
        assert!(!stands("ONE PIECE") && !stands("Re:ゼロから始める異世界生活") && !stands("신의 탑"));
        assert_eq!("フリーレン".chars().map(upright).collect::<String>(), "フリ︱レン");
    }
}

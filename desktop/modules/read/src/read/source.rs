//! The sites the room reads from, and one door to each: a book's key starts
//! with its site's id (`mplus:100020`).

use super::model::{Book, Card, Content};
use super::{ao3, kakuyomu, mangaplus, narou, royalroad, webtoon};

pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    /// Its mark: two letters on a seal.
    pub seal: &'static str,
    pub about: &'static str,
    pub lists: &'static [(&'static str, &'static str)],
}

pub const SOURCES: [Source; 6] = [
    Source {
        id: "mplus",
        name: "MANGA Plus",
        seal: "M+",
        about: "Shueisha's manga in English. The first chapters and the latest of each are free.",
        lists: &mangaplus::LISTS,
    },
    Source { id: "webtoon", name: "WEBTOON", seal: "W", about: "Webtoons in English: the free episodes of its Originals, and CANVAS.", lists: &webtoon::LISTS },
    Source { id: "rr", name: "Royal Road", seal: "RR", about: "English web novels, posted by their authors.", lists: &royalroad::LISTS },
    Source { id: "ao3", name: "Archive of Our Own", seal: "AO", about: "Fan works, posted by their authors. Slow on purpose: AO3 asks programs to wait between requests.", lists: &ao3::LISTS },
    Source { id: "narou", name: "Syosetu", seal: "SY", about: "Japanese web novels (in Japanese). Many light novels began here.", lists: &narou::LISTS },
    Source { id: "kakuyomu", name: "Kakuyomu", seal: "KY", about: "Japanese web novels (in Japanese), from Kadokawa's site.", lists: &kakuyomu::LISTS },
];

pub fn get(id: &str) -> Option<&'static Source> {
    SOURCES.iter().find(|s| s.id == id)
}

/// The site a book's key names, and the site's own id for it.
pub fn split(key: &str) -> Option<(&'static Source, &str)> {
    let (src, id) = key.split_once(':')?;
    Some((get(src)?, id))
}

pub fn browse(src: &str, list: &str) -> Result<Vec<Card>, String> {
    match src {
        "mplus" => mangaplus::browse(list),
        "webtoon" => webtoon::browse(list),
        "rr" => royalroad::browse(list),
        "ao3" => ao3::browse(list),
        "narou" => narou::browse(list),
        "kakuyomu" => kakuyomu::browse(list),
        _ => Err("No such site.".into()),
    }
}

pub fn search(src: &str, q: &str) -> Result<Vec<Card>, String> {
    if q.trim().is_empty() {
        return Ok(Vec::new());
    }
    match src {
        "mplus" => mangaplus::search(q),
        "webtoon" => webtoon::search(q),
        "rr" => royalroad::search(q),
        "ao3" => ao3::search(q),
        "narou" => narou::search(q),
        "kakuyomu" => kakuyomu::search(q),
        _ => Err("No such site.".into()),
    }
}

/// A book's page; `ttl` how old a kept copy may be.
pub fn book(key: &str, ttl: i64) -> Result<Book, String> {
    let (src, id) = split(key).ok_or("Tubcal doesn't know where this book is from.")?;
    match src.id {
        "mplus" => mangaplus::book(id, ttl),
        "webtoon" => webtoon::book(id, ttl),
        "rr" => royalroad::book(id, ttl),
        "ao3" => ao3::book(id, ttl),
        "narou" => narou::book(id, ttl),
        "kakuyomu" => kakuyomu::book(id, ttl),
        _ => Err("No such site.".into()),
    }
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    let (src, _) = split(&book.key).ok_or("Tubcal doesn't know where this book is from.")?;
    if book.chapter(id).is_some_and(|(_, c)| c.locked) {
        return Err(match src.id {
            "mplus" => "MANGA Plus keeps this chapter for its paying members. Its first and latest chapters are free.".to_string(),
            _ => format!("{} doesn't make this chapter free to read.", src.name),
        });
    }
    match src.id {
        "mplus" => mangaplus::chapter(id),
        "webtoon" => webtoon::chapter(book, id),
        "rr" => royalroad::chapter(book, id),
        "ao3" => ao3::chapter(book, id),
        "narou" => narou::chapter(book, id),
        "kakuyomu" => kakuyomu::chapter(book, id),
        _ => Err("No such site.".into()),
    }
}

/// A book's address on its site, when it's a link from somewhere else
/// (AniList's "where to read" links): `mplus:100020` for
/// `https://mangaplus.shueisha.co.jp/titles/100020`.
pub fn key_of_url(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").trim_start_matches("m.");
    let path: Vec<&str> = u.path_segments().map(|s| s.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    match host {
        "mangaplus.shueisha.co.jp" => match path.as_slice() {
            ["titles", id, ..] if digits(id) => Some(format!("mplus:{id}")),
            _ => None,
        },
        "webtoons.com" => {
            let no = u.query_pairs().find(|(k, _)| k == "title_no" || k == "titleNo").map(|(_, v)| v.to_string()).filter(|v| digits(v))?;
            let canvas = path.iter().any(|p| *p == "canvas" || *p == "challenge");
            Some(if canvas { format!("webtoon:c{no}") } else { format!("webtoon:{no}") })
        }
        "royalroad.com" => match path.as_slice() {
            ["fiction", id, ..] if digits(id) => Some(format!("rr:{id}")),
            _ => None,
        },
        "archiveofourown.org" => match path.as_slice() {
            ["works", id, ..] if digits(id) => Some(format!("ao3:{id}")),
            _ => None,
        },
        "ncode.syosetu.com" => match path.as_slice() {
            // an N-code: n, four digits, letters ("N1765ND" as often as "n1765nd")
            [code, ..] if code.len() >= 6 && code[..1].eq_ignore_ascii_case("n") && code[1..5].chars().all(|c| c.is_ascii_digit()) && code.is_ascii() => {
                Some(format!("narou:{}", code.to_lowercase()))
            }
            _ => None,
        },
        "kakuyomu.jp" => match path.as_slice() {
            ["works", id, ..] if digits(id) => Some(format!("kakuyomu:{id}")),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_keys() {
        assert_eq!(key_of_url("https://mangaplus.shueisha.co.jp/titles/100020").as_deref(), Some("mplus:100020"));
        assert_eq!(key_of_url("https://www.webtoons.com/en/fantasy/tower-of-god/list?title_no=95").as_deref(), Some("webtoon:95"));
        assert_eq!(key_of_url("https://www.webtoons.com/en/canvas/x/list?title_no=304446").as_deref(), Some("webtoon:c304446"));
        assert_eq!(key_of_url("https://www.royalroad.com/fiction/21220/mother-of-learning").as_deref(), Some("rr:21220"));
        assert_eq!(key_of_url("https://ncode.syosetu.com/N1765ND/").as_deref(), Some("narou:n1765nd"));
        assert_eq!(key_of_url("https://kakuyomu.jp/works/1177354054881165840").as_deref(), Some("kakuyomu:1177354054881165840"));
        assert_eq!(key_of_url("https://example.com/titles/1"), None);
        assert!(split("mplus:1").is_some());
        assert!(split("nope:1").is_none());
    }
}

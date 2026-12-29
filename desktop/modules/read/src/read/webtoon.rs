//! WEBTOON: the free episodes of its Originals, and of CANVAS, where creators
//! post their own series. Episodes held back for its paid early access
//! ("Daily Pass", "Fast Pass") aren't listed; the rest are read as one long
//! strip of pictures.
//!
//! Lists, a title's page and an episode's page are read from the site's own
//! pages, the episode list from the JSON its mobile pages use. Its pictures
//! want the site as the Referer (`net::picture` sends it).

use super::model::{Book, Card, Chapter, Content, Kind, Page};
use super::net::{self, DAY, HOUR, Req};
use dom_query::Document;
use serde_json::Value;

const SITE: &str = "https://www.webtoons.com";
const MOBILE: &str = "https://m.webtoons.com";
const COOKIE: &str = "ageGatePass=true; locale=en; needGDPR=false; needCCPA=false; needCOPPA=false";

pub const LISTS: [(&str, &str); 4] = [("trending", "Trending"), ("popular", "Popular"), ("originals", "Originals by day"), ("canvas", "CANVAS")];

fn page(url: &str) -> Result<Document, String> {
    let headers = [("Cookie", COOKIE), ("Referer", "https://www.webtoons.com/")];
    let html = net::text(&Req { url, headers: &headers, accept: "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8" })?;
    Ok(Document::from(html))
}

/// "webtoon:95" for an Original, "webtoon:c304446" for a CANVAS series.
fn key_of(title_no: &str, canvas: bool) -> String {
    if canvas { format!("webtoon:c{title_no}") } else { format!("webtoon:{title_no}") }
}

fn split_id(id: &str) -> Option<(String, bool)> {
    let (canvas, n) = match id.strip_prefix('c') {
        Some(n) => (true, n),
        None => (false, id),
    };
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then(|| (n.to_string(), canvas))
}

fn cards_in(doc: &Document) -> Vec<Card> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for a in doc.select(".webtoon_list li a, .challenge_lst li a, ul.card_lst li a").nodes() {
        let href = a.attr("href").map(|s| s.to_string()).unwrap_or_default();
        let no = a.attr("data-title-no").map(|s| s.to_string()).or_else(|| title_no_in(&href)).unwrap_or_default();
        if no.is_empty() {
            continue;
        }
        let canvas = href.contains("/canvas/") || href.contains("/challenge/") || a.attr("data-webtoon-type").as_deref() == Some("CHALLENGE");
        let key = key_of(&no, canvas);
        if !seen.insert(key.clone()) {
            continue;
        }
        let s = dom_query::Selection::from(a.clone());
        let title = s.select(".title, .subj").text().trim().to_string();
        if title.is_empty() {
            continue;
        }
        let cover = s.select("img").attr("src").map(|x| x.to_string()).unwrap_or_default();
        let author = s.select(".author").text().trim().to_string();
        let genre = s.select(".genre").text().trim().to_string();
        let count = s.select(".view_count, .grade_num, .like_count").text().trim().to_string();
        let adult = s.select(".image_wrap").attr("data-title-unsuitable-for-children").as_deref() == Some("true");
        let line = [genre, count].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
        out.push(Card { key, title, author, cover: if cover.contains("bg_transparency") { String::new() } else { cover }, kind: Kind::Webtoon, line, adult, ..Default::default() });
    }
    out
}

fn title_no_in(href: &str) -> Option<String> {
    let u = url::Url::parse(href).ok()?;
    u.query_pairs().find(|(k, _)| k == "title_no" || k == "titleNo").map(|(_, v)| v.to_string())
}

pub fn browse(list: &str) -> Result<Vec<Card>, String> {
    let (key, url) = match list {
        "popular" => ("webtoon:popular", format!("{SITE}/en/ranking/popular")),
        "originals" => ("webtoon:originals", format!("{SITE}/en/originals")),
        "canvas" => ("webtoon:canvas", format!("{SITE}/en/canvas/list?genreTab=ALL&sortOrder=LIKEIT")),
        _ => ("webtoon:trending", format!("{SITE}/en/ranking/trending")),
    };
    let v = net::cached(key, 2 * HOUR, || {
        let cards = cards_in(&page(&url)?);
        if cards.is_empty() {
            return Err("WEBTOON's list came back empty.".into());
        }
        serde_json::to_value(cards).map_err(|e| e.to_string())
    })?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

pub fn search(q: &str) -> Result<Vec<Card>, String> {
    let q = q.trim();
    let mut out = Vec::new();
    let mut first_err = None;
    for kind in ["originals", "canvas"] {
        let url = format!("{SITE}/en/search/{kind}?keyword={}", url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>());
        let got = net::cached(&format!("webtoon:search:{kind}:{}", q.to_lowercase()), HOUR, || {
            serde_json::to_value(cards_in(&page(&url)?)).map_err(|e| e.to_string())
        });
        match got {
            Ok(v) => out.extend(serde_json::from_value::<Vec<Card>>(v).unwrap_or_default()),
            Err(e) => first_err = first_err.or(Some(e)),
        }
    }
    if out.is_empty() {
        if let Some(e) = first_err {
            return Err(e);
        }
    }
    Ok(out)
}

pub fn book(id: &str, ttl: i64) -> Result<Book, String> {
    let (no, canvas) = split_id(id).ok_or("That isn't a WEBTOON series.")?;
    let v = net::cached(&format!("webtoon:title:{id}"), ttl, || {
        let list_url = if canvas { format!("{SITE}/challenge/episodeList?titleNo={no}") } else { format!("{SITE}/episodeList?titleNo={no}") };
        let doc = page(&list_url)?;
        let title = doc.select("h1.subj, h3.subj").first().text().trim().to_string();
        if title.is_empty() {
            return Err("WEBTOON has no such series.".into());
        }
        let author = doc.select(".detail_header .author_area").text();
        let author = author.split("author info").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let author = if author.is_empty() {
            doc.select(".detail_header .author").iter().map(|a| a.text().trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
        } else {
            author
        };
        let summary = doc.select("p.summary").first().text().trim().to_string();
        let genres: Vec<String> = doc.select(".detail_header .genre").iter().map(|g| g.text().trim().to_string()).filter(|s| !s.is_empty()).collect();
        let day = doc.select("p.day_info").first().text().split_whitespace().collect::<Vec<_>>().join(" ");
        let status = if day.to_uppercase().contains("COMPLETED") {
            "Complete".to_string()
        } else if day.to_uppercase().contains("HIATUS") {
            "On hiatus".to_string()
        } else {
            "Ongoing".to_string()
        };
        let counts: Vec<String> = doc.select(".grade_area li").iter().map(|li| li.select("em.cnt").text().trim().to_string()).filter(|s| !s.is_empty()).collect();
        let stats = match counts.as_slice() {
            [views, subs, ..] => format!("{views} views · {subs} subscribers"),
            [views] => format!("{views} views"),
            _ => String::new(),
        };
        let cover = doc.select("meta[property='og:image']").attr("content").map(|s| s.to_string()).unwrap_or_default();
        let url = doc.select("link[rel='canonical']").attr("href").map(|s| s.to_string()).unwrap_or(list_url.clone());
        let chapters = episodes(&no, canvas)?;
        // "UP EVERY MONDAY, FRIDAY"
        let up = day.trim_start_matches("UP").trim().to_lowercase().split(' ').map(|w| if w.contains("day") { crate::regions::capital(w) } else { w.to_string() }).collect::<Vec<_>>().join(" ");
        let note = if status == "Ongoing" && !up.is_empty() { format!("New episodes {up}.") } else { String::new() };
        let book = Book {
            key: key_of(&no, canvas),
            title,
            author,
            cover,
            kind: Kind::Webtoon,
            summary,
            status,
            tags: genres,
            url,
            lang: "en".into(),
            note,
            stats,
            chapters,
            ..Default::default()
        };
        serde_json::to_value(&book).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The kept copy couldn't be read.".to_string())
}

fn episodes(no: &str, canvas: bool) -> Result<Vec<Chapter>, String> {
    let kind = if canvas { "canvas" } else { "webtoon" };
    let mut url = format!("{MOBILE}/api/v1/{kind}/{no}/episodes?pageSize=99999");
    if canvas {
        url.push_str("&readingLanguageCode=en");
    }
    let headers = [("Cookie", COOKIE), ("Referer", "https://m.webtoons.com/")];
    let v = net::json(&Req { url: &url, headers: &headers, accept: "application/json" })?;
    let list = v.pointer("/result/episodeList").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Chapter> = list
        .iter()
        .filter_map(|e| {
            let n = e.get("episodeNo")?.as_i64()?;
            let title = e.get("episodeTitle").and_then(Value::as_str).unwrap_or("").to_string();
            let link = e.get("viewerLink").and_then(Value::as_str).unwrap_or("");
            Some(Chapter {
                id: n.to_string(),
                title: unescape(&title),
                number: 0.0,
                at: e.get("exposureDateMillis").and_then(Value::as_i64).unwrap_or(0) / 1000,
                part: String::new(),
                locked: false,
                url: format!("{SITE}{link}"),
            })
        })
        .collect();
    out.sort_by_key(|c| c.id.parse::<i64>().unwrap_or(0));
    // episodes count in order, as AniList counts a webtoon's chapters: the
    // titles' own numbers start again each season ("[Season 2] Ep. 1")
    for (i, c) in out.iter_mut().enumerate() {
        c.number = (i + 1) as f64;
    }
    Ok(out)
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    let ch = book.chapter(id).map(|(_, c)| c.clone()).ok_or("WEBTOON doesn't list this episode.")?;
    if !ch.url.starts_with("https://www.webtoons.com/") {
        return Err("That isn't a WEBTOON episode.".into());
    }
    let v = net::cached(&format!("webtoon:ep:{}:{id}", book.key), DAY, || {
        let doc = page(&ch.url)?;
        let mut pages = Vec::new();
        for img in doc.select("#_imageList img._images, #_imageList > img").nodes() {
            let url = img.attr("data-url").or_else(|| img.attr("src")).map(|s| s.to_string()).unwrap_or_default();
            if url.is_empty() || url.contains("bg_transparency") {
                continue;
            }
            let w = img.attr("width").and_then(|s| s.parse::<f64>().ok()).unwrap_or(800.0);
            let h = img.attr("height").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
            pages.push(Page { url, w: w as u32, h: h as u32 });
        }
        if pages.is_empty() {
            return Err("This episode has no pictures Tubcal can show (a motion comic, perhaps). It can be read on WEBTOON.".into());
        }
        serde_json::to_value(Content::Pages { pages }).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The kept copy couldn't be read.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(split_id("95"), Some(("95".into(), false)));
        assert_eq!(split_id("c304446"), Some(("304446".into(), true)));
        assert_eq!(split_id("../x"), None);
        assert_eq!(key_of("95", false), "webtoon:95");
        assert_eq!(title_no_in("https://www.webtoons.com/en/fantasy/tower-of-god/list?title_no=95").as_deref(), Some("95"));
    }

    #[test]
    fn a_list_page() {
        let html = r#"<ul class="webtoon_list"><li><a href="https://www.webtoons.com/en/romance/x/list?title_no=6756" data-title-no="6756">
            <div class="image_wrap" data-title-unsuitable-for-children="false"><img src="https://webtoon-phinf.pstatic.net/a.jpg?type=q90"></div>
            <div class="info_text"><strong class="title">The Perfect Contract</strong><div class="genre">Romance</div><div class="view_count">1.4M</div></div></a></li></ul>"#;
        let cards = cards_in(&Document::from(html));
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].key, "webtoon:6756");
        assert_eq!(cards[0].title, "The Perfect Contract");
        assert_eq!(cards[0].line, "Romance · 1.4M");
        assert!(!cards[0].adult);
    }
}

#[cfg(test)]
mod live {
    // cargo test --bin tubcal-desktop read::webtoon::live -- --ignored --nocapture
    use super::*;

    #[test]
    #[ignore]
    fn tower_of_god() {
        let t = browse("trending").unwrap();
        println!("{} trending, first {:?}", t.len(), t.first().map(|c| (&c.title, &c.cover)));
        let b = book("95", 0).unwrap();
        println!("{} by {} [{}] {} · {} episodes; {}", b.title, b.author, b.status, b.stats, b.chapters.len(), b.note);
        let first = &b.chapters[0];
        println!("first: {} {} {}", first.id, first.number, first.title);
        let Content::Pages { pages } = chapter(&b, &first.id).unwrap() else { panic!() };
        println!("{} pictures, first {}x{}", pages.len(), pages[0].w, pages[0].h);
        let bytes = net::picture(&pages[0].url).unwrap();
        println!("{} bytes", bytes.len());
        let s = search("tower of god").unwrap();
        assert!(s.iter().any(|c| c.key == "webtoon:95"));
        let c = browse("canvas").unwrap();
        println!("{} canvas, first {:?}", c.len(), c.first().map(|c| &c.key));
    }
}

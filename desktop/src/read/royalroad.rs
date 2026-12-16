//! Royal Road: novels their authors post there, chapter by chapter, free.
//! Read from the site's own pages: its lists, a fiction's page (whose
//! chapters come as JSON in the page) and a chapter's page. Chapters an
//! author keeps for their supporters first are listed but locked.

use super::model::{Block, Book, Card, Chapter, Content, Kind, number_in};
use super::net::{self, DAY, HOUR, Req};
use super::text;
use dom_query::{Document, Selection};
use serde_json::Value;

const SITE: &str = "https://www.royalroad.com";

pub const LISTS: [(&str, &str); 6] = [
    ("trending", "Trending"),
    ("weekly-popular", "Popular this week"),
    ("best-rated", "Best rated"),
    ("rising-stars", "Rising stars"),
    ("latest-updates", "Latest updates"),
    ("complete", "Complete"),
];

fn page(url: &str) -> Result<Document, String> {
    let html = net::text(&Req::get(url))?;
    if html.contains("<title>Just a moment...</title>") {
        return Err("Royal Road asked for a browser check Tubcal can't pass. Try again later.".into());
    }
    Ok(Document::from(text::clean_page(&html)))
}

fn cards_in(doc: &Document) -> Vec<Card> {
    let mut out = Vec::new();
    for item in doc.select(".fiction-list-item").iter() {
        let a = item.select(".fiction-title a");
        let href = a.attr("href").map(|s| s.to_string()).unwrap_or_default();
        let Some(id) = id_in(&href) else { continue };
        let title = a.text().trim().to_string();
        let cover = item.select("img").attr("src").map(|s| s.to_string()).unwrap_or_default();
        let cover = if cover.contains("nocover") || !cover.starts_with("https://") { String::new() } else { cover };
        let tags: Vec<String> = item.select(".tags a, .tags .fiction-tag").iter().map(|t| t.text().trim().to_string()).filter(|s| !s.is_empty()).take(3).collect();
        let rating = item.select(".star").attr("title").map(|s| s.to_string()).unwrap_or_default();
        let stats: Vec<String> = item.select(".stats .col-sm-6 span, .row.stats span").iter().map(|s| s.text().trim().to_string()).filter(|s| !s.is_empty()).collect();
        let chapters = stats.iter().find(|s| s.to_lowercase().contains("chapter")).cloned().unwrap_or_default();
        let mut line = Vec::new();
        if !rating.is_empty() {
            line.push(format!("{rating} ★"));
        }
        if !chapters.is_empty() {
            line.push(chapters.to_lowercase());
        }
        line.extend(tags);
        let summary = item.select("[id^='description-']").text().split_whitespace().collect::<Vec<_>>().join(" ");
        out.push(Card { key: format!("rr:{id}"), title, cover, kind: Kind::WebNovel, line: line.join(" · "), summary, ..Default::default() });
    }
    out
}

fn id_in(href: &str) -> Option<String> {
    let rest = href.split("/fiction/").nth(1)?;
    let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!id.is_empty()).then_some(id)
}

pub fn browse(list: &str) -> Result<Vec<Card>, String> {
    let list = LISTS.iter().find(|(k, _)| *k == list).map(|(k, _)| *k).unwrap_or("trending");
    let v = net::cached(&format!("rr:list:{list}"), 2 * HOUR, || {
        let cards = cards_in(&page(&format!("{SITE}/fictions/{list}"))?);
        if cards.is_empty() {
            return Err("Royal Road's list came back empty.".into());
        }
        serde_json::to_value(cards).map_err(|e| e.to_string())
    })?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

pub fn search(q: &str) -> Result<Vec<Card>, String> {
    let q = q.trim();
    let url = format!("{SITE}/fictions/search?title={}", url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>());
    let v = net::cached(&format!("rr:search:{}", q.to_lowercase()), HOUR, || serde_json::to_value(cards_in(&page(&url)?)).map_err(|e| e.to_string()))?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

/// The JSON a page sets on `window.<name> = …;`.
fn window_json(html: &str, name: &str) -> Option<Value> {
    let at = html.find(&format!("window.{name} = "))?;
    let rest = &html[at + name.len() + 10..];
    let end = rest.find(";\n").or_else(|| rest.find(";\r")).or_else(|| rest.find("; "))?;
    serde_json::from_str(rest[..end].trim()).ok()
}

fn date_of(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp()).unwrap_or(0)
}

pub fn book(id: &str, ttl: i64) -> Result<Book, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("That isn't a Royal Road fiction.".into());
    }
    let v = net::cached(&format!("rr:fiction:{id}"), ttl, || {
        let url = format!("{SITE}/fiction/{id}");
        let html = net::text(&Req::get(&url))?;
        if html.contains("<title>Just a moment...</title>") {
            return Err("Royal Road asked for a browser check Tubcal can't pass. Try again later.".into());
        }
        let html = text::clean_page(&html);
        let doc = Document::from(html.as_str());
        let title = doc.select(".fic-title h1, h1.font-white").first().text().trim().to_string();
        if title.is_empty() {
            return Err("Royal Road has no such fiction.".into());
        }
        let author = doc.select(".fic-title h4 a, h4 a[href^='/profile']").first().text().trim().to_string();
        let cover = doc.select("img.thumbnail[data-type='cover'], .cover-art-container img").attr("src").map(|s| s.to_string()).unwrap_or_default();
        let cover = if cover.contains("nocover") || !cover.starts_with("https://") { String::new() } else { cover };
        let summary = paragraphs(&doc.select(".description .hidden-content, .description"));
        let tags: Vec<String> = doc.select(".tags a.fiction-tag, .tags .fiction-tag").iter().map(|t| t.text().trim().to_string()).filter(|s| !s.is_empty()).collect();
        let labels: Vec<String> = doc.select(".fiction-info .label").iter().map(|l| l.text().trim().to_uppercase()).collect();
        let status = if labels.iter().any(|l| l == "COMPLETED") {
            "Complete"
        } else if labels.iter().any(|l| l == "HIATUS") {
            "On hiatus"
        } else if labels.iter().any(|l| l == "DROPPED" || l == "STUB") {
            "Stopped"
        } else {
            "Ongoing"
        };
        let rating = html.split("\"ratingValue\":").nth(1).and_then(|r| r.split([',', '}']).next()).and_then(|r| r.trim().parse::<f64>().ok());
        let count = html.split("\"ratingCount\":").nth(1).and_then(|r| r.split([',', '}']).next()).and_then(|r| r.trim().parse::<i64>().ok());
        let stats = match (rating, count) {
            (Some(r), Some(c)) => format!("{r:.2} ★ · {} ratings", crate::fmt::grouped(c)),
            (Some(r), None) => format!("{r:.2} ★"),
            _ => String::new(),
        };
        let list = window_json(&html, "chapters").and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let volumes = window_json(&html, "volumes").and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let volume_title = |vid: i64| volumes.iter().find(|v| v.get("id").and_then(Value::as_i64) == Some(vid)).and_then(|v| v.get("title")).and_then(Value::as_str).unwrap_or("").to_string();
        let mut chapters: Vec<Chapter> = list
            .iter()
            .filter(|c| c.get("visible").and_then(Value::as_i64).unwrap_or(1) != 0)
            .filter_map(|c| {
                let cid = c.get("id")?.as_i64()?;
                let t = c.get("title").and_then(Value::as_str).unwrap_or("").to_string();
                let rel = c.get("url").and_then(Value::as_str).unwrap_or("");
                Some(Chapter {
                    id: cid.to_string(),
                    number: 0.0,
                    title: t,
                    at: date_of(c.get("date").and_then(Value::as_str).unwrap_or("")),
                    part: c.get("volumeId").and_then(Value::as_i64).map(volume_title).unwrap_or_default(),
                    locked: c.get("isUnlocked").and_then(Value::as_bool) == Some(false),
                    url: if rel.starts_with('/') { format!("{SITE}{rel}") } else { format!("{SITE}/fiction/{id}/chapter/{cid}") },
                })
            })
            .collect();
        // a fiction's chapters count in order (their titles' own numbers
        // aren't reliable: "Interlude", "1.5", "Book 2, Chapter 1")
        let mut n = 0.0;
        for c in chapters.iter_mut() {
            n += 1.0;
            c.number = n;
        }
        let _ = number_in;
        let book = Book {
            key: format!("rr:{id}"),
            title,
            author,
            cover,
            kind: Kind::WebNovel,
            summary,
            status: status.into(),
            tags,
            url,
            lang: "en".into(),
            stats,
            chapters,
            ..Default::default()
        };
        serde_json::to_value(&book).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The kept copy couldn't be read.".to_string())
}

/// Plain paragraphs of a description.
pub fn paragraphs(sel: &Selection) -> String {
    let Some(n) = sel.nodes().first().cloned() else { return String::new() };
    let blocks = text::english(&n, SITE, &[]);
    blocks
        .into_iter()
        .filter_map(|b| match b {
            Block::P { plain, .. } => Some(plain),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    let ch = book.chapter(id).map(|(_, c)| c.clone()).ok_or("Royal Road doesn't list this chapter.")?;
    if ch.locked {
        return Err("The author keeps this chapter for their supporters for now. It can be read on Royal Road.".into());
    }
    if !ch.url.starts_with("https://www.royalroad.com/") {
        return Err("That isn't a Royal Road chapter.".into());
    }
    let v = net::cached(&format!("rr:chapter:{id}"), 7 * DAY, || {
        let html = net::text(&Req::get(&ch.url))?;
        if html.contains("<title>Just a moment...</title>") {
            return Err("Royal Road asked for a browser check Tubcal can't pass. Try again later.".into());
        }
        let doc = Document::from(text::clean_page(&html));
        let hide = text::hidden_classes(&doc);
        let Some(body) = doc.select(".chapter-inner.chapter-content, .chapter-content").nodes().first().cloned() else {
            return Err("Royal Road's chapter page had no chapter in it.".into());
        };
        let notes: Vec<_> = doc.select(".author-note-portlet").nodes().to_vec();
        let mut blocks = Vec::new();
        // a note before the chapter comes before its text in the page
        let body_html = Selection::from(body.clone()).html().to_string();
        let page_html = doc.html().to_string();
        let body_at = page_html.find(&body_html[..body_html.len().min(200)]).unwrap_or(usize::MAX);
        let mut after = Vec::new();
        for n in &notes {
            let s = Selection::from(n.clone());
            let Some(inner) = s.select(".author-note").nodes().first().cloned() else { continue };
            let Some(note) = text::note(&inner, SITE) else { continue };
            let note_html = s.html().to_string();
            let at = page_html.find(&note_html[..note_html.len().min(200)]).unwrap_or(0);
            if at < body_at {
                blocks.push(note);
            } else {
                after.push(note);
            }
        }
        blocks.extend(text::english(&body, SITE, &hide));
        blocks.extend(after);
        if blocks.is_empty() {
            return Err("This chapter is empty.".into());
        }
        serde_json::to_value(Content::Text { blocks }).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The kept copy couldn't be read.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_page_json() {
        assert_eq!(id_in("/fiction/21220/mother-of-learning").as_deref(), Some("21220"));
        assert_eq!(id_in("/profile/100"), None);
        let html = "x\nwindow.chapters = [{\"id\":1,\"title\":\"One\"}];\n window.volumes = [];\n";
        let v = window_json(html, "chapters").unwrap();
        assert_eq!(v[0]["title"], "One");
        assert_eq!(window_json(html, "volumes").unwrap(), serde_json::json!([]));
        assert!(book("1/../2", 0).is_err());
    }
}

#[cfg(test)]
mod live {
    // cargo test --bin tubcal-desktop read::royalroad::live -- --ignored --nocapture
    use super::*;

    #[test]
    #[ignore]
    fn mother_of_learning() {
        let t = browse("best-rated").unwrap();
        println!("{} best rated, first {:?}", t.len(), t.first().map(|c| (&c.title, &c.line, &c.cover)));
        let b = book("21220", 0).unwrap();
        println!("{} by {} [{}] {} · {} chapters", b.title, b.author, b.status, b.stats, b.chapters.len());
        println!("{}", &b.summary[..b.summary.len().min(200)]);
        let Content::Text { blocks } = chapter(&b, &b.chapters[0].id).unwrap() else { panic!() };
        println!("{} blocks", blocks.len());
        for x in blocks.iter().take(4) {
            println!("  {x:?}");
        }
        assert!(!format!("{blocks:?}").contains("without the author"), "the hidden line is gone");
        let s = search("mother of learning").unwrap();
        assert!(s.iter().any(|c| c.key == "rr:21220"));
    }
}

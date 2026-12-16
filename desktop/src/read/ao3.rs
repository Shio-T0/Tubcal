//! Archive of Our Own: fan works, posted by their authors, free. A work's
//! chapters come from its chapter index; its words from the download AO3
//! offers for reading elsewhere (`/downloads/<id>/work.html`: the whole work
//! in one page), so a long work costs the site two requests, not one a
//! chapter. AO3 asks programs to go slowly: one request every five seconds.
//!
//! Works rated Explicit are marked adult (left out unless you choose).

use super::model::{Block, Book, Card, Chapter, Content, Kind};
use super::net::{self, DAY, HOUR, Req};
use super::text;
use dom_query::{Document, NodeRef, Selection};

const SITE: &str = "https://archiveofourown.org";

pub const LISTS: [(&str, &str); 3] = [("week", "Most kudos, updated this week"), ("month", "Most kudos, updated this month"), ("ever", "Most kudos ever")];

fn page(url: &str) -> Result<Document, String> {
    let html = net::text(&Req::get(url))?;
    Ok(Document::from(text::clean_page(&html)))
}

fn search_url(query: &str, revised: &str) -> String {
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    format!(
        "{SITE}/works/search?work_search%5Bquery%5D={}&work_search%5Brevised_at%5D={}&work_search%5Blanguage_id%5D=en&work_search%5Bsort_column%5D=kudos_count&work_search%5Bsort_direction%5D=desc",
        enc(query),
        enc(revised)
    )
}

fn figure(item: &Selection, class: &str) -> String {
    item.select(&format!("dl.stats dd.{class}")).text().trim().to_string()
}

fn cards_in(doc: &Document) -> Vec<Card> {
    let mut out = Vec::new();
    for item in doc.select("li.work.blurb").iter() {
        let a = item.select("h4.heading a").first();
        let href = a.attr("href").map(|s| s.to_string()).unwrap_or_default();
        let Some(id) = href.strip_prefix("/works/").map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>()).filter(|s| !s.is_empty()) else { continue };
        let title = a.text().trim().to_string();
        let author = item.select("h4.heading a[rel='author']").iter().map(|x| x.text().trim().to_string()).collect::<Vec<_>>().join(", ");
        let author = if author.is_empty() { "Anonymous".to_string() } else { author };
        let fandoms: Vec<String> = item.select("h5.fandoms a.tag").iter().map(|x| short_fandom(&x.text())).take(2).collect();
        let rating = item.select(".required-tags span.rating").attr("title").map(|s| s.to_string()).unwrap_or_default();
        let words = figure(&item, "words");
        let chapters = figure(&item, "chapters");
        let kudos = figure(&item, "kudos");
        let mut line = fandoms.clone();
        if !words.is_empty() {
            line.push(format!("{words} words"));
        }
        if !chapters.is_empty() {
            let done = chapters.split('/').next().unwrap_or("").trim().to_string();
            line.push(if chapters.ends_with("/?") { format!("{done} ch. so far") } else { format!("{done} ch.") });
        }
        if !kudos.is_empty() {
            line.push(format!("{kudos} kudos"));
        }
        let summary = item.select("blockquote.summary").text().split_whitespace().collect::<Vec<_>>().join(" ");
        out.push(Card {
            key: format!("ao3:{id}"),
            title,
            author,
            kind: Kind::WebNovel,
            line: line.join(" · "),
            summary,
            adult: rating == "Explicit",
            ..Default::default()
        });
    }
    out
}

/// "Re:ゼロから始める異世界生活 | Re:Zero Starting Life in Another World (Anime)"
/// reads as "Re:Zero Starting Life in Another World".
fn short_fandom(s: &str) -> String {
    let s = s.trim();
    let s = s.rsplit(" | ").next().unwrap_or(s);
    let s = s.trim_end_matches(" - All Media Types").trim_end_matches(" (Anime)").trim_end_matches(" (Manga)");
    s.to_string()
}

pub fn browse(list: &str) -> Result<Vec<Card>, String> {
    let (key, revised) = match list {
        "month" => ("month", "< 1 month"),
        "ever" => ("ever", ""),
        _ => ("week", "< 1 week"),
    };
    let v = net::cached(&format!("ao3:list:{key}"), 6 * HOUR, || {
        let cards = cards_in(&page(&search_url("", revised))?);
        if cards.is_empty() {
            return Err("Archive of Our Own's list came back empty.".into());
        }
        serde_json::to_value(cards).map_err(|e| e.to_string())
    })?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

pub fn search(q: &str) -> Result<Vec<Card>, String> {
    let q = q.trim();
    let v = net::cached(&format!("ao3:search:{}", q.to_lowercase()), 6 * HOUR, || serde_json::to_value(cards_in(&page(&search_url(q, ""))?)).map_err(|e| e.to_string()))?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

fn date_of(s: &str) -> i64 {
    chrono::NaiveDate::parse_from_str(s.trim().trim_matches(['(', ')']), "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(12, 0, 0)).map(|d| d.and_utc().timestamp()).unwrap_or(0)
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())
}

pub fn book(id: &str, ttl: i64) -> Result<Book, String> {
    if !valid(id) {
        return Err("That isn't an Archive of Our Own work.".into());
    }
    let v = net::cached(&format!("ao3:work:{id}"), ttl, || {
        let nav = page(&format!("{SITE}/works/{id}/navigate?view_adult=true"))?;
        let mut chapters: Vec<Chapter> = nav
            .select("ol.chapter.index li")
            .iter()
            .filter_map(|li| {
                let a = li.select("a").first();
                let href = a.attr("href")?.to_string();
                let cid: String = href.rsplit('/').next()?.chars().take_while(|c| c.is_ascii_digit()).collect();
                if cid.is_empty() {
                    return None;
                }
                let name = a.text().trim().to_string();
                // "3. This is not how it ends": the number is the index's own
                let title = name.split_once(". ").filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit())).map(|(_, t)| t.to_string()).unwrap_or(name);
                Some(Chapter { id: cid.clone(), title, number: 0.0, at: date_of(&li.select(".datetime").text()), part: String::new(), locked: false, url: format!("{SITE}/works/{id}/chapters/{cid}") })
            })
            .collect();
        if chapters.is_empty() {
            let restricted = nav.select("p.notice, div.flash.notice").text().to_lowercase();
            return Err(if restricted.contains("log in") || restricted.contains("registered users") {
                "Only people signed in to Archive of Our Own can read this work.".into()
            } else {
                "Archive of Our Own has no such work.".into()
            });
        }
        for (i, c) in chapters.iter_mut().enumerate() {
            c.number = (i + 1) as f64;
        }
        let heading = nav.select("h2.heading");
        let mut book = Book {
            key: format!("ao3:{id}"),
            title: heading.select("a").first().text().trim().to_string(),
            author: heading.select("a[rel='author']").iter().map(|a| a.text().trim().to_string()).collect::<Vec<_>>().join(", "),
            kind: Kind::WebNovel,
            url: format!("{SITE}/works/{id}"),
            lang: "en".into(),
            ..Default::default()
        };
        if book.author.is_empty() {
            book.author = "Anonymous".into();
        }
        // the words, all at once; if that fails, chapters are read one by one
        if let Ok(whole) = net::text(&Req::get(&format!("{SITE}/downloads/{id}/work.html"))) {
            let doc = Document::from(text::clean_page(&whole));
            read_preface(&doc, &mut book);
            let parts = read_chapters(&doc);
            if parts.len() == chapters.len() {
                for (c, blocks) in chapters.iter().zip(parts) {
                    if !blocks.is_empty() {
                        net::put(&format!("ao3:ch:{}", c.id), &serde_json::to_value(Content::Text { blocks }).unwrap_or_default());
                    }
                }
            }
        }
        book.chapters = chapters;
        serde_json::to_value(&book).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The kept copy couldn't be read.".to_string())
}

/// Rating, fandoms, tags, figures and summary from the download's preface.
fn read_preface(doc: &Document, book: &mut Book) {
    let meta = doc.select("#preface .meta dl.tags");
    let mut field = String::new();
    let mut fandoms = Vec::new();
    let mut tags = Vec::new();
    for n in meta.select("dt, dd").iter() {
        let tag = n.nodes().first().and_then(|x| x.node_name()).map(|x| x.to_string()).unwrap_or_default();
        if tag == "dt" {
            field = n.text().trim().trim_end_matches(':').to_string();
            continue;
        }
        let values: Vec<String> = n.select("a").iter().map(|a| a.text().trim().to_string()).collect();
        match field.as_str() {
            "Rating" => {
                let r = n.text().trim().to_string();
                book.adult = r == "Explicit";
                if !r.is_empty() && r != "Not Rated" {
                    tags.insert(0, r);
                }
            }
            "Fandom" | "Fandoms" => fandoms.extend(values.iter().map(|f| short_fandom(f))),
            "Additional Tags" => tags.extend(values.into_iter().take(8)),
            "Stats" => {
                let s = n.text().split_whitespace().collect::<Vec<_>>().join(" ");
                let words = s.split("Words: ").nth(1).and_then(|w| w.split(' ').next()).unwrap_or("");
                let ch = s.split("Chapters: ").nth(1).and_then(|w| w.split(' ').next()).unwrap_or("");
                book.status = if ch.ends_with("/?") || ch.split('/').next() != ch.split('/').nth(1) { "Ongoing".into() } else { "Complete".into() };
                if !words.is_empty() {
                    book.stats = format!("{words} words");
                }
            }
            _ => {}
        }
    }
    let mut all = fandoms.clone();
    all.extend(tags);
    book.tags = all;
    if !fandoms.is_empty() {
        book.note = format!("A fan work of {}.", join_and(&fandoms));
    }
    if let Some(summary) = doc.select("#preface blockquote.userstuff").nodes().first() {
        book.summary = text::english(summary, SITE, &[])
            .into_iter()
            .filter_map(|b| if let Block::P { plain, .. } = b { Some(plain) } else { None })
            .collect::<Vec<_>>()
            .join("\n\n");
    }
}

fn join_and(xs: &[String]) -> String {
    match xs {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Each chapter's blocks, in order: its notes (a note), its text, its end
/// notes (a note).
fn read_chapters(doc: &Document) -> Vec<Vec<Block>> {
    let Some(root) = doc.select("#chapters").nodes().first().cloned() else { return Vec::new() };
    let mut out: Vec<Vec<Block>> = Vec::new();
    let mut current: Option<Vec<Block>> = None;
    for child in root.children().into_iter().filter(NodeRef::is_element) {
        let class = child.attr("class").map(|s| s.to_string()).unwrap_or_default();
        let id = child.attr("id").map(|s| s.to_string()).unwrap_or_default();
        let s = Selection::from(child.clone());
        if id.starts_with("endnotes") || class.contains("endnotes") {
            for q in s.select("blockquote.userstuff").nodes() {
                if let Some(n) = text::note(q, SITE) {
                    current.get_or_insert_with(Vec::new).push(n);
                }
            }
        } else if class.contains("meta") {
            if let Some(c) = current.take() {
                out.push(c);
            }
            let mut blocks = Vec::new();
            for q in s.select("blockquote.userstuff").nodes() {
                if let Some(n) = text::note(q, SITE) {
                    blocks.push(n);
                }
            }
            current = Some(blocks);
        } else if class.contains("userstuff") {
            current.get_or_insert_with(Vec::new).extend(text::english(&child, SITE, &[]));
        }
    }
    if let Some(c) = current {
        out.push(c);
    }
    out
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    let ch = book.chapter(id).map(|(_, c)| c.clone()).ok_or("Archive of Our Own doesn't list this chapter.")?;
    if !valid(id) || !ch.url.starts_with("https://archiveofourown.org/") {
        return Err("That isn't an Archive of Our Own chapter.".into());
    }
    let v = net::cached(&format!("ao3:ch:{id}"), 30 * DAY, || {
        let doc = page(&format!("{}?view_adult=true", ch.url))?;
        let mut blocks = Vec::new();
        for q in doc.select("#chapters .chapter > .preface:not(.end) .notes blockquote.userstuff, #chapters .preface.group .notes blockquote.userstuff").nodes() {
            if let Some(n) = text::note(q, SITE) {
                blocks.push(n);
            }
        }
        let Some(body) = doc.select("#chapters div.userstuff[role='article'], #chapters div.userstuff").nodes().first().cloned() else {
            return Err("Archive of Our Own's chapter page had no chapter in it.".into());
        };
        for h in Selection::from(body.clone()).select("h3.landmark").nodes() {
            h.remove_from_parent();
        }
        blocks.extend(text::english(&body, SITE, &[]));
        for q in doc.select("#chapters .end.notes blockquote.userstuff").nodes() {
            if let Some(n) = text::note(q, SITE) {
                blocks.push(n);
            }
        }
        serde_json::to_value(Content::Text { blocks }).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The kept copy couldn't be read.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fandoms_and_dates() {
        assert_eq!(short_fandom("Re:ゼロから始める異世界生活 | Re:Zero Starting Life in Another World (Anime)"), "Re:Zero Starting Life in Another World");
        assert_eq!(short_fandom("Harry Potter - J. K. Rowling"), "Harry Potter - J. K. Rowling");
        assert!(date_of("(2022-10-26)") > 1_600_000_000);
        assert_eq!(join_and(&["A".into(), "B".into(), "C".into()]), "A, B and C");
        assert!(book("1;2", 0).is_err());
    }

    #[test]
    fn a_download_splits_into_chapters() {
        let html = r#"<div id="preface"><div class="meta"><dl class="tags"><dt>Rating:</dt><dd><a>Teen And Up Audiences</a></dd>
            <dt>Fandom:</dt><dd><a>X | Some Show (Anime)</a></dd><dt>Stats:</dt><dd>Published: 2022-10-26 Words: 52,091 Chapters: 7/?</dd></dl></div>
            <blockquote class="userstuff"><p>The summary.</p></blockquote></div>
            <div id="chapters" class="userstuff">
              <div class="meta group"><h2 class="heading">Chapter 1</h2><p>Notes</p><blockquote class="userstuff"><p>A note.</p></blockquote></div>
              <div class="userstuff"><p>One.</p></div>
              <div class="meta group"><h2 class="heading">Chapter 2</h2></div>
              <div class="userstuff"><p>Two.</p></div>
              <div class="meta" id="endnotes2"><p>Chapter End Notes</p><blockquote class="userstuff"><p>Thanks.</p></blockquote></div>
            </div>"#;
        let doc = Document::from(html);
        let mut b = Book::default();
        read_preface(&doc, &mut b);
        assert_eq!(b.status, "Ongoing");
        assert_eq!(b.stats, "52,091 words");
        assert_eq!(b.summary, "The summary.");
        assert_eq!(b.note, "A fan work of Some Show.");
        assert!(!b.adult);
        let ch = read_chapters(&doc);
        assert_eq!(ch.len(), 2);
        assert!(matches!(&ch[0][0], Block::Note { plain, .. } if plain == "A note."));
        assert!(matches!(&ch[0][1], Block::P { plain, .. } if plain == "One."));
        assert!(matches!(&ch[1][1], Block::Note { plain, .. } if plain == "Thanks."));
    }
}

#[cfg(test)]
mod live {
    // cargo test --bin tubcal-desktop read::ao3::live -- --ignored --nocapture
    use super::*;

    #[test]
    #[ignore]
    fn a_work() {
        let b = book("42653307", 0).unwrap();
        println!("{} by {} [{}] {} · {} chapters · {:?}", b.title, b.author, b.status, b.stats, b.chapters.len(), b.tags);
        let Content::Text { blocks } = chapter(&b, &b.chapters[1].id).unwrap() else { panic!() };
        println!("{} blocks; {:?}", blocks.len(), blocks.first());
        let w = browse("week").unwrap();
        println!("{} this week, first {:?}", w.len(), w.first().map(|c| (&c.title, &c.line)));
    }
}

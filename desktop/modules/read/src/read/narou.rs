//! Syosetu (小説家になろう, "Let's become a novelist"): Japanese web novels,
//! posted by their authors, free. Many light novels began here. Lists and
//! search come from Syosetu's own API (JSON, no key); a novel's contents and
//! its episodes from its pages, a hundred episodes to a contents page.

use super::model::{Book, Card, Chapter, Content, Kind};
use super::net::{self, DAY, HOUR, Req};
use super::text;
use dom_query::Document;
use serde_json::Value;

const API: &str = "https://api.syosetu.com/novelapi/api/";
const SITE: &str = "https://ncode.syosetu.com";

pub const LISTS: [(&str, &str); 4] = [("dailypoint", "Rising today"), ("weeklypoint", "This week"), ("monthlypoint", "This month"), ("hyoka", "Highest rated")];

/// An ncode: n, four digits, one or two letters ("n1765nd").
fn valid(ncode: &str) -> bool {
    let s = ncode.as_bytes();
    s.len() >= 6 && s.len() <= 10 && s[0] == b'n' && ncode[1..].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Syosetu's genres (its `genre` numbers), in English.
fn genre(n: i64) -> &'static str {
    match n {
        101 => "Romance (other world)",
        102 => "Romance (real world)",
        201 => "High fantasy",
        202 => "Low fantasy",
        301 => "Literary",
        302 => "Human drama",
        303 => "History",
        304 => "Mystery",
        305 => "Horror",
        306 => "Action",
        307 => "Comedy",
        401 => "VR game",
        402 => "Space",
        403 => "Science fiction",
        404 => "Panic",
        9901 => "Fairy tale",
        9902 => "Poetry",
        9903 => "Essay",
        9904 => "Replay",
        9999 => "Other",
        _ => "",
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn n(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or(0)
}

fn card_of(v: &Value) -> Option<Card> {
    let ncode = s(v, "ncode").to_lowercase();
    if !valid(&ncode) {
        return None;
    }
    let episodes = n(v, "general_all_no");
    let short = n(v, "novel_type") == 2;
    let mut line = vec![genre(n(v, "genre")).to_string()];
    line.push(if short { "short story".into() } else { format!("{episodes} episodes") });
    if n(v, "end") == 0 && !short {
        line.push("complete".into());
    }
    let favs = n(v, "fav_novel_cnt");
    if favs > 0 {
        line.push(format!("{} bookmarks", crate::fmt::grouped(favs)));
    }
    Some(Card {
        key: format!("narou:{ncode}"),
        title: s(v, "title"),
        author: s(v, "writer"),
        kind: Kind::WebNovel,
        line: line.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
        summary: s(v, "story").replace("\r\n", "\n"),
        ..Default::default()
    })
}

fn api(query: &str) -> Result<Vec<Value>, String> {
    let url = format!("{API}?out=json&{query}");
    let v = net::json(&Req { url: &url, headers: &[], accept: "application/json" })?;
    let list = v.as_array().cloned().unwrap_or_default();
    // the first element is {allcount}
    Ok(list.into_iter().skip(1).collect())
}

pub fn browse(list: &str) -> Result<Vec<Card>, String> {
    let order = LISTS.iter().find(|(k, _)| *k == list).map(|(k, _)| *k).unwrap_or("dailypoint");
    let v = net::cached(&format!("narou:list:{order}"), 2 * HOUR, || {
        let cards: Vec<Card> = api(&format!("order={order}&lim=40"))?.iter().filter_map(card_of).collect();
        if cards.is_empty() {
            return Err("Syosetu returned an empty list.".into());
        }
        serde_json::to_value(cards).map_err(|e| e.to_string())
    })?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

pub fn search(q: &str) -> Result<Vec<Card>, String> {
    let q = q.trim();
    let word: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    let v = net::cached(&format!("narou:search:{}", q.to_lowercase()), HOUR, || {
        serde_json::to_value(api(&format!("word={word}&order=hyoka&lim=40"))?.iter().filter_map(card_of).collect::<Vec<_>>()).map_err(|e| e.to_string())
    })?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

fn date_of(s: &str) -> i64 {
    // "2026/12/13 21:11" in Japan's time
    let s = s.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    chrono::NaiveDateTime::parse_from_str(&s, "%Y/%m/%d %H:%M").map(|d| d.and_utc().timestamp() - 9 * 3600).unwrap_or(0)
}

fn page(url: &str) -> Result<Document, String> {
    // Syosetu asks before showing an R15 novel's text to a first visit
    let headers = [("Cookie", "over18=yes")];
    let html = net::text(&Req { url, headers: &headers, accept: "text/html" })?;
    Ok(Document::from(text::clean_page(&html)))
}

/// One contents page's episodes, with the part (章) each is in.
fn contents_page(doc: &Document, ncode: &str, part: &mut String) -> Vec<Chapter> {
    let mut out = Vec::new();
    for el in doc.select(".p-eplist > *").iter() {
        let class = el.attr("class").map(|s| s.to_string()).unwrap_or_default();
        if class.contains("p-eplist__chapter-title") {
            *part = el.text().trim().to_string();
        } else if class.contains("p-eplist__sublist") {
            let a = el.select("a.p-eplist__subtitle");
            let href = a.attr("href").map(|s| s.to_string()).unwrap_or_default();
            let Some(no) = href.trim_matches('/').rsplit('/').next().filter(|x| x.chars().all(|c| c.is_ascii_digit()) && !x.is_empty()).map(str::to_string) else { continue };
            let date = el.select(".p-eplist__update").text();
            out.push(Chapter {
                id: no.clone(),
                title: a.text().trim().to_string(),
                number: no.parse().unwrap_or(0.0),
                at: date_of(date.trim()),
                part: part.clone(),
                locked: false,
                url: format!("{SITE}/{ncode}/{no}/"),
            });
        }
    }
    out
}

pub fn book(id: &str, ttl: i64) -> Result<Book, String> {
    let ncode = id.to_lowercase();
    if !valid(&ncode) {
        return Err("That isn't a Syosetu novel.".into());
    }
    let v = net::cached(&format!("narou:novel:{ncode}"), ttl, || {
        let info = api(&format!("ncode={ncode}"))?.into_iter().next().ok_or("Syosetu has no such novel (it may have been taken down).")?;
        let total = n(&info, "general_all_no").max(1);
        let short = n(&info, "novel_type") == 2;
        let mut chapters = Vec::new();
        if short {
            chapters.push(Chapter { id: "0".into(), title: s(&info, "title"), number: 1.0, at: date_of(&s(&info, "general_firstup").replace('-', "/")), part: String::new(), locked: false, url: format!("{SITE}/{ncode}/") });
        } else {
            let pages = (total + 99) / 100;
            let mut part = String::new();
            for p in 1..=pages {
                let url = if p == 1 { format!("{SITE}/{ncode}/") } else { format!("{SITE}/{ncode}/?p={p}") };
                // a full contents page changes only when an episode is revised
                let key = format!("narou:contents:{ncode}:{p}");
                let ttl = if p < pages { 7 * DAY } else { 0 };
                let got = net::cached(&key, ttl, || {
                    let mut part_here = String::new();
                    let doc = page(&url)?;
                    let eps = contents_page(&doc, &ncode, &mut part_here);
                    serde_json::to_value(eps).map_err(|e| e.to_string())
                })?;
                let mut eps: Vec<Chapter> = serde_json::from_value(got).unwrap_or_default();
                // a part that began on an earlier page carries over
                for c in eps.iter_mut() {
                    if c.part.is_empty() {
                        c.part = part.clone();
                    } else {
                        part = c.part.clone();
                    }
                }
                chapters.extend(eps);
            }
        }
        let tags: Vec<String> = std::iter::once(genre(n(&info, "genre")).to_string()).chain(s(&info, "keyword").split_whitespace().map(str::to_string)).filter(|x| !x.is_empty()).take(10).collect();
        let status = if short || n(&info, "end") == 0 {
            "Complete"
        } else if n(&info, "isstop") == 1 {
            "On hiatus"
        } else {
            "Ongoing"
        };
        let chars = n(&info, "length");
        let book = Book {
            key: format!("narou:{ncode}"),
            title: s(&info, "title"),
            author: s(&info, "writer"),
            kind: Kind::WebNovel,
            summary: s(&info, "story").replace("\r\n", "\n"),
            status: status.into(),
            tags,
            url: format!("{SITE}/{ncode}/"),
            lang: "ja".into(),
            stats: format!("{} characters · {} bookmarks", crate::fmt::grouped(chars), crate::fmt::grouped(n(&info, "fav_novel_cnt"))),
            chapters,
            ..Default::default()
        };
        serde_json::to_value(&book).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The saved copy couldn't be read.".to_string())
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    let ch = book.chapter(id).map(|(_, c)| c.clone()).ok_or("Syosetu doesn't list this episode.")?;
    if !ch.url.starts_with("https://ncode.syosetu.com/") {
        return Err("That isn't a Syosetu episode.".into());
    }
    let v = net::cached(&format!("narou:ep:{}:{id}", book.key), 30 * DAY, || {
        let doc = page(&ch.url)?;
        let mut blocks = Vec::new();
        let texts = doc.select(".p-novel__body .js-novel-text");
        if texts.is_empty() {
            return Err("Syosetu returned a page without the episode.".into());
        }
        for t in texts.nodes() {
            let class = t.attr("class").map(|s| s.to_string()).unwrap_or_default();
            let part = text::japanese(t, &ch.url);
            if class.contains("--preface") || class.contains("--afterword") {
                let plain = part.iter().filter_map(|b| if let super::model::Block::P { plain, .. } = b { Some(plain.clone()) } else { None }).collect::<Vec<_>>().join("\n");
                if !plain.trim().is_empty() {
                    if class.contains("--afterword") {
                        blocks.push(super::model::Block::Rule);
                    }
                    blocks.push(super::model::Block::Note { md: String::new(), plain });
                    if class.contains("--preface") {
                        blocks.push(super::model::Block::Rule);
                    }
                }
            } else {
                blocks.extend(part);
            }
        }
        serde_json::to_value(Content::Text { blocks }).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The saved copy couldn't be read.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ncodes_and_contents() {
        assert!(valid("n1765nd"));
        assert!(!valid("n1765nd/../x"));
        assert!(!valid("x1765nd"));
        let html = r#"<div class="p-eplist"><div class="p-eplist__chapter-title">第一章</div>
            <div class="p-eplist__sublist"><a href="/n1765nd/1/" class="p-eplist__subtitle"> １　断罪 </a><div class="p-eplist__update"> 2026/12/13 21:11 <span>（改）</span></div></div>
            <div class="p-eplist__sublist"><a href="/n1765nd/2/" class="p-eplist__subtitle"> ２　騎士 </a><div class="p-eplist__update"> 2026/12/14 09:00 </div></div></div>"#;
        let mut part = String::new();
        let eps = contents_page(&Document::from(html), "n1765nd", &mut part);
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].title, "１　断罪");
        assert_eq!(eps[1].number, 2.0);
        assert_eq!(eps[0].part, "第一章");
        assert_eq!(eps[0].at, chrono::NaiveDate::from_ymd_opt(2026, 12, 13).unwrap().and_hms_opt(12, 11, 0).unwrap().and_utc().timestamp());
    }
}

#[cfg(test)]
mod live {
    // cargo test --bin tubcal-desktop read::narou::live -- --ignored --nocapture
    use super::*;

    #[test]
    #[ignore]
    fn rising_today() {
        let l = browse("dailypoint").unwrap();
        println!("{} rising, first {:?}", l.len(), l.first().map(|c| (&c.title, &c.line)));
        let b = book(l[0].key.trim_start_matches("narou:"), 0).unwrap();
        println!("{} by {} [{}] {} · {} episodes; part {:?}", b.title, b.author, b.status, b.stats, b.chapters.len(), b.chapters[0].part);
        let Content::Text { blocks } = chapter(&b, &b.chapters[0].id).unwrap() else { panic!() };
        println!("{} blocks", blocks.len());
        for x in blocks.iter().take(5) {
            println!("  {x:?}");
        }
        let s = search("転生").unwrap();
        println!("{} found", s.len());
    }
}

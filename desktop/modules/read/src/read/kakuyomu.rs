//! Kakuyomu (カクヨム): Japanese web novels, posted by their authors, free;
//! run by Kadokawa, whose light novels often begin here. Its pages carry
//! their data as JSON (`__NEXT_DATA__`, an Apollo cache of records that
//! refer to each other: `{"__ref": "Work:<id>"}`); an episode's text is in
//! its page's HTML.

use super::model::{Book, Card, Chapter, Content, Kind};
use super::net::{self, DAY, HOUR, Req};
use super::text;
use dom_query::Document;
use serde_json::Value;

const SITE: &str = "https://kakuyomu.jp";

pub const LISTS: [(&str, &str); 4] = [("daily", "Rising today"), ("weekly", "This week"), ("monthly", "This month"), ("entire", "Of all time")];

fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 24 && id.chars().all(|c| c.is_ascii_digit())
}

fn html(url: &str) -> Result<String, String> {
    Ok(text::clean_page(&net::text(&Req { url, headers: &[], accept: "text/html" })?))
}

/// The page's Apollo records.
fn apollo(html: &str) -> Result<Value, String> {
    let start = html.find("<script id=\"__NEXT_DATA__\" type=\"application/json\">").ok_or("Kakuyomu returned a page Tubcal can't read.")?;
    let rest = &html[start..];
    let open = rest.find('>').ok_or("Kakuyomu's page couldn't be read.")? + 1;
    let close = rest.find("</script>").ok_or("Kakuyomu's page couldn't be read.")?;
    let v: Value = serde_json::from_str(&rest[open..close]).map_err(|_| "Kakuyomu's page couldn't be read.".to_string())?;
    v.pointer("/props/pageProps/__APOLLO_STATE__").cloned().ok_or_else(|| "Kakuyomu returned a page Tubcal can't read.".to_string())
}

/// What a `{"__ref": …}` points at.
fn deref<'a>(state: &'a Value, v: &'a Value) -> &'a Value {
    match v.get("__ref").and_then(Value::as_str) {
        Some(r) => state.get(r).unwrap_or(&Value::Null),
        None => v,
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn n(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or(0)
}

fn genre(g: &str) -> &'static str {
    match g {
        "FANTASY" => "Other-world fantasy",
        "ACTION" => "Modern fantasy",
        "SF" => "Science fiction",
        "LOVE_STORY" => "Romance (other world)",
        "ROMANCE" => "Romance (real world)",
        "DRAMA" => "Drama",
        "HORROR" => "Horror",
        "MYSTERY" => "Mystery",
        "NONFICTION" => "Essay",
        "HISTORY" => "History",
        "CRITICISM" => "Criticism",
        "OTHERS" => "Poetry and other",
        "FAN_FICTION" => "Fan work",
        _ => "",
    }
}

fn status_of(w: &Value) -> &'static str {
    match s(w, "serialStatus").as_str() {
        "COMPLETED" => "Complete",
        _ => "Ongoing",
    }
}

fn cover_of(w: &Value) -> String {
    for k in ["adminCoverImageUrl", "promotionalImageUrl"] {
        let u = s(w, k);
        if u.starts_with("https://") {
            return u;
        }
    }
    String::new()
}

fn card_of(state: &Value, w: &Value) -> Option<Card> {
    let id = s(w, "id");
    if !valid(&id) {
        return None;
    }
    let author = deref(state, w.get("author").unwrap_or(&Value::Null));
    let author = [s(w, "alternateAuthorName"), s(author, "activityName"), s(author, "name")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
    let mut line = vec![genre(&s(w, "genre")).to_string()];
    let eps = n(w, "publicEpisodeCount");
    if eps > 0 {
        line.push(format!("{eps} episodes"));
    }
    if status_of(w) == "Complete" {
        line.push("complete".into());
    }
    let follows = n(w, "totalFollowers");
    if follows > 0 {
        line.push(format!("{} followers", crate::fmt::grouped(follows)));
    }
    let catch = s(w, "catchphrase");
    let intro = s(w, "introduction");
    Some(Card {
        key: format!("kakuyomu:{id}"),
        title: s(w, "title"),
        author,
        cover: cover_of(w),
        kind: Kind::WebNovel,
        line: line.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
        summary: if catch.is_empty() { intro } else { catch },
        adult: w.get("isSexual").and_then(Value::as_bool).unwrap_or(false),
        ..Default::default()
    })
}

/// The works a list on the page holds (`ROOT_QUERY.<field>(…).nodes`), in order.
fn listed(state: &Value, field: &str) -> Vec<Card> {
    let Some(root) = state.get("ROOT_QUERY").and_then(Value::as_object) else { return Vec::new() };
    let Some((_, conn)) = root.iter().find(|(k, _)| k.starts_with(field)) else { return Vec::new() };
    conn.get("nodes").and_then(Value::as_array).map(|nodes| nodes.iter().filter_map(|r| card_of(state, deref(state, r))).collect()).unwrap_or_default()
}

pub fn browse(list: &str) -> Result<Vec<Card>, String> {
    let period = LISTS.iter().find(|(k, _)| *k == list).map(|(k, _)| *k).unwrap_or("daily");
    let v = net::cached(&format!("kakuyomu:list:{period}"), 2 * HOUR, || {
        let state = apollo(&html(&format!("{SITE}/rankings/all/{period}?work_variation=long"))?)?;
        let cards = listed(&state, "rankedWorks");
        if cards.is_empty() {
            return Err("Kakuyomu returned an empty list.".into());
        }
        serde_json::to_value(cards).map_err(|e| e.to_string())
    })?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

pub fn search(q: &str) -> Result<Vec<Card>, String> {
    let q = q.trim();
    let enc: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    let v = net::cached(&format!("kakuyomu:search:{}", q.to_lowercase()), HOUR, || {
        let state = apollo(&html(&format!("{SITE}/search?q={enc}"))?)?;
        serde_json::to_value(listed(&state, "searchWorks")).map_err(|e| e.to_string())
    })?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

fn date_of(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp()).unwrap_or(0)
}

pub fn book(id: &str, ttl: i64) -> Result<Book, String> {
    if !valid(id) {
        return Err("That isn't a Kakuyomu work.".into());
    }
    let v = net::cached(&format!("kakuyomu:work:{id}"), ttl, || {
        let page = html(&format!("{SITE}/works/{id}"))?;
        let state = apollo(&page)?;
        let w = state.get(format!("Work:{id}")).ok_or("Kakuyomu has no such work.")?;
        let card = card_of(&state, w).ok_or("Kakuyomu has no such work.")?;
        let mut chapters = Vec::new();
        let toc = w.get("tableOfContentsV2").or_else(|| w.get("tableOfContents")).and_then(Value::as_array).cloned().unwrap_or_default();
        for part in &toc {
            let part = deref(&state, part);
            let heading = part.get("chapter").map(|c| s(deref(&state, c), "title")).unwrap_or_default();
            for e in part.get("episodeUnions").or_else(|| part.get("episodes")).and_then(Value::as_array).into_iter().flatten() {
                let e = deref(&state, e);
                let eid = s(e, "id");
                if !valid(&eid) {
                    continue;
                }
                chapters.push(Chapter {
                    id: eid.clone(),
                    title: s(e, "title"),
                    number: 0.0,
                    at: date_of(&s(e, "publishedAt")),
                    part: heading.clone(),
                    locked: false,
                    url: format!("{SITE}/works/{id}/episodes/{eid}"),
                });
            }
        }
        for (i, c) in chapters.iter_mut().enumerate() {
            c.number = (i + 1) as f64;
        }
        let og = s(w, "ogImageUrl");
        let tags: Vec<String> = std::iter::once(genre(&s(w, "genre")).to_string())
            .chain(w.get("tagLabels").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string))
            .filter(|x| !x.is_empty())
            .take(10)
            .collect();
        let catch = s(w, "catchphrase");
        let intro = s(w, "introduction");
        let book = Book {
            key: card.key,
            title: card.title,
            author: card.author,
            // the share picture is the title set on a plain card: only a real cover is kept
            cover: if card.cover.is_empty() && !og.contains("/ogimage.png") { og } else { card.cover },
            kind: Kind::WebNovel,
            summary: [catch, intro].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n\n"),
            status: status_of(w).into(),
            tags,
            url: format!("{SITE}/works/{id}"),
            lang: "ja".into(),
            adult: card.adult,
            stats: format!("{} characters · {} followers", crate::fmt::grouped(n(w, "totalCharacterCount")), crate::fmt::grouped(n(w, "totalFollowers"))),
            chapters,
            ..Default::default()
        };
        serde_json::to_value(&book).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The saved copy couldn't be read.".to_string())
}

pub fn chapter(book: &Book, id: &str) -> Result<Content, String> {
    let ch = book.chapter(id).map(|(_, c)| c.clone()).ok_or("Kakuyomu doesn't list this episode.")?;
    if !valid(id) || !ch.url.starts_with("https://kakuyomu.jp/works/") {
        return Err("That isn't a Kakuyomu episode.".into());
    }
    let v = net::cached(&format!("kakuyomu:ep:{id}"), 30 * DAY, || {
        let doc = Document::from(html(&ch.url)?);
        let Some(body) = doc.select(".widget-episodeBody").nodes().first().cloned() else {
            return Err("Kakuyomu returned a page without the episode.".into());
        };
        serde_json::to_value(Content::Text { blocks: text::japanese(&body, &ch.url) }).map_err(|e| e.to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The saved copy couldn't be read.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_refs() {
        let state = serde_json::json!({
            "ROOT_QUERY": {"rankedWorks({\"first\":100})": {"nodes": [{"__ref": "Work:1"}, {"__ref": "Work:2"}]}},
            "Work:1": {"id": "1", "title": "A", "genre": "FANTASY", "serialStatus": "COMPLETED", "publicEpisodeCount": 3, "author": {"__ref": "UserAccount:9"}, "catchphrase": "c", "isSexual": false},
            "Work:2": {"id": "x", "title": "bad id"},
            "UserAccount:9": {"activityName": "someone", "name": "s9"}
        });
        let cards = listed(&state, "rankedWorks");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].author, "someone");
        assert_eq!(cards[0].line, "Other-world fantasy · 3 episodes · complete");
        assert!(apollo("<html>nothing</html>").is_err());
        assert!(book("1/2", 0).is_err());
    }
}

#[cfg(test)]
mod live {
    // cargo test --bin tubcal-desktop read::kakuyomu::live -- --ignored --nocapture
    use super::*;

    #[test]
    #[ignore]
    fn rising_today() {
        let l = browse("daily").unwrap();
        println!("{} rising, first {:?}", l.len(), l.first().map(|c| (&c.title, &c.line, &c.author)));
        let b = book(l[0].key.trim_start_matches("kakuyomu:"), 0).unwrap();
        println!("{} by {} [{}] {} · {} episodes · cover {:?}", b.title, b.author, b.status, b.stats, b.chapters.len(), b.cover);
        let Content::Text { blocks } = chapter(&b, &b.chapters[0].id).unwrap() else { panic!() };
        println!("{} blocks", blocks.len());
        for x in blocks.iter().take(4) {
            println!("  {x:?}");
        }
        let s = search("魔王").unwrap();
        println!("{} found", s.len());
    }
}

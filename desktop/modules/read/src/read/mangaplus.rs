//! MANGA Plus, Shueisha's own reading service: its manga in English, free.
//! For most series the first three chapters and the latest three are free to
//! read (the newest for a limited time); the rest are listed but locked, and
//! the room shows them as such.
//!
//! Its server answers in protobuf (`proto`), to a request that carries a
//! session token of the app's own making (a random id for this run, as the
//! site's own pages do). A chapter's pages come scrambled: each is XOR-ed
//! with a key that comes with the chapter, and fetched with the chapter's
//! view token.

use super::model::{Book, Card, Chapter, Content, Kind, Page, number_in};
use super::net::{self, DAY, HOUR, MINUTE, Req};
use super::proto::Msg;
use serde_json::Value;
use std::sync::OnceLock;

const API: &str = "https://jumpg-webapi.tokyo-cdn.com/api";
const SITE: &str = "https://mangaplus.shueisha.co.jp";

/// The lists the room offers, by key.
pub const LISTS: [(&str, &str); 3] = [("hottest", "Popular"), ("updated", "Updated"), ("all", "Every title")];

fn session() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        // a random id in the shape of a UUID: nothing about this computer in it
        use std::hash::{BuildHasher, Hasher};
        let mut parts = [0u64; 2];
        for p in parts.iter_mut() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
            *p = h.finish();
        }
        let hex = format!("{:016x}{:016x}", parts[0], parts[1]);
        format!("{}-{}-4{}-a{}-{}", &hex[0..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..32])
    })
}

fn call(path: &str) -> Result<Vec<u8>, String> {
    let url = format!("{API}/{path}");
    let headers = [("SESSION-TOKEN", session()), ("Origin", SITE), ("Referer", "https://mangaplus.shueisha.co.jp/")];
    let b = net::bytes(&Req { url: &url, headers: &headers, accept: "*/*" })?;
    // a failure comes back as {2: {2: {1: subject, 2: body}}}
    let m = Msg::parse(&b).ok_or("MANGA Plus sent something Tubcal can't read.")?;
    if m.msg(1).is_none() {
        let popup = m.msg(2).and_then(|e| e.msg(2));
        let subject = popup.as_ref().map(|p| p.str(1)).unwrap_or_default();
        let body = popup.as_ref().map(|p| p.str(2)).unwrap_or_default();
        return Err(if subject == "Not Found" {
            "This is no longer on MANGA Plus. Free chapters are only up for a while.".into()
        } else if !body.is_empty() {
            format!("MANGA Plus says: {}", body.trim())
        } else {
            "MANGA Plus didn't answer properly.".into()
        });
    }
    Ok(b)
}

/// The success part of an answer.
fn success(b: &[u8]) -> Option<Msg<'_>> {
    Msg::parse(b)?.msg(1)
}

fn card_of(t: &Msg) -> Option<Card> {
    let id = t.int(1)?;
    // English only; a title with no language field is English
    if t.int(7).unwrap_or(0) != 0 {
        return None;
    }
    Some(Card {
        key: format!("mplus:{id}"),
        title: t.str(2),
        author: t.str(3).replace(" / ", ", "),
        cover: t.str(4),
        kind: Kind::Manga,
        ..Default::default()
    })
}

fn cards_value(cards: &[Card]) -> Value {
    serde_json::to_value(cards).unwrap_or(Value::Null)
}

fn cards_from(v: Value) -> Vec<Card> {
    serde_json::from_value(v).unwrap_or_default()
}

fn dedup(cards: Vec<Card>) -> Vec<Card> {
    let mut seen = std::collections::HashSet::new();
    cards.into_iter().filter(|c| seen.insert(c.key.clone())).collect()
}

/// Every English title (for "Every title" and for search).
fn all() -> Result<Vec<Card>, String> {
    let v = net::cached("mplus:all", DAY, || {
        let b = call("title_list/allV2")?;
        let s = success(&b).ok_or("MANGA Plus didn't answer properly.")?;
        let view = s.msg(25).ok_or("MANGA Plus sent no list.")?;
        let mut out = Vec::new();
        for group in view.msgs(1) {
            out.extend(group.msgs(2).iter().filter_map(card_of));
        }
        out.sort_by_key(|c| c.title.to_lowercase());
        Ok(cards_value(&dedup(out)))
    })?;
    Ok(cards_from(v))
}

pub fn browse(list: &str) -> Result<Vec<Card>, String> {
    match list {
        "all" => all(),
        "updated" => {
            let v = net::cached("mplus:updated", 30 * MINUTE, || {
                let b = call("web/web_homeV4?lang=eng&clang=eng")?;
                let s = success(&b).ok_or("MANGA Plus didn't answer properly.")?;
                let home = s.msg(38).ok_or("MANGA Plus sent no list.")?;
                let mut out = Vec::new();
                for group in home.msgs(2) {
                    for updated in group.msgs(2) {
                        for latest in updated.msgs(3) {
                            if let Some(c) = latest.msg(1).as_ref().and_then(card_of) {
                                out.push(c);
                            }
                        }
                    }
                }
                Ok(cards_value(&dedup(out)))
            })?;
            Ok(cards_from(v))
        }
        _ => {
            let v = net::cached("mplus:hottest", 2 * HOUR, || {
                let b = call("title_list/rankingV2?lang=eng&type=hottest&clang=eng")?;
                let s = success(&b).ok_or("MANGA Plus didn't answer properly.")?;
                let view = s.msg(37).ok_or("MANGA Plus sent no list.")?;
                let mut out = Vec::new();
                for ranked in view.msgs(3) {
                    out.extend(ranked.msgs(2).iter().filter_map(card_of));
                }
                Ok(cards_value(&dedup(out)))
            })?;
            Ok(cards_from(v))
        }
    }
}

pub fn search(q: &str) -> Result<Vec<Card>, String> {
    let q = q.trim().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut hits: Vec<(usize, Card)> = all()?
        .into_iter()
        .filter_map(|c| {
            let hay = format!("{} {}", c.title.to_lowercase(), c.author.to_lowercase());
            if !words.iter().all(|w| hay.contains(w)) {
                return None;
            }
            let rank = if c.title.to_lowercase() == q { 0 } else if c.title.to_lowercase().starts_with(&q) { 1 } else { 2 };
            Some((rank, c))
        })
        .collect();
    hits.sort_by_key(|(r, _)| *r);
    Ok(hits.into_iter().map(|(_, c)| c).take(40).collect())
}

fn chapter_of(c: &Msg, locked: bool, title_id: u64) -> Option<Chapter> {
    let id = c.int(2)?;
    let name = c.str(3);
    let sub = c.str(4);
    let now = crate::fmt::now();
    // past its end date (or with no subtitle: MANGA Plus's mark for that), it's gone
    let ends = c.int(7).unwrap_or(0) as i64;
    let gone = !c.has(4) || (ends > 0 && ends < now);
    Some(Chapter {
        id: id.to_string(),
        title: if sub.trim().is_empty() { name.clone() } else { sub.trim().to_string() },
        number: number_in(&name),
        at: c.int(6).unwrap_or(0) as i64,
        part: String::new(),
        locked: locked || gone,
        url: format!("{SITE}/viewer/{id}?title={title_id}"),
    })
}

pub fn book(id: &str, ttl: i64) -> Result<Book, String> {
    let id = id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("That isn't a MANGA Plus title.".into());
    }
    let v = net::cached(&format!("mplus:title:{id}"), ttl, || {
        let b = call(&format!("title_detailV3?title_id={id}&clang=eng"))?;
        let s = success(&b).ok_or("MANGA Plus didn't answer properly.")?;
        let d = s.msg(8).ok_or("MANGA Plus has no such title.")?;
        let t = d.msg(1).ok_or("MANGA Plus has no such title.")?;
        let title_id = t.int(1).unwrap_or(0);
        let mut chapters = Vec::new();
        for group in d.msgs(28) {
            for (field, locked) in [(2, false), (3, true), (4, false)] {
                for c in group.msgs(field) {
                    if let Some(ch) = chapter_of(&c, locked, title_id) {
                        chapters.push(ch);
                    }
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        chapters.retain(|c| seen.insert(c.id.clone()));
        let schedule = d.msg(32).and_then(|l| l.int(1)).unwrap_or(0);
        let pause_words = d.str(8);
        let status = match schedule {
            8 | 9 => "Complete",
            10 => "On hiatus",
            _ if pause_words.to_lowercase().contains("hiatus") => "On hiatus",
            _ => "Ongoing",
        };
        let book = Book {
            key: format!("mplus:{title_id}"),
            title: t.str(2),
            author: t.str(3).replace(" / ", ", "),
            cover: t.str(4),
            kind: Kind::Manga,
            summary: d.str(3).trim().to_string(),
            status: status.into(),
            tags: d.msgs(31).iter().map(|g| g.str(1)).filter(|s| !s.is_empty()).collect(),
            url: format!("{SITE}/titles/{title_id}"),
            lang: "en".into(),
            adult: false,
            note: [d.str(7), pause_words].iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n"),
            stats: String::new(),
            chapters,
            ..Default::default()
        };
        serde_json::to_value(&book).map_err(|_| "MANGA Plus sent something Tubcal can't read.".to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The saved copy couldn't be read.".to_string())
}

/// A chapter's pages. Each page's address carries what it takes to fetch
/// and unscramble it: `mplus:<key>:<view token>:<address>`.
pub fn chapter(id: &str) -> Result<Content, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("That isn't a MANGA Plus chapter.".into());
    }
    // the view token and the page addresses expire: kept for an hour only
    let v = net::cached(&format!("mplus:viewer:{id}"), HOUR, || {
        let b = call(&format!("manga_viewer_v3?chapter_id={id}&split=no&img_quality=super_high&clang=eng"))?;
        let s = success(&b).ok_or("MANGA Plus didn't answer properly.")?;
        let viewer = s.msg(10).ok_or("MANGA Plus sent no pages.")?;
        let token = viewer.str(19);
        let mut pages = Vec::new();
        for p in viewer.msgs(1) {
            let Some(mp) = p.msg(1) else { continue };
            let url = mp.str(1);
            if url.is_empty() {
                continue;
            }
            let key = mp.str(5);
            pages.push(Page {
                url: format!("mplus:{key}:{token}:{url}"),
                w: mp.int(2).unwrap_or(0) as u32,
                h: mp.int(3).unwrap_or(0) as u32,
            });
        }
        if pages.is_empty() {
            return Err("MANGA Plus sent no pages for this chapter.".into());
        }
        serde_json::to_value(Content::Pages { pages }).map_err(|_| "Couldn't keep the pages.".to_string())
    })?;
    serde_json::from_value(v).map_err(|_| "The saved copy couldn't be read.".to_string())
}

/// A page's picture, unscrambled. `rest` is what follows `mplus:`.
pub fn page(rest: &str) -> Result<Vec<u8>, String> {
    let mut parts = rest.splitn(3, ':');
    let (key, token, url) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if !url.starts_with("https://") || !net::host_of(url).ends_with(".tokyo-cdn.com") {
        return Err("Not a MANGA Plus page.".into());
    }
    let mut b = net::picture_with(url, &[("Plus-Vw-Token", token), ("Referer", "https://mangaplus.shueisha.co.jp/")])?;
    if !key.is_empty() {
        let k = unhex(key).ok_or("The page's key can't be read.")?;
        unscramble(&mut b, &k);
    }
    Ok(b)
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || s.is_empty() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

fn unscramble(b: &mut [u8], key: &[u8]) {
    for (i, byte) in b.iter_mut().enumerate() {
        *byte ^= key[i % key.len()];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_scrambling() {
        assert_eq!(unhex("ff00a1"), Some(vec![0xff, 0x00, 0xa1]));
        assert_eq!(unhex("abc"), None);
        let mut b = vec![0xff, 0xd8, 0xff, 0xe0];
        let k = [0x12, 0x34];
        unscramble(&mut b, &k);
        unscramble(&mut b, &k);
        assert_eq!(b, vec![0xff, 0xd8, 0xff, 0xe0]);
        assert!(page("abc:def:https://example.com/x.jpg").is_err());
        assert!(book("../etc", 0).is_err());
        let s = session();
        assert_eq!(s.len(), 36);
        assert_eq!(s.matches('-').count(), 4);
    }
}

#[cfg(test)]
mod live {
    // cargo test --bin tubcal-desktop read::mangaplus::live -- --ignored --nocapture
    use super::*;

    #[test]
    #[ignore]
    fn one_piece() {
        let hot = browse("hottest").unwrap();
        println!("{} popular, first {:?}", hot.len(), hot.first().map(|c| &c.title));
        let b = book("100020", 0).unwrap();
        println!("{} by {} [{}] {} chapters, {} free", b.title, b.author, b.status, b.chapters.len(), b.open_chapters().count());
        for c in &b.chapters {
            println!("  {} {} {} locked={}", c.id, c.number, c.title, c.locked);
        }
        let last = b.open_chapters().last().unwrap();
        let Content::Pages { pages } = chapter(&last.id).unwrap() else { panic!() };
        println!("{} pages, first {}x{}", pages.len(), pages[0].w, pages[0].h);
        let bytes = net::picture(&pages[0].url).unwrap();
        assert_eq!(&bytes[..2], &[0xff, 0xd8], "a JPEG after unscrambling");
        let found = search("one piece").unwrap();
        assert!(found.iter().any(|c| c.key == "mplus:100020"));
        let upd = browse("updated").unwrap();
        println!("{} updated", upd.len());
    }
}

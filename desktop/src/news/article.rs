//! A story to read: the feed's own text of it when that's the whole thing,
//! otherwise the article's page, fetched and cut down to its text and pictures
//! (dom_smoothie, a port of Firefox's Reader View), then into blocks. A page
//! that was read is kept on disk for two weeks, so a story opens at once the
//! second time, and without the internet.

use super::blocks::{self, Block};
use super::feeds;
use super::net;
use super::store::Story;
use crate::local::cache_dir;
use dom_smoothie::{Config, Readability};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const KEEP_DAYS: u64 = 14;
/// Fewer words than this in the feed, and the page is fetched.
pub const SHORT: usize = 150;

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Article {
    pub blocks: Vec<Block>,
    /// The page's own picture for it.
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub excerpt: String,
    #[serde(default)]
    pub byline: String,
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub words: usize,
    /// page | feed
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub fetched: i64,
}

/// When to fetch the page: when the feed is short (the usual), always, or
/// never (the feed's text only).
#[derive(Clone, Copy, PartialEq)]
pub enum Whole {
    Short,
    Always,
    Never,
}

impl Whole {
    pub fn from_key(k: &str) -> Whole {
        match k {
            "always" => Whole::Always,
            "never" => Whole::Never,
            _ => Whole::Short,
        }
    }
}

fn dir() -> PathBuf {
    cache_dir().join("news-pages")
}

fn path(story_id: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(story_id.as_bytes());
    let name: String = h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect();
    dir().join(format!("{name}.json"))
}

pub fn cached(story_id: &str) -> Option<Article> {
    let bytes = std::fs::read(path(story_id)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn keep(story_id: &str, a: &Article) {
    let d = dir();
    if std::fs::create_dir_all(&d).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    if let Ok(bytes) = serde_json::to_vec(a) {
        let p = path(story_id);
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

/// Drop pages kept longer than two weeks (at start, off the interface thread).
pub fn prune() {
    std::thread::spawn(|| {
        let Ok(entries) = std::fs::read_dir(dir()) else { return };
        for e in entries.flatten() {
            let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > KEEP_DAYS * 86400);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    });
}

/// The feed's own text of a story.
pub fn from_feed(story: &Story) -> Article {
    let base = if story.link.is_empty() { "https://example.invalid/" } else { story.link.as_str() };
    let blocks = if story.html.trim().is_empty() { Vec::new() } else { blocks::from_html(&story.html, base) };
    // a feed that only says "Comments" says nothing
    let blocks: Vec<Block> = if blocks::words(&blocks) < 4 { Vec::new() } else { blocks };
    let words = blocks::words(&blocks);
    Article { blocks, words, from: "feed".into(), fetched: crate::fmt::now(), ..Default::default() }
}

/// An article's page, read. Off the interface thread: it goes to the site.
pub fn from_page(link: &str) -> Result<Article, String> {
    let got = net::page(link)?;
    let ct = got.content_type.to_ascii_lowercase();
    if !ct.is_empty() && !ct.contains("html") && !ct.contains("xml") && !ct.contains("text/plain") {
        return Err(if ct.contains("pdf") { "It's a PDF: it opens in your browser.".into() } else { "It isn't a page Tubcal can show.".into() });
    }
    let text = net::html_text(&got);
    let doc = dom_query::Document::from(text.as_str());
    let cfg = Config { max_elements_to_parse: 60_000, ..Default::default() };
    let extracted = Readability::with_document(doc, Some(got.url.as_str()), Some(cfg))
        .and_then(Readability::extract)
        .map_err(|_| "Tubcal couldn't find the article on that page.".to_string())?;
    let blocks = blocks::from_node(&extracted.root(), &got.url);
    let meta = &extracted.metadata;
    // the page's title, if it came out at the top, is the headline already
    let title = feeds::squash(&meta.title).to_lowercase();
    let mut blocks = blocks;
    if let Some(Block::Head { text, .. }) = blocks.first() {
        if feeds::squash(text).to_lowercase() == title {
            blocks.remove(0);
        }
    }
    let image = meta.image.as_deref().and_then(|i| feeds::absolute(i, &got.url)).unwrap_or_default();
    let words = blocks::words(&blocks);
    Ok(Article {
        blocks,
        image,
        excerpt: meta.excerpt.as_deref().map(feeds::squash).map(|e| feeds::cut(&e, 420)).unwrap_or_default(),
        byline: meta.byline.as_deref().map(feeds::squash).map(|b| feeds::cut(&b, 80)).unwrap_or_default(),
        site: meta.site_name.as_deref().map(feeds::squash).unwrap_or_default(),
        words,
        from: "page".into(),
        fetched: crate::fmt::now(),
    })
}

/// What the reader shows for a story. A page fetched before comes from the
/// disk; a short feed text sends for the page (as `whole` says).
pub fn read(story: &Story, whole: Whole) -> Result<Article, String> {
    let feed = from_feed(story);
    let wants_page = !story.link.is_empty() && (whole == Whole::Always || (whole == Whole::Short && feed.words < SHORT));
    if !wants_page {
        return Ok(feed);
    }
    if let Some(a) = cached(&story.id) {
        if a.words >= feed.words {
            return Ok(a);
        }
    }
    match from_page(&story.link) {
        Ok(page) if page.words >= 40 && page.words + 20 >= feed.words => {
            keep(&story.id, &page);
            Ok(page)
        }
        Ok(page) if feed.words == 0 && page.words > 0 => {
            keep(&story.id, &page);
            Ok(page)
        }
        Ok(_) if feed.words > 0 => Ok(feed),
        Ok(_) => Err("Tubcal couldn't find the article on that page.".into()),
        Err(e) if feed.words > 0 => Ok(Article { excerpt: e, ..feed }),
        Err(e) => Err(e),
    }
}

/// Read a story's page ahead of time, for its picture and first lines and so
/// it opens at once. Answers the picture and the first lines it found.
pub fn ahead(story: &Story) -> Result<(String, String), String> {
    if story.link.is_empty() {
        return Err(String::new());
    }
    let a = match cached(&story.id) {
        Some(a) => a,
        None => {
            let a = from_page(&story.link)?;
            if a.words >= 40 {
                keep(&story.id, &a);
            }
            a
        }
    };
    let mut image = a.image.clone();
    if image.is_empty() {
        image = a.blocks.iter().find_map(|b| if let Block::Picture { url, .. } = b { Some(url.clone()) } else { None }).unwrap_or_default();
    }
    let mut lines = a.excerpt.clone();
    if lines.chars().count() < 60 {
        lines = a
            .blocks
            .iter()
            .find_map(|b| if let Block::Text { plain, .. } = b { (plain.chars().count() > 80).then(|| plain.replace('\n', " ")) } else { None })
            .map(|p| feeds::cut(&p, 420))
            .unwrap_or(lines);
    }
    Ok((image, lines))
}

/// Minutes to read, at an easy pace.
pub fn minutes(words: usize) -> usize {
    (words as f64 / 220.0).ceil().max(1.0) as usize
}

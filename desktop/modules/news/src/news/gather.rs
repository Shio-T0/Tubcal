//! What the News room does with its feeds, apart from drawing them: looking at them,
//! reading ahead, finding a site's feed, and choosing what goes on the front page.
//! The Android app's News is made of these too (android/native/news).

use super::{article, feeds, net, store};
use crate::{fmt, local};
use std::collections::{HashMap, HashSet};

/// Stories per part of the front page.
const PICTURED: usize = 5;
const WIRE: usize = 9;
const BRIEF: usize = 5;
const AHEAD_MAX: usize = 18;

// ── the front page ──────────────────────────────────────────────────────────

#[derive(Default, Clone)]
pub struct Front {
    pub lede: Option<String>,
    pub brief: Vec<String>,
    /// (feed, its lead with a picture, the column beside it, numbered columns under)
    pub parts: Vec<(String, Option<String>, Vec<String>, Vec<String>)>,
}

pub fn lay_out(st: &store::Store) -> Front {
    let now = fmt::now();
    let unread = |s: &&store::Story| !st.is_read(&s.id);
    let feed_rank: HashMap<&str, usize> = st.feeds.iter().enumerate().map(|(i, f)| (f.id.as_str(), i)).collect();
    let mut taken: HashSet<String> = HashSet::new();

    // the lead
    let mut cands: Vec<&store::Story> = st.stories.iter().filter(unread).filter(|s| s.current || now - s.at < 2 * 86400).collect();
    cands.sort_by_key(|s| (s.image.is_empty() || small(s), s.rank.min(8), feed_rank.get(s.feed.as_str()).copied().unwrap_or(99), -s.at));
    let mut lede = cands.first().map(|s| s.id.clone());
    if lede.is_none() {
        // all read: today's top story, dimmed
        let mut all: Vec<&store::Story> = st.stories.iter().filter(|s| s.current).collect();
        all.sort_by_key(|s| (s.image.is_empty(), s.rank, -s.at));
        lede = all.first().map(|s| s.id.clone());
    }
    if let Some(l) = &lede {
        taken.insert(l.clone());
    }

    // in brief: the next few, taking turns between the feeds
    let mut by_feed: Vec<Vec<&store::Story>> = st
        .feeds
        .iter()
        .map(|f| {
            let mut v: Vec<&store::Story> = st.stories.iter().filter(|s| s.feed == f.id && s.current && !taken.contains(&s.id)).filter(unread).collect();
            v.sort_by_key(|s| (s.rank, -s.at));
            v
        })
        .collect();
    let mut brief = Vec::new();
    let mut turn = 0;
    while brief.len() < BRIEF && by_feed.iter().any(|v| !v.is_empty()) {
        let k = turn % by_feed.len();
        if !by_feed[k].is_empty() {
            let s = by_feed[k].remove(0);
            brief.push(s.id.clone());
            taken.insert(s.id.clone());
        }
        turn += 1;
    }

    // each feed's part: a paper of one feed shows more of it
    let more = match st.feeds.len() {
        1 => 12,
        2 => 6,
        _ => 0,
    };
    let wire = if st.feeds.len() == 1 { 18 } else { WIRE };
    let mut parts = Vec::new();
    for f in &st.feeds {
        let mut mine: Vec<&store::Story> = st.stories.iter().filter(|s| s.feed == f.id && !taken.contains(&s.id)).collect();
        // unread first, in the feed's own order; then what you read today
        mine.sort_by_key(|s| (st.is_read(&s.id), !s.current, s.rank, -s.at));
        mine.retain(|s| !st.is_read(&s.id) || (s.current && now - st.read.get(&s.id).copied().unwrap_or(0) < 18 * 3600));
        if mine.is_empty() {
            continue;
        }
        let pictured = mine.iter().take(PICTURED).filter(|s| !s.image.is_empty()).count() >= 2;
        if pictured {
            let lead_at = mine.iter().position(|s| !s.image.is_empty()).unwrap_or(0);
            let lead = mine.remove(lead_at);
            let side: Vec<String> = mine.iter().take(PICTURED - 1).map(|s| s.id.clone()).collect();
            let under: Vec<String> = mine.iter().skip(PICTURED - 1).take(more).map(|s| s.id.clone()).collect();
            parts.push((f.id.clone(), Some(lead.id.clone()), side, under));
        } else {
            let rest: Vec<String> = mine.iter().take(wire).map(|s| s.id.clone()).collect();
            parts.push((f.id.clone(), None, rest, Vec::new()));
        }
    }
    Front { lede, brief, parts }
}

// ── looking at the feeds ────────────────────────────────────────────────────

enum Looked {
    Fresh(feeds::Parsed, String, String),
    Same,
    Failed(String),
}

fn look_at(url: &str, etag: &str, modified: &str) -> Looked {
    match net::feed(url, etag, modified) {
        Ok(got) if got.status == 304 => Looked::Same,
        Ok(got) => match feeds::read(&got) {
            Ok(feeds::Read::Feed(p)) => Looked::Fresh(p, got.etag, got.modified),
            Ok(feeds::Read::Page(_)) => Looked::Failed("The address shows a web page now, not a feed.".into()),
            Err(e) => Looked::Failed(e),
        },
        Err(e) => Looked::Failed(e),
    }
}

/// The feeds to look at now: (id, address, etag, last modified). All of them with
/// `force`, else the ones `every` so many seconds says are due.
pub fn due(force: bool, every: Option<i64>) -> Vec<(String, String, String, String)> {
    let now = fmt::now();
    let st = store::lock();
    st.feeds
        .iter()
        .filter(|f| {
            if force {
                // a feed asked a moment ago isn't asked again
                return now - f.checked > 45;
            }
            match every {
                Some(s) => now - f.checked >= s || f.fetched == 0 && now - f.checked > 120,
                None => f.fetched == 0 && f.checked == 0,
            }
        })
        .map(|f| (f.id.clone(), f.url.clone(), f.etag.clone(), f.modified.clone()))
        .collect()
}

/// Look at these feeds and take in what they have. Answers how many stories are new.
pub fn gather(due: Vec<(String, String, String, String)>, keep: i64) -> usize {
    let results: Vec<(String, Looked)> = std::thread::scope(|sc| {
        let mut out = Vec::new();
        for chunk in due.chunks(4) {
            let handles: Vec<_> = chunk.iter().map(|(id, url, etag, modified)| sc.spawn(move || (id.clone(), look_at(url, etag, modified)))).collect();
            out.extend(handles.into_iter().filter_map(|h| h.join().ok()));
        }
        out
    });
    let mut fresh = 0;
    {
        let mut st = store::lock();
        let now = fmt::now();
        for (id, res) in results {
            let Some(i) = st.feeds.iter().position(|f| f.id == id) else { continue };
            st.feeds[i].checked = now;
            match res {
                Looked::Fresh(p, etag, modified) => {
                    st.feeds[i].fetched = now;
                    st.feeds[i].error.clear();
                    st.feeds[i].etag = etag;
                    st.feeds[i].modified = modified;
                    fresh += st.take(&id, &p.title, &p.site, p.stories, keep);
                }
                Looked::Same => {
                    st.feeds[i].fetched = now;
                    st.feeds[i].error.clear();
                }
                Looked::Failed(e) => st.feeds[i].error = e,
            }
        }
    }
    store::save_kept();
    store::save_stories();
    fresh
}

/// A picture the feed says is too small to be shown large.
fn small(s: &store::Story) -> bool {
    (1..600).contains(&s.image_w)
}

/// For stories whose feed gives only a headline, or only a small picture:
/// their pages, for a picture and the first lines (and so they open at once).
pub fn read_ahead() {
    let todo: Vec<store::Story> = {
        let st = store::lock();
        let mut v: Vec<&store::Story> = st
            .stories
            .iter()
            .filter(|s| s.current && s.ahead == store::AHEAD_NOT && !s.link.is_empty() && !st.is_read(&s.id))
            .filter(|s| (s.image.is_empty() || small(s)) && feeds::html_words(&s.html).split_whitespace().count() < article::SHORT)
            .collect();
        v.sort_by_key(|s| (s.rank, -s.at));
        v.into_iter().take(AHEAD_MAX).cloned().collect()
    };
    if todo.is_empty() {
        return;
    }
    let found: Vec<(String, Result<(String, String), String>)> = std::thread::scope(|sc| {
        let mut out = Vec::new();
        for chunk in todo.chunks(4) {
            let hs: Vec<_> = chunk.iter().map(|s| sc.spawn(move || (s.id.clone(), article::ahead(s)))).collect();
            out.extend(hs.into_iter().filter_map(|h| h.join().ok()));
        }
        out
    });
    {
        let mut st = store::lock();
        for (id, res) in found {
            let Some(s) = st.stories.iter_mut().find(|s| s.id == id) else { continue };
            match res {
                Ok((image, lines)) => {
                    s.ahead = store::AHEAD_DONE;
                    if (s.image.is_empty() || small(s)) && !image.is_empty() {
                        s.image = image;
                        s.image_w = 0;
                    }
                    if s.summary.is_empty() {
                        s.summary = lines;
                    }
                }
                Err(_) => s.ahead = store::AHEAD_FAILED,
            }
        }
    }
    store::save_stories();
}

// ── finding a feed ──────────────────────────────────────────────────────────

/// Feeds to start with: (address, name, what it is).
pub const IDEAS: [(&str, &str, &str); 10] = [
    ("https://news.ycombinator.com/rss", "Hacker News", "What people who make software are reading and talking about."),
    ("https://feeds.bbci.co.uk/news/world/rss.xml", "BBC News, World", "The world's news from the BBC."),
    ("https://www.theguardian.com/world/rss", "The Guardian, World", "World news from the Guardian."),
    ("https://www.japantimes.co.jp/feed/", "The Japan Times", "News from Japan, in English."),
    ("https://feeds.arstechnica.com/arstechnica/index", "Ars Technica", "Technology and science news."),
    ("https://www.quantamagazine.org/feed/", "Quanta Magazine", "Mathematics, physics, biology and computer science."),
    ("https://aeon.co/feed.rss", "Aeon", "Long essays on ideas, science and culture."),
    ("https://solar.lowtechmagazine.com/posts/index.xml", "Low-tech Magazine", "Old and simple technologies, from a solar-powered website."),
    ("https://www.atlasobscura.com/feeds/latest", "Atlas Obscura", "Curious places and stories from around the world."),
    ("https://www.nasa.gov/feed/", "NASA", "News from NASA."),
];

pub enum Found {
    One(String, feeds::Parsed, String, String),
    Many(Vec<(String, String)>),
}

pub fn expand_home(p: &str) -> std::path::PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => local::home().join(rest),
        None => std::path::PathBuf::from(p),
    }
}

pub fn find_feed(input: &str) -> Result<Found, String> {
    // a file from another reader
    let path = expand_home(input);
    if (input.starts_with('/') || input.starts_with("~/") || input.contains('\\')) && path.is_file() {
        let text = std::fs::read(&path).map_err(|_| "That file can't be read.".to_string())?;
        let list = feeds::opml(&String::from_utf8_lossy(&text));
        return if list.is_empty() { Err("There are no feeds in that file.".into()) } else { Ok(Found::Many(list)) };
    }
    let url = if input.contains("://") { input.to_string() } else { format!("https://{input}") };
    net::web_address(&url).ok_or("That isn't a web address.")?;
    let got = net::feed(&url, "", "")?;
    let head = String::from_utf8_lossy(&got.body[..got.body.len().min(2048)]).to_ascii_lowercase();
    if head.contains("<opml") {
        let list = feeds::opml(&String::from_utf8_lossy(&got.body));
        return if list.is_empty() { Err("There are no feeds in that file.".into()) } else { Ok(Found::Many(list)) };
    }
    match feeds::read(&got)? {
        feeds::Read::Feed(p) => Ok(Found::One(got.url.clone(), p, got.etag, got.modified)),
        feeds::Read::Page(named) => {
            let tries: Vec<String> = named.into_iter().map(|(u, _)| u).take(3).chain(feeds::usual_places(&got.url)).collect();
            for u in tries {
                if let Ok(g) = net::feed(&u, "", "") {
                    if let Ok(feeds::Read::Feed(p)) = feeds::read(&g) {
                        return Ok(Found::One(g.url.clone(), p, g.etag, g.modified));
                    }
                }
            }
            Err("That page doesn't name a feed, and none was found in the usual places. Look for an RSS or Atom link on the site.".into())
        }
    }
}

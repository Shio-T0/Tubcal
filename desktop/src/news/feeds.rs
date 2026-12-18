//! Reading a feed: RSS (0.9x, 1.0, 2.0), Atom and JSON Feed, through feed-rs,
//! into the few things the News room shows. A site's page instead of a feed is
//! searched for the feeds it names; an OPML file (another reader's list) gives
//! its feeds' addresses.

use super::net;
use dom_query::Document;
use sha2::{Digest, Sha256};

/// A feed as read just now.
#[derive(Debug, Default)]
pub struct Parsed {
    pub title: String,
    pub site: String,
    pub stories: Vec<Fresh>,
}

/// One story from a feed.
#[derive(Debug, Default, Clone)]
pub struct Fresh {
    pub id: String,
    pub title: String,
    pub link: String,
    pub comments: String,
    pub author: String,
    /// When it came out, if the feed says (seconds).
    pub published: Option<i64>,
    /// A few plain sentences about it.
    pub summary: String,
    /// The feed's own text of it, as HTML (often the whole post).
    pub html: String,
    pub image: String,
    /// The picture's width, when the feed says (0: it doesn't).
    pub image_w: u32,
    /// What the feed counts: "412 points · 233 comments".
    pub counts: String,
}

pub enum Read {
    Feed(Parsed),
    /// A web page: the feeds it names (maybe none).
    Page(Vec<(String, String)>),
}

/// A story's id: from its link (so one article in two feeds is one story),
/// else from the feed's own id for it.
pub fn story_id(link: &str, guid: &str, feed_url: &str) -> String {
    let mut h = Sha256::new();
    if link.is_empty() {
        h.update(feed_url.as_bytes());
        h.update(b"\n");
        h.update(guid.as_bytes());
    } else {
        h.update(link.as_bytes());
    }
    let hex: String = h.finalize().iter().take(10).map(|b| format!("{b:02x}")).collect();
    format!("news:{hex}")
}

/// Text with its runs of white space made single, trimmed.
pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words in some HTML, with what's between the tags only.
pub fn html_words(html: &str) -> String {
    if !html.contains('<') && !html.contains('&') {
        return squash(html);
    }
    let doc = Document::from(format!("<div id=\"tubcal-root\">{html}</div>"));
    let root = doc.select("#tubcal-root");
    // a little air where blocks meet, so words don't run together
    for sel in ["p", "br", "li", "div", "h1", "h2", "h3", "h4", "td", "blockquote"] {
        for n in root.select(sel).nodes() {
            n.after_html(" ");
        }
    }
    squash(&root.text())
}

/// At most `max` letters, cut at a word, with "…" when cut.
pub fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut end = s.char_indices().nth(max).map(|(i, _)| i).unwrap_or(s.len());
    if let Some(sp) = s[..end].rfind(' ') {
        if sp > end / 2 {
            end = sp;
        }
    }
    format!("{}…", s[..end].trim_end_matches(|c: char| c.is_whitespace() || ",;:-".contains(c)))
}

/// The first real picture in some HTML (not a tracking pixel or an icon).
fn first_picture(html: &str, base: &str) -> String {
    if !html.contains("<img") {
        return String::new();
    }
    let doc = Document::from(html);
    for img in doc.select("img").nodes() {
        let small = |a: &str| img.attr(a).and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok()).is_some_and(|n| n < 60);
        if small("width") || small("height") {
            continue;
        }
        let src = img.attr("src").or_else(|| img.attr("data-src")).map(|s| s.to_string()).unwrap_or_default();
        let lower = src.to_ascii_lowercase();
        if src.is_empty() || lower.starts_with("data:") || lower.contains("feedburner") || lower.contains("pixel") || lower.ends_with(".svg") || lower.contains("/emoji") {
            continue;
        }
        if let Some(u) = absolute(&src, base) {
            return u;
        }
    }
    String::new()
}

/// An address made whole against the page it was found on; web addresses only.
pub fn absolute(href: &str, base: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    let u = match url::Url::parse(href) {
        Ok(u) => u,
        Err(_) => url::Url::parse(base).ok()?.join(href).ok()?,
    };
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

fn host_of(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

/// "Points: 412 / # Comments: 233" (as some feeds of Hacker News put it).
fn counts_in(text: &str) -> String {
    let num_after = |key: &str| -> Option<u64> {
        let at = text.find(key)? + key.len();
        let digits: String = text[at..].trim_start().chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let mut out = Vec::new();
    if let Some(p) = num_after("Points:") {
        out.push(format!("{p} point{}", if p == 1 { "" } else { "s" }));
    }
    if let Some(c) = num_after("# Comments:") {
        out.push(format!("{c} comment{}", if c == 1 { "" } else { "s" }));
    }
    out.join(" · ")
}

fn is_html(body: &[u8], content_type: &str) -> bool {
    if content_type.contains("html") {
        return true;
    }
    let head = String::from_utf8_lossy(&body[..body.len().min(512)]).to_ascii_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}

/// Make sense of what came back from a feed's address.
pub fn read(got: &net::Got) -> Result<Read, String> {
    if is_html(&got.body, &got.content_type) {
        return Ok(Read::Page(feeds_named_in(&net::html_text(got), &got.url)));
    }
    let parser = feed_rs::parser::Builder::new().base_uri(Some(got.url.as_str())).build();
    let feed = parser.parse(&got.body[..]).map_err(|_| "That isn't a feed Tubcal can read.".to_string())?;
    let title = feed.title.as_ref().map(|t| squash(&html_words(&t.content))).unwrap_or_default();
    let site = feed
        .links
        .iter()
        .find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate") && !l.href.ends_with(".xml") && !l.href.contains("/feed"))
        .or_else(|| feed.links.first())
        .map(|l| l.href.clone())
        .unwrap_or_default();
    let now = crate::fmt::now();
    let mut stories = Vec::new();
    for e in feed.entries.iter().take(300) {
        let link = e
            .links
            .iter()
            .find(|l| l.target.is_none() && l.rel.as_deref().is_none_or(|r| r == "alternate"))
            .or_else(|| e.links.iter().find(|l| l.target.is_none()))
            .map(|l| l.href.clone())
            .filter(|h| net::web_address(h).is_some())
            .unwrap_or_default();
        let comments = e
            .links
            .iter()
            .find(|l| matches!(l.target, Some(feed_rs::model::LinkTarget::Comments)) || l.rel.as_deref() == Some("replies") && l.media_type.as_deref().is_none_or(|m| m.contains("html")))
            .map(|l| l.href.clone())
            .filter(|h| net::web_address(h).is_some() && *h != link)
            .unwrap_or_default();
        let title = e.title.as_ref().map(|t| html_words(&t.content)).unwrap_or_default();
        let content = e.content.as_ref().and_then(|c| c.body.clone()).unwrap_or_default();
        let summary_html = e.summary.as_ref().map(|t| t.content.clone()).unwrap_or_default();
        let base = if link.is_empty() { got.url.as_str() } else { link.as_str() };
        // the longer of the two is the feed's text of it
        let html = if content.len() >= summary_html.len() { content.clone() } else { summary_html.clone() };
        let counts = counts_in(&html_words(&summary_html));
        let mut summary = html_words(if summary_html.is_empty() { &content } else { &summary_html });
        let thin = summary.chars().count() < 30
            || summary.eq_ignore_ascii_case(&title)
            || !counts.is_empty()
            || summary.eq_ignore_ascii_case("comments");
        if thin {
            summary.clear();
        }
        let summary = cut(&summary, 420);
        let mut image = String::new();
        let mut widest = 0;
        let mut said_w = 0;
        for m in &e.media {
            for t in &m.thumbnails {
                let w = t.image.width.unwrap_or(1);
                said_w = said_w.max(t.image.width.unwrap_or(0));
                if w > widest && net::web_address(&t.image.uri).is_some() {
                    widest = w;
                    image = t.image.uri.clone();
                }
            }
            for c in &m.content {
                let is_pic = c.content_type.as_ref().is_some_and(|t| t.to_string().starts_with("image/"))
                    || c.url.as_ref().is_some_and(|u| {
                        let p = u.path().to_ascii_lowercase();
                        [".jpg", ".jpeg", ".png", ".webp", ".gif"].iter().any(|x| p.ends_with(x))
                    });
                let w = c.width.unwrap_or(1);
                if is_pic {
                    said_w = said_w.max(c.width.unwrap_or(0));
                }
                if is_pic && w >= widest {
                    if let Some(u) = &c.url {
                        widest = w;
                        image = u.to_string();
                    }
                }
            }
        }
        if image.is_empty() {
            image = first_picture(&html, base);
        }
        let author = e.authors.iter().filter_map(|a| a.name.clone()).map(|n| squash(&n)).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", ");
        let published = e.published.as_ref().or(e.updated.as_ref()).map(|z| z.timestamp().as_second().min(now));
        if title.is_empty() && link.is_empty() {
            continue;
        }
        let title = if title.is_empty() { cut(&summary, 90) } else { title };
        let title = if title.is_empty() { host_of(&link) } else { title };
        let image_w = if image.is_empty() { 0 } else { said_w };
        stories.push(Fresh { id: story_id(&link, &e.id, &got.url), title, link, comments, author: cut(&author, 80), published, summary, html, image, image_w, counts });
    }
    Ok(Read::Feed(Parsed { title, site, stories }))
}

/// The feeds a page names: `<link rel="alternate" type="application/rss+xml">`
/// and the like, with their titles.
pub fn feeds_named_in(html: &str, page_url: &str) -> Vec<(String, String)> {
    let doc = Document::from(html);
    let mut out: Vec<(String, String)> = Vec::new();
    for l in doc.select("link[href]").nodes() {
        let rel = l.attr("rel").map(|r| r.to_ascii_lowercase()).unwrap_or_default();
        let ty = l.attr("type").map(|r| r.to_ascii_lowercase()).unwrap_or_default();
        if !rel.split_whitespace().any(|r| r == "alternate") {
            continue;
        }
        if !(ty.contains("rss") || ty.contains("atom") || ty.contains("feed+json") || ty == "application/json") {
            continue;
        }
        let Some(href) = l.attr("href").and_then(|h| absolute(&h, page_url)) else { continue };
        // comment feeds come after the posts' own
        if href.contains("/comments/") {
            continue;
        }
        if !out.iter().any(|(u, _)| *u == href) {
            let title = l.attr("title").map(|t| squash(&t)).unwrap_or_default();
            out.push((href, title));
        }
    }
    out
}

/// Where a site's feed often is, when its page names none.
pub fn usual_places(page_url: &str) -> Vec<String> {
    let Ok(base) = url::Url::parse(page_url) else { return Vec::new() };
    ["/feed", "/rss", "/feed.xml", "/rss.xml", "/atom.xml", "/index.xml", "/feed/"]
        .iter()
        .filter_map(|p| base.join(p).ok().map(|u| u.to_string()))
        .collect()
}

/// The feeds in an OPML file: (address, name).
pub fn opml(text: &str) -> Vec<(String, String)> {
    let doc = Document::from(text);
    let mut out: Vec<(String, String)> = Vec::new();
    // the HTML reader lowercases attribute names: xmlUrl is xmlurl here
    for o in doc.select("outline[xmlurl]").nodes() {
        let Some(u) = o.attr("xmlurl").and_then(|u| net::web_address(&u)).map(|u| u.to_string()) else { continue };
        let name = o.attr("title").or_else(|| o.attr("text")).map(|t| squash(&t)).unwrap_or_default();
        if !out.iter().any(|(x, _)| *x == u) {
            out.push((u, name));
        }
    }
    out
}

/// An OPML file of feeds, for another reader.
pub fn to_opml(feeds: &[(String, String, String)]) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head><title>Tubcal's feeds</title></head>\n  <body>\n");
    for (url, name, site) in feeds {
        out.push_str(&format!(
            "    <outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\" htmlUrl=\"{2}\"/>\n",
            esc(name),
            esc(url),
            esc(site)
        ));
    }
    out.push_str("  </body>\n</opml>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(body: &str, ct: &str) -> net::Got {
        net::Got { status: 200, url: "https://example.com/feed".into(), content_type: ct.into(), etag: String::new(), modified: String::new(), body: body.as_bytes().to_vec() }
    }

    #[test]
    fn hacker_news_rss() {
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Hacker News</title><link>https://news.ycombinator.com/</link>
<item><title>A &amp; B: a title</title><link>https://example.org/post</link><pubDate>Mon, 14 Dec 2026 10:00:00 +0000</pubDate>
<comments>https://news.ycombinator.com/item?id=1</comments><description><![CDATA[<a href="https://news.ycombinator.com/item?id=1">Comments</a>]]></description></item>
</channel></rss>"#;
        let Read::Feed(p) = read(&got(rss, "application/rss+xml")).unwrap() else { panic!("not a feed") };
        assert_eq!(p.title, "Hacker News");
        assert_eq!(p.site, "https://news.ycombinator.com/");
        let s = &p.stories[0];
        assert_eq!(s.title, "A & B: a title");
        assert_eq!(s.link, "https://example.org/post");
        assert_eq!(s.comments, "https://news.ycombinator.com/item?id=1");
        assert_eq!(s.summary, "");
        assert_eq!(s.published, Some(1_797_242_400));
        assert!(s.id.starts_with("news:"));
    }

    #[test]
    fn counts_from_hnrss() {
        let rss = r#"<rss version="2.0"><channel><title>HN</title><item><title>T</title><link>https://a.example/</link>
<description><![CDATA[<p>Article URL: <a href="https://a.example/">https://a.example/</a></p><p>Points: 412</p><p># Comments: 233</p>]]></description></item></channel></rss>"#;
        let Read::Feed(p) = read(&got(rss, "text/xml")).unwrap() else { panic!() };
        assert_eq!(p.stories[0].counts, "412 points · 233 comments");
        assert_eq!(p.stories[0].summary, "");
    }

    #[test]
    fn atom_with_pictures() {
        let atom = r#"<?xml version="1.0" encoding="utf-8"?><feed xmlns="http://www.w3.org/2005/Atom"><title>Blog</title>
<link href="https://blog.example/" rel="alternate"/><link href="https://blog.example/atom.xml" rel="self"/>
<entry><id>tag:1</id><title>Post</title><link href="/posts/1" rel="alternate"/><updated>2026-12-01T00:00:00Z</updated>
<content type="html">&lt;p&gt;Hello there, this is a long enough first paragraph to keep.&lt;/p&gt;&lt;img src="/a.jpg" width="800"&gt;&lt;img src="/px.gif" width="1"&gt;</content></entry></feed>"#;
        let mut g = got(atom, "application/atom+xml");
        g.url = "https://blog.example/atom.xml".into();
        let Read::Feed(p) = read(&g).unwrap() else { panic!() };
        assert_eq!(p.site, "https://blog.example/");
        let s = &p.stories[0];
        assert_eq!(s.link, "https://blog.example/posts/1");
        assert_eq!(s.image, "https://blog.example/a.jpg");
        assert!(s.summary.starts_with("Hello there"));
    }

    #[test]
    fn a_page_names_its_feeds() {
        let html = r#"<!doctype html><html><head><link rel="alternate" type="application/rss+xml" title="Posts" href="/feed.xml">
<link rel="alternate" type="application/rss+xml" href="/comments/feed"><link rel="stylesheet" href="/s.css"></head></html>"#;
        let Read::Page(found) = read(&got(html, "text/html; charset=utf-8")).unwrap() else { panic!() };
        assert_eq!(found, vec![("https://example.com/feed.xml".to_string(), "Posts".to_string())]);
    }

    #[test]
    fn opml_both_ways() {
        let text = to_opml(&[("https://a.example/rss".into(), "A & co".into(), "https://a.example/".into())]);
        assert_eq!(opml(&text), vec![("https://a.example/rss".to_string(), "A & co".to_string())]);
    }

    #[test]
    fn cutting() {
        assert_eq!(cut("short", 10), "short");
        assert_eq!(cut("one two three four", 12), "one two…");
    }
}

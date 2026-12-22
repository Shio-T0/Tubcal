//! A podcast's feed: RSS with Apple's tags and Podcasting 2.0's (transcripts,
//! chapters), or Atom with enclosures. Feeds are read as they come: unknown
//! entities, stray ampersands and tags closed in the wrong order don't stop
//! it, and an item with nothing to listen to is passed over.
use super::*;
use quick_xml::events::{BytesStart, Event};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub title: String,
    pub author: String,
    pub about: String,
    pub image: String,
    pub site: String,
    pub language: String,
    /// Meant to be heard from the first episode on.
    pub serial: bool,
    pub explicit: bool,
    /// Where the feed says it lives from now on.
    pub moved: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub guid: String,
    pub title: String,
    pub audio: String,
    pub audio_type: String,
    pub audio_bytes: i64,
    pub link: String,
    pub image: String,
    pub notes: String,
    pub published_at: i64,
    pub duration: f64,
    pub season: i64,
    pub number: i64,
    /// `full`, `trailer` or `bonus`.
    pub kind: String,
    pub chapters_url: String,
    pub chapters: Vec<Chapter>,
    pub transcript: String,
    pub transcript_type: String,
}

/// The words of a document in whatever encoding it declares.
fn decode(body: &[u8], content_type: &str) -> String {
    let named = |s: &str, key: &str| -> Option<&'static encoding_rs::Encoding> {
        let at = s.find(key)? + key.len();
        let rest = s[at..].trim_start_matches(['"', '\'']);
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "-_".contains(c)));
        encoding_rs::Encoding::for_label(&rest.as_bytes()[..end.unwrap_or(rest.len())])
    };
    let head = String::from_utf8_lossy(&body[..body.len().min(200)]).to_ascii_lowercase();
    let found = named(&head, "encoding=").or_else(|| named(content_type, "charset="));
    let (text, _, _) = found.unwrap_or(encoding_rs::UTF_8).decode(body);
    text.into_owned()
}

fn is_page(text: &str) -> bool {
    let head = text.trim_start_matches('\u{feff}').trim_start();
    let head: String = head.chars().take(300).collect::<String>();
    let head = head.to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}

/// The feed a web page points its readers to.
fn feed_of_page(text: &str, base: &str) -> Option<String> {
    static LINK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?is)<link\b[^>]*>").unwrap());
    static HREF: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)href\s*=\s*["']([^"']+)["']"#).unwrap()
    });
    let base = url::Url::parse(base).ok()?;
    LINK.find_iter(text)
        .map(|m| m.as_str())
        .filter(|tag| {
            let tag = tag.to_ascii_lowercase();
            tag.contains("alternate")
                && (tag.contains("application/rss+xml") || tag.contains("application/atom+xml"))
        })
        .find_map(|tag| {
            let href = HREF.captures(tag)?;
            let href = html_escape::decode_html_entities(&href[1]);
            Some(base.join(&href).ok()?.to_string())
        })
}

/// "1:02:03", "62:03" or "3723", in seconds.
pub fn seconds(s: &str) -> f64 {
    let s = s.trim();
    let mut total = 0.;
    for part in s.split(':') {
        let Ok(n) = part.trim().parse::<f64>() else {
            return 0.;
        };
        if !n.is_finite() || n < 0. {
            return 0.;
        }
        total = total * 60. + n;
    }
    if total > 60. * 3600. { 0. } else { total }
}

fn when(s: &str) -> i64 {
    let s = s.trim();
    let mut found = chrono::DateTime::parse_from_rfc2822(s)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(s))
        .ok();
    if found.is_none() {
        // a wrong weekday, or a zone only people read ("EST", "UTC")
        let day = s.split_once(',').map(|(_, rest)| rest.trim()).unwrap_or(s);
        let day = day.replace("UTC", "+0000").replace("GMT", "+0000");
        found = chrono::DateTime::parse_from_str(&day, "%d %b %Y %H:%M:%S %z")
            .or_else(|_| chrono::DateTime::parse_from_rfc2822(&day))
            .ok();
    }
    found.map(|t| t.timestamp().max(0)).unwrap_or(0)
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A title some feeds escape twice ("Q&amp;amp;A").
fn title(s: &str) -> String {
    tidy(&html_escape::decode_html_entities(s))
}

fn yes(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "yes" | "true" | "explicit"
    )
}

fn attribute(e: &BytesStart, name: &str) -> String {
    e.attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.as_ref().eq_ignore_ascii_case(name))
        .map(|a| html_escape::decode_html_entities(&a.value).into_owned())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn is_audio(kind: &str, address: &str) -> bool {
    if kind.starts_with("audio/") || kind.starts_with("video/") {
        return true;
    }
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let ext = path.rsplit('.').next().unwrap_or_default();
    EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
}

/// Which transcript to take when a feed offers several: one with times first.
fn transcript_rank(kind: &str) -> u8 {
    match kind {
        k if k.contains("vtt") => 5,
        k if k.contains("srt") || k.contains("subrip") => 4,
        k if k.contains("json") => 3,
        k if k.contains("html") => 2,
        _ => 1,
    }
}

pub enum Read {
    Feed(Box<Parsed>),
    /// A web page: the feed it names, if any.
    Page(Option<String>),
}

pub fn read(body: &[u8], content_type: &str, base: &str) -> Result<Read> {
    let text = decode(body, content_type);
    if is_page(&text) {
        return Ok(Read::Page(feed_of_page(&text, base)));
    }
    Ok(Read::Feed(Box::new(parse(&text)?)))
}

pub fn parse(text: &str) -> Result<Parsed> {
    let mut reader = quick_xml::Reader::from_str(text);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;

    let mut out = Parsed::default();
    let mut item: Option<Item> = None;
    let mut rank = 0;
    // the tags we're inside, and the words of the innermost one
    let mut path: Vec<String> = Vec::new();
    let mut words = String::new();
    let mut known = false;
    loop {
        let event = match reader.read_event() {
            Ok(e) => e,
            // a feed cut off part way still has its newest episodes
            Err(_) if !out.items.is_empty() => break,
            Err(_) => bail!("That isn't a podcast feed Tubcal can read."),
        };
        let (start, empty) = match &event {
            Event::Start(e) => (Some(e), false),
            Event::Empty(e) => (Some(e), true),
            _ => (None, false),
        };
        if let Some(e) = start {
            let name = e.name().as_ref().to_ascii_lowercase();
            match name.as_str() {
                "rss" | "feed" | "rdf:rdf" => known = true,
                "item" | "entry" => {
                    item = Some(Item::default());
                    rank = 0;
                }
                _ => opened(&name, e, &mut out, item.as_mut(), &mut rank),
            }
            words.clear();
            if !empty {
                path.push(name);
            }
            continue;
        }
        match event {
            Event::Text(t) => words.push_str(&t.xml10_content()),
            Event::CData(t) => words.push_str(&t.xml10_content()),
            Event::GeneralRef(r) => match r.resolve_char_ref() {
                Ok(Some(c)) => words.push(c),
                _ => {
                    let name = format!("&{};", r.xml10_content());
                    words.push_str(&html_escape::decode_html_entities(&name));
                }
            },
            Event::End(e) => {
                let name = e.name().as_ref().to_ascii_lowercase();
                // tags closed out of order: back to the one that's meant
                match path.iter().rposition(|p| *p == name) {
                    Some(at) => path.truncate(at),
                    None => continue,
                }
                if matches!(name.as_str(), "item" | "entry") {
                    if let Some(done) = item.take().and_then(finished) {
                        out.items.push(done);
                    }
                } else {
                    let inside = path.last().map(String::as_str).unwrap_or_default();
                    closed(&name, inside, &words, &mut out, item.as_mut());
                }
                words.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(known, "That isn't a podcast feed Tubcal can read.");
    ensure!(
        !out.items.is_empty(),
        "That feed has no episodes to listen to."
    );
    if out.title.is_empty() {
        out.title = "Untitled podcast".into();
    }
    Ok(out)
}

/// What a tag says in its attributes.
fn opened(name: &str, e: &BytesStart, out: &mut Parsed, item: Option<&mut Item>, rank: &mut u8) {
    match (name, item) {
        ("enclosure", Some(i)) => {
            let (url, kind) = (attribute(e, "url"), attribute(e, "type"));
            if i.audio.is_empty() && is_audio(&kind, &url) {
                i.audio = url;
                i.audio_type = kind;
                i.audio_bytes = attribute(e, "length").parse().unwrap_or(0).max(0);
            }
        }
        ("link", Some(i)) | ("atom:link", Some(i)) => {
            let href = attribute(e, "href");
            match attribute(e, "rel").as_str() {
                "enclosure" => {
                    let kind = attribute(e, "type");
                    if i.audio.is_empty() && is_audio(&kind, &href) {
                        i.audio = href;
                        i.audio_type = kind;
                        i.audio_bytes = attribute(e, "length").parse().unwrap_or(0).max(0);
                    }
                }
                "alternate" | "" if i.link.is_empty() => i.link = href,
                _ => {}
            }
        }
        ("link", None) if attribute(e, "rel") != "self" && out.site.is_empty() => {
            out.site = attribute(e, "href");
        }
        ("itunes:image", Some(i)) => i.image = attribute(e, "href"),
        ("itunes:image", None) => out.image = attribute(e, "href"),
        ("podcast:chapters", Some(i)) => i.chapters_url = attribute(e, "url"),
        ("podcast:transcript", Some(i)) => {
            let kind = attribute(e, "type").to_ascii_lowercase();
            let r = transcript_rank(&kind);
            let url = attribute(e, "url");
            if r > *rank && !url.is_empty() {
                *rank = r;
                i.transcript = url;
                i.transcript_type = kind;
            }
        }
        ("psc:chapter", Some(i)) if i.chapters.len() < 500 => {
            i.chapters.push(Chapter {
                start: seconds(&attribute(e, "start")),
                title: title(&attribute(e, "title")),
                link: attribute(e, "href"),
            });
        }
        _ => {}
    }
}

/// What a tag says between its start and its end.
fn closed(name: &str, inside: &str, words: &str, out: &mut Parsed, item: Option<&mut Item>) {
    let Some(i) = item else {
        // the channel's own; `image` and `itunes:owner` have titles and names too
        match (inside, name) {
            ("channel" | "feed", "title") => out.title = title(words),
            ("channel" | "feed", "itunes:author") => out.author = title(words),
            ("author", "name") if out.author.is_empty() => out.author = title(words),
            ("channel" | "feed", "description" | "itunes:summary" | "subtitle")
                if words.trim().len() > out.about.len() =>
            {
                out.about = words.trim().to_owned();
            }
            ("channel", "link") if out.site.is_empty() => out.site = words.trim().to_owned(),
            ("channel", "language") => out.language = words.trim().to_ascii_lowercase(),
            ("channel", "itunes:type") => out.serial = words.trim().eq_ignore_ascii_case("serial"),
            ("channel", "itunes:explicit") => out.explicit = yes(words),
            ("channel", "itunes:new-feed-url") => out.moved = words.trim().to_owned(),
            ("image", "url") if out.image.is_empty() => out.image = words.trim().to_owned(),
            _ => {}
        }
        return;
    };
    match name {
        "title" if inside == "item" || inside == "entry" => i.title = title(words),
        "itunes:title" if i.title.is_empty() => i.title = title(words),
        "guid" | "id" => i.guid = words.trim().to_owned(),
        "link" if i.link.is_empty() => i.link = words.trim().to_owned(),
        "description" | "content:encoded" | "itunes:summary" | "summary" | "content"
            if words.trim().len() > i.notes.len() =>
        {
            i.notes = words.trim().to_owned();
        }
        "pubdate" | "published" => i.published_at = when(words),
        "updated" if i.published_at == 0 => i.published_at = when(words),
        "itunes:duration" => i.duration = seconds(words),
        "itunes:season" | "podcast:season" => i.season = words.trim().parse().unwrap_or(0),
        "itunes:episode" | "podcast:episode" => i.number = words.trim().parse().unwrap_or(0),
        "itunes:episodetype" => i.kind = words.trim().to_ascii_lowercase(),
        _ => {}
    }
}

fn finished(mut i: Item) -> Option<Item> {
    fetch::web(&i.audio)?;
    if i.guid.is_empty() {
        i.guid = i.audio.clone();
    }
    if i.title.is_empty() {
        i.title = "Untitled episode".into();
    }
    if !matches!(i.kind.as_str(), "trailer" | "bonus") {
        i.kind = "full".into();
    }
    for address in [
        &mut i.link,
        &mut i.image,
        &mut i.chapters_url,
        &mut i.transcript,
    ] {
        if fetch::web(address).is_none() {
            address.clear();
        }
    }
    if i.notes.len() > 200_000 {
        let mut end = 200_000;
        while !i.notes.is_char_boundary(end) {
            end -= 1;
        }
        i.notes.truncate(end);
    }
    i.chapters.sort_by(|a, b| a.start.total_cmp(&b.start));
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOW: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:podcast="https://podcastindex.org/namespace/1.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:psc="http://podlove.org/simple-chapters">
<channel><title>Rain &amp;amp; Tea</title><link>https://rain.example/</link>
<atom:link href="https://rain.example/feed" rel="self" type="application/rss+xml"/>
<description>Short.</description><itunes:summary>A longer word about the show.</itunes:summary>
<itunes:author>Anna</itunes:author><itunes:type>serial</itunes:type><itunes:explicit>false</itunes:explicit><language>en-GB</language>
<itunes:image href="https://rain.example/big.jpg"/><image><url>https://rain.example/small.jpg</url><title>Not this</title></image>
<itunes:owner><itunes:name>Nor this</itunes:name></itunes:owner>
<item><title>The kettle &#8212; part&nbsp;1</title><guid isPermaLink="false">one</guid><link>https://rain.example/1</link>
<pubDate>Mon, 14 Dec 2026 10:00:00 +0000</pubDate>
<enclosure url="https://cdn.example/1.mp3?a=1&amp;b=2" length="1234" type="audio/mpeg"/>
<description>Brief</description><content:encoded><![CDATA[<p>In full, with a <a href="https://x.example">link</a></p>]]></content:encoded>
<itunes:duration>1:02:03</itunes:duration><itunes:season>2</itunes:season><itunes:episode>7</itunes:episode>
<podcast:transcript url="https://rain.example/1.txt" type="text/plain"/>
<podcast:transcript url="https://rain.example/1.vtt" type="text/vtt"/>
<podcast:transcript url="https://rain.example/1.html" type="text/html"/>
<podcast:chapters url="https://rain.example/1.json" type="application/json+chapters"/>
<psc:chapters><psc:chapter start="00:05:00" title="Second"/><psc:chapter start="0" title="First"/></psc:chapters></item>
<item><title>A post with nothing to hear</title><guid>two</guid></item>
<item><title>Trailer</title><enclosure url="https://cdn.example/t.m4a" type="" length=""/><itunes:episodeType>Trailer</itunes:episodeType><itunes:duration>75</itunes:duration></item>
</channel></rss>"#;

    #[test]
    fn a_show_with_everything() {
        let p = parse(SHOW).unwrap();
        assert_eq!(p.title, "Rain & Tea");
        assert_eq!(p.author, "Anna");
        assert_eq!(p.about, "A longer word about the show.");
        assert_eq!(p.image, "https://rain.example/big.jpg");
        assert_eq!(p.site, "https://rain.example/");
        assert!(p.serial && !p.explicit);
        assert_eq!(p.items.len(), 2);
        let one = &p.items[0];
        assert_eq!(one.title, "The kettle — part 1");
        assert_eq!(one.guid, "one");
        assert_eq!(one.audio, "https://cdn.example/1.mp3?a=1&b=2");
        assert_eq!(one.audio_bytes, 1234);
        assert!(one.notes.starts_with("<p>In full"));
        assert_eq!(one.published_at, 1_797_242_400);
        assert_eq!(one.duration, 3723.);
        assert_eq!((one.season, one.number), (2, 7));
        assert_eq!(one.transcript, "https://rain.example/1.vtt");
        assert_eq!(one.chapters_url, "https://rain.example/1.json");
        assert_eq!(one.chapters[0].title, "First");
        assert_eq!(one.chapters[1].start, 300.);
        let two = &p.items[1];
        assert_eq!(two.kind, "trailer");
        assert_eq!(two.guid, "https://cdn.example/t.m4a");
        assert_eq!(two.duration, 75.);
    }

    #[test]
    fn broken_feeds_give_what_they_have() {
        let cut = &SHOW[..SHOW.find("<item><title>Trailer").unwrap()];
        assert_eq!(parse(cut).unwrap().items.len(), 1);
        let messy = r#"<rss><channel><title>Salt & Pepper</title><item><title><b>Odd</title>
            <enclosure url='https://cdn.example/x.mp3' type='audio/mpeg'/></item></channel></rss>"#;
        let p = parse(messy).unwrap();
        assert_eq!(p.title, "Salt & Pepper");
        assert_eq!(p.items[0].audio, "https://cdn.example/x.mp3");
        assert!(parse("<rss><channel><title>Blog</title></channel></rss>").is_err());
        assert!(parse("not xml at all").is_err());
    }

    #[test]
    fn atom_and_old_encodings() {
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Air</title><author><name>Bo</name></author>
            <entry><id>tag:a</id><title>One</title><updated>2026-12-14T10:00:00Z</updated>
            <link rel="alternate" href="https://air.example/1"/>
            <link rel="enclosure" type="audio/ogg" length="9" href="https://air.example/1.ogg"/></entry></feed>"#;
        let p = parse(atom).unwrap();
        assert_eq!((p.title.as_str(), p.author.as_str()), ("Air", "Bo"));
        assert_eq!(p.items[0].link, "https://air.example/1");
        assert_eq!(p.items[0].published_at, 1_797_242_400);
        let latin = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><rss><channel><title>Caf\xe9</title><item><enclosure url=\"https://a.example/1.mp3\"/></item></channel></rss>";
        let Read::Feed(p) = read(latin, "text/xml", "https://a.example").unwrap() else {
            panic!("a feed")
        };
        assert_eq!(p.title, "Café");
    }

    #[test]
    fn a_page_names_its_feed() {
        let page = br#"<!DOCTYPE html><html><head><link rel="alternate" type="application/rss+xml" href="/feed?a=1&amp;b=2"></head></html>"#;
        let Read::Page(Some(url)) = read(page, "text/html", "https://a.example/show").unwrap()
        else {
            panic!("a page")
        };
        assert_eq!(url, "https://a.example/feed?a=1&b=2");
    }

    #[test]
    fn times() {
        assert_eq!(seconds("62:03"), 3723.);
        assert_eq!(seconds("90"), 90.);
        assert_eq!(seconds("00:01:02.500"), 62.5);
        assert_eq!(seconds("about an hour"), 0.);
        assert_eq!(when("Tue, 14 Dec 2026 10:00:00 GMT"), 1_797_242_400);
        assert_eq!(when("whenever"), 0);
    }
}

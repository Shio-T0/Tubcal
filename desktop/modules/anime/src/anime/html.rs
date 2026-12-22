//! What people post on AniList (statuses, replies, forum threads and their
//! comments) comes as HTML with some of its Markdown left in. This turns it into
//! the Markdown Slint draws: paragraphs, line breaks, bold and italics, lists,
//! links (AniList's own pages open in the app, the rest in the browser), and
//! spoilers kept behind a line you can press. Pictures can't sit in the text,
//! so they're gathered apart for a row of their own, and YouTube videos become
//! links the player opens. Everything else is escaped: nothing anyone writes is
//! ever taken as markup by accident.

use super::md::target;
use crate::rich::escape;

#[derive(Debug, Default)]
pub struct Post {
    pub markdown: String,
    /// Pictures big enough to look at (emoji-sized ones are left out).
    pub pictures: Vec<String>,
    /// Each picture's width as written ("220", "50%", or "" for none).
    pub widths: Vec<String>,
    /// It has a spoiler, shown or not.
    pub spoilers: bool,
    /// Cut short, at `limit` letters.
    pub cut: bool,
}

#[derive(Clone, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    code: bool,
    /// in an `<a>` that goes nowhere: people use it to colour words
    tint: bool,
    link: Option<String>,
}

struct Span {
    text: String,
    style: Style,
    brk: bool, // a line break, not text
}

#[derive(Default)]
struct Out {
    paras: Vec<String>,
    spans: Vec<Span>,
    bullet: bool,
    letters: usize,
    limit: usize,
    cut: bool,
    /// the colour for `tint` words ("#5a7fa8"), or none
    tint: String,
}

impl Out {
    fn text(&mut self, t: &str, style: &Style) {
        if self.cut || t.is_empty() {
            return;
        }
        let mut t = t.to_string();
        let visible = t.chars().filter(|c| !c.is_whitespace()).count();
        if self.limit > 0 && self.letters + visible > self.limit {
            // cut at a word, near where the limit falls
            let room = self.limit.saturating_sub(self.letters);
            let mut seen = 0;
            let mut end = t.len();
            for (i, c) in t.char_indices() {
                if !c.is_whitespace() {
                    seen += 1;
                }
                if seen > room {
                    end = t[..i].rfind(char::is_whitespace).unwrap_or(i);
                    break;
                }
            }
            t.truncate(end);
            t = t.trim_end().to_string() + "…";
            self.cut = true;
        }
        self.letters += visible;
        match self.spans.last_mut() {
            Some(last) if !last.brk && last.style == *style => last.text.push_str(&t),
            _ => self.spans.push(Span { text: t, style: style.clone(), brk: false }),
        }
    }

    fn line_break(&mut self) {
        if self.cut {
            return;
        }
        self.spans.push(Span { text: String::new(), style: Style::default(), brk: true });
    }

    /// The paragraph so far, as Markdown. Styles stay open across spans that
    /// share them, and their marks always touch words, never spaces.
    fn flush(&mut self) {
        let spans = std::mem::take(&mut self.spans);
        let mut md = String::new();
        let mut open: Vec<&'static str> = Vec::new(); // marks, outermost first
        let mut space = false; // a space is owed before the next word
        fn close(md: &mut String, open: &mut Vec<&'static str>, from: usize) {
            while open.len() > from {
                let m = open.pop().unwrap_or("");
                md.push_str(match m {
                    "<u>" => "</u>",
                    "<font>" => "</font>",
                    m => m,
                });
            }
        }
        for s in &spans {
            if s.brk {
                close(&mut md, &mut open, 0);
                if !md.is_empty() {
                    md.push_str("  \n");
                }
                space = false;
                continue;
            }
            // runs of space are one space, as in HTML
            let lead = s.text.starts_with(char::is_whitespace);
            let trail = s.text.ends_with(char::is_whitespace);
            let flat = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if flat.is_empty() {
                space |= lead || trail;
                continue;
            }
            space |= lead;
            let tinted = s.style.tint && s.style.link.is_none() && !self.tint.is_empty();
            let want: Vec<&'static str> = [(s.style.bold, "**"), (s.style.italic, "*"), (s.style.strike, "~~"), (s.style.underline, "<u>"), (tinted, "<font>")]
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, m)| m)
                .collect();
            // close from the first mark that isn't wanted any more
            let keep = open.iter().position(|m| !want.contains(m)).unwrap_or(open.len());
            close(&mut md, &mut open, keep);
            if space && !md.is_empty() && !md.ends_with('\n') {
                md.push(' ');
            }
            for m in want {
                if !open.contains(&m) {
                    if m == "<font>" {
                        md.push_str(&format!("<font color=\"{}\">", self.tint));
                    } else {
                        md.push_str(m);
                    }
                    open.push(m);
                }
            }
            // code is taken as typed: backticks around it, long enough that
            // none inside can close it
            let piece = if s.style.code {
                let ticks = "`".repeat(flat.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1);
                let pad = if flat.starts_with('`') || flat.ends_with('`') { " " } else { "" };
                format!("{ticks}{pad}{flat}{pad}{ticks}")
            } else {
                escape(&flat)
            };
            match &s.style.link {
                Some(to) => md.push_str(&format!("[{piece}]({})", url_part(to))),
                None => md.push_str(&piece),
            }
            space = trail;
        }
        close(&mut md, &mut open, 0);
        let md = md.trim().to_string();
        if md.is_empty() {
            self.bullet = false;
            return;
        }
        let md = if self.bullet { format!("•\u{a0}{md}") } else { md };
        self.bullet = false;
        self.paras.push(md);
    }
}

/// A link's text when it's only the address: an AniList page by the name in
/// its address ("Full Metal Panic"), anywhere else by where it is, shortened.
pub(super) fn friendly(url: &str) -> String {
    let rest = url.split_once("://").map(|x| x.1).unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let mut parts = rest.split('/');
    let host = parts.next().unwrap_or("");
    let path: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
    if host == "anilist.co" {
        if let [kind, id, slug, ..] = path.as_slice() {
            if id.parse::<i64>().is_ok() && matches!(*kind, "anime" | "manga" | "character" | "staff" | "studio") {
                return slug.replace('-', " ");
            }
        }
        if let ["user", name, ..] = path.as_slice() {
            return name.to_string();
        }
    }
    let short = format!("{host}/{}", path.join("/"));
    let short = short.trim_end_matches('/');
    if short.chars().count() > 42 {
        short.chars().take(40).collect::<String>() + "…"
    } else {
        short.to_string()
    }
}

/// A link's address as Markdown can carry it.
fn url_part(to: &str) -> String {
    to.chars()
        .map(|c| match c {
            ' ' => "%20".to_string(),
            '(' => "%28".to_string(),
            ')' => "%29".to_string(),
            '<' => "%3C".to_string(),
            '>' => "%3E".to_string(),
            c => c.to_string(),
        })
        .collect()
}

pub fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find('&') {
        out.push_str(&rest[..a]);
        let after = &rest[a..];
        let Some(semi) = after[..after.len().min(10)].find(';') else {
            out.push('&');
            rest = &after[1..];
            continue;
        };
        let name = &after[1..semi];
        let c = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A YouTube video's id, from an id or any of YouTube's addresses for it.
pub fn youtube_id(s: &str) -> Option<String> {
    let ok = |v: &str| v.len() == 11 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let s = s.trim();
    if ok(s) {
        return Some(s.to_string());
    }
    let rest = s.split_once("://").map(|x| x.1).unwrap_or(s);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.");
    let found = if host == "youtu.be" {
        path.split(['?', '#', '/']).next()
    } else if host == "youtube.com" || host == "youtube-nocookie.com" {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        query.split(['&', '#']).find_map(|kv| kv.strip_prefix("v=")).or_else(|| {
            let mut parts = route.split('/');
            match parts.next() {
                Some("embed" | "shorts" | "live" | "v") => parts.next(),
                _ => None,
            }
        })
    } else {
        None
    };
    found.filter(|v| ok(v)).map(String::from)
}

/// An attribute's value, in single quotes, double quotes or none.
pub(super) fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        let before_ok = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = lower[at + name.len()..].trim_start();
        if before_ok && rest.starts_with('=') {
            let start = tag.len() - rest.len() + 1;
            let v = tag[start..].trim_start();
            let value = if let Some(q) = v.chars().next().filter(|c| *c == '\'' || *c == '"') {
                let body = &v[1..];
                body.find(q).map(|e| &body[..e]).unwrap_or(body)
            } else {
                v.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("")
            };
            return Some(entities(value));
        }
        from = at + name.len();
    }
    None
}

/// Where a `_` opens italics: after a space or the start, before a letter.
fn italic_start(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    (0..b.len()).find(|&i| {
        b[i] == b'_'
            && (i == 0 || !(b[i - 1] as char).is_alphanumeric() && b[i - 1] != b'_')
            && i + 1 < b.len()
            && b[i + 1] != b'_'
            && !(b[i + 1] as char).is_whitespace()
    })
}

/// Where the `_` that closes italics is, in what follows the opening one.
fn italic_end(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    (0..b.len()).find(|&i| {
        b[i] == b'_'
            && i > 0
            && !(b[i - 1] as char).is_whitespace()
            && (i + 1 == b.len() || !(b[i + 1] as char).is_alphanumeric() && b[i + 1] != b'_')
    })
}

/// Markdown left inside the HTML (`[text](url)`, `__bold__`) in a run of text.
fn loose_markdown(text: &str, style: &Style, out: &mut Out) {
    let mut rest = text;
    while !rest.is_empty() {
        let link_at = rest.find('[');
        let bold_at = rest.find("__");
        let italic_at = italic_start(rest);
        let next = [link_at, bold_at, italic_at].into_iter().flatten().min();
        let Some(at) = next else {
            out.text(rest, style);
            return;
        };
        if Some(at) == italic_at && Some(at) != bold_at {
            if let Some(end) = italic_end(&rest[at + 1..]) {
                out.text(&rest[..at], style);
                loose_markdown(&rest[at + 1..at + 1 + end], &Style { italic: true, ..style.clone() }, out);
                rest = &rest[at + 1 + end + 1..];
                continue;
            }
        }
        if Some(at) == bold_at {
            if let Some(end) = rest[at + 2..].find("__") {
                out.text(&rest[..at], style);
                let inner = &rest[at + 2..at + 2 + end];
                out.text(inner, &Style { bold: true, ..style.clone() });
                rest = &rest[at + 2 + end + 2..];
                continue;
            }
        } else if let Some(mid) = rest[at..].find("](") {
            let label = &rest[at + 1..at + mid];
            let after = &rest[at + mid + 2..];
            if let Some(close) = after.find(')') {
                if !label.contains('[') && !label.is_empty() {
                    out.text(&rest[..at], style);
                    let link = target(&after[..close]);
                    out.text(label, &Style { link, ..style.clone() });
                    rest = &after[close + 1..];
                    continue;
                }
            }
        }
        out.text(&rest[..at + 1], style);
        rest = &rest[at + 1..];
    }
}

/// A post's HTML as Markdown. `limit` (letters) cuts it short for a list; 0 keeps
/// it whole. Spoilers are a line to press unless `show_spoilers`.
pub fn post(html: &str, show_spoilers: bool, limit: usize) -> Post {
    post_with(html, show_spoilers, limit, "")
}

/// The same, with words in an `<a>` that goes nowhere in `tint` ("#5a7fa8"), as
/// AniList shows them in the writer's colour.
pub fn post_with(html: &str, show_spoilers: bool, limit: usize, tint: &str) -> Post {
    let mut out = Out { limit, tint: tint.to_string(), ..Default::default() };
    let mut pictures = Vec::new();
    let mut spoilers = false;
    // what's open: the styles, and the spans a spoiler started at
    let mut widths = Vec::new();
    let mut bold = 0;
    let mut italic = 0;
    let mut strike = 0;
    let mut underline = 0;
    let mut code = 0;
    let mut link: Option<String> = None;
    let mut href = String::new();
    // the <a>s open: true for one that goes nowhere
    let mut anchors: Vec<bool> = Vec::new();
    let mut tinted = 0;
    let mut spans_open = 0;
    let mut hiding: Option<usize> = None; // the span depth a hidden spoiler started at
    let mut showing: Vec<usize> = Vec::new();
    // inside a <video>: its words are for browsers that can't play it
    let mut video: Option<String> = None;
    let mut rest = html;
    let style = |bold: i32, italic: i32, strike: i32, (underline, code, tinted): (i32, i32, i32), link: &Option<String>| Style {
        bold: bold > 0,
        italic: italic > 0,
        strike: strike > 0,
        underline: underline > 0,
        code: code > 0,
        tint: tinted > 0,
        link: link.clone(),
    };
    while !rest.is_empty() {
        let lt = rest.find('<').unwrap_or(rest.len());
        if lt > 0 {
            if hiding.is_none() && video.is_none() {
                let text = entities(&rest[..lt]);
                if link.is_some() && text.trim() == href {
                    out.text(&friendly(&href), &style(bold, italic, strike, (underline, code, tinted), &link));
                } else if link.is_some() {
                    out.text(&text, &style(bold, italic, strike, (underline, code, tinted), &link));
                } else if code > 0 {
                    // code is as typed: no markdown inside it
                    out.text(&text, &style(bold, italic, strike, (underline, code, tinted), &link));
                } else {
                    loose_markdown(&text, &style(bold, italic, strike, (underline, code, tinted), &link), &mut out);
                }
            }
            rest = &rest[lt..];
            continue;
        }
        // a "<" that doesn't start a tag is someone's text (">^<")
        let starts_tag = rest[1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let gt = rest.find('>').filter(|_| starts_tag);
        let Some(gt) = gt else {
            if hiding.is_none() {
                out.text("<", &style(bold, italic, strike, (underline, code, tinted), &link));
            }
            rest = &rest[1..];
            continue;
        };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        // a spoiler: <span class='markdown_spoiler'><span>…</span></span>
        if name == "span" {
            if closing {
                if hiding == Some(spans_open) {
                    hiding = None;
                } else if showing.last() == Some(&spans_open) {
                    showing.pop();
                    out.flush();
                }
                spans_open = spans_open.saturating_sub(1);
            } else {
                spans_open += 1;
                let class = attr(tag, "class").unwrap_or_default();
                if class.contains("spoiler") && hiding.is_none() {
                    spoilers = true;
                    if show_spoilers {
                        out.flush();
                        showing.push(spans_open);
                    } else {
                        out.flush();
                        out.text(
                            "A part that gives the story away. Press to read it.",
                            &Style { italic: true, link: Some("spoilers:".into()), ..Style::default() },
                        );
                        out.flush();
                        hiding = Some(spans_open);
                    }
                }
            }
            continue;
        }
        if hiding.is_some() {
            continue;
        }
        match (name.as_str(), closing) {
            ("br", _) => out.line_break(),
            ("p" | "div" | "center" | "blockquote" | "ul" | "ol" | "pre" | "hr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6", _) => {
                out.flush();
                if !closing && name.starts_with('h') && name.len() == 2 {
                    bold += 1;
                } else if closing && name.starts_with('h') && name.len() == 2 {
                    bold = (bold - 1).max(0);
                }
                if !closing && name == "div" {
                    let class = attr(tag, "class").unwrap_or_default();
                    if class.contains("youtube") {
                        let id = attr(tag, "id").unwrap_or_default();
                        // AniList passes on whatever was written: an id, or a whole address
                        let to = youtube_id(&id).map(|v| format!("video:{v}")).or_else(|| target(&id));
                        if let Some(to) = to {
                            out.text("A video on YouTube", &Style { link: Some(to), ..Style::default() });
                            out.flush();
                        }
                    }
                }
                if name == "blockquote" {
                    italic = if closing { (italic - 1).max(0) } else { italic + 1 };
                }
            }
            ("video", false) => video = Some(attr(tag, "src").unwrap_or_default()),
            ("source", false) if video.as_deref() == Some("") => video = Some(attr(tag, "src").unwrap_or_default()),
            ("video", true) => {
                if let Some(to) = video.take().and_then(|src| target(&src)) {
                    out.flush();
                    out.text("A short video", &Style { link: Some(to), ..Style::default() });
                    out.flush();
                }
            }
            ("li", false) => {
                out.flush();
                out.bullet = true;
            }
            ("li", true) => out.flush(),
            ("b" | "strong", false) => bold += 1,
            ("b" | "strong", true) => bold = (bold - 1).max(0),
            ("i" | "em", false) => italic += 1,
            ("i" | "em", true) => italic = (italic - 1).max(0),
            ("u" | "ins", false) => underline += 1,
            ("u" | "ins", true) => underline = (underline - 1).max(0),
            ("code", false) => code += 1,
            ("code", true) => code = (code - 1).max(0),
            ("del" | "s" | "strike", false) => strike += 1,
            ("del" | "s" | "strike", true) => strike = (strike - 1).max(0),
            ("a", false) => {
                href = attr(tag, "href").unwrap_or_default();
                let to = target(&href);
                anchors.push(to.is_none());
                if to.is_some() {
                    link = to;
                } else {
                    tinted += 1;
                }
            }
            ("a", true) => match anchors.pop() {
                Some(true) => tinted = (tinted - 1).max(0),
                _ => link = None,
            },
            ("img", false) => {
                let src = attr(tag, "src").unwrap_or_default();
                let width = attr(tag, "width").and_then(|w| w.trim_end_matches("px").trim().parse::<i64>().ok());
                let small = width.is_some_and(|w| w > 0 && w < 64);
                if (src.starts_with("https://") || src.starts_with("http://")) && !small && !pictures.contains(&src) {
                    pictures.push(src);
                    widths.push(attr(tag, "width").unwrap_or_default().trim().to_string());
                }
            }
            _ => {}
        }
    }
    out.flush();
    Post { markdown: out.paras.join("\n\n"), pictures, widths, spoilers, cut: out.cut }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_links_and_pictures() {
        let p = post(
            "<p>I watched <strong>New Era</strong> today.</p>\n<img width='220' src='https://x.test/a.jpg'>\n<p><a href=\"https://anilist.co/anime/71/Full-Metal-Panic\">Full Metal Panic</a><br />\nand more</p>",
            false,
            0,
        );
        assert_eq!(p.markdown, "I watched **New Era** today\\.\n\n[Full Metal Panic](title:71)  \nand more");
        let bare = post("<p><a href='https://anilist.co/anime/71/Full-Metal-Panic'>https://anilist.co/anime/71/Full-Metal-Panic</a></p>", false, 0);
        assert_eq!(bare.markdown, "[Full Metal Panic](title:71)");
        assert_eq!(p.pictures, vec!["https://x.test/a.jpg".to_string()]);
    }

    #[test]
    fn spoilers_hide_and_show() {
        let html = "<p>Before <span class='markdown_spoiler'><span>he dies</span></span> after</p>";
        let hidden = post(html, false, 0);
        assert!(hidden.spoilers);
        assert!(!hidden.markdown.contains("dies"));
        assert!(hidden.markdown.contains("(spoilers:)"));
        assert!(hidden.markdown.contains("after"));
        let shown = post(html, true, 0);
        assert!(shown.markdown.contains("he dies"));
    }

    #[test]
    fn markup_from_people_is_escaped() {
        let p = post("<p>*not bold* and [a](javascript:x) &lt;b&gt;</p>", false, 0);
        assert!(p.markdown.contains("\\*not bold\\*"));
        assert!(!p.markdown.contains("](javascript"));
        assert!(p.markdown.contains("\\<b\\>"));
    }

    #[test]
    fn small_pictures_and_videos() {
        let p = post("<center><img width='15' src='https://x.test/e.gif'> <div class='youtube' id='dQw4w9WgXcQ'></div></center>", false, 0);
        assert!(p.pictures.is_empty());
        assert!(p.markdown.contains("(video:dQw4w9WgXcQ)"));
    }

    #[test]
    fn styles_side_by_side() {
        let p = post("<h1><a> ⌞<em>Daily Art</em> ⌝ </a></h1><p>said _softly_ and snake_case</p>", false, 0);
        assert_eq!(p.markdown, "**⌞*Daily Art* ⌝**\n\nsaid *softly* and snake\\_case");
    }

    #[test]
    fn cut_short() {
        let p = post("<p>one two three four five six seven eight nine ten</p>", false, 12);
        assert!(p.cut);
        assert!(p.markdown.ends_with('…'));
        assert!(p.markdown.len() < 30);
    }

    #[test]
    fn youtube_ids_from_addresses() {
        assert_eq!(youtube_id("dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(youtube_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(youtube_id("https://youtu.be/dQw4w9WgXcQ?si=x").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(youtube_id("https://youtube.com/shorts/dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(youtube_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
        let p = post("<div class='youtube' id='https://www.youtube.com/watch?v=dQw4w9WgXcQ'></div>", false, 0);
        assert_eq!(p.markdown, "[A video on YouTube](video:dQw4w9WgXcQ)");
    }

    #[test]
    fn short_videos_are_a_link() {
        let p = post("<video muted loop autoplay controls><source src='https://x.test/c.webm'>Your browser does not support the video tag.</video>", false, 0);
        assert_eq!(p.markdown, "[A short video](https://x.test/c.webm)");
    }

    #[test]
    fn lists_and_loose_markdown() {
        let p = post("<ul>\n<li>Site stability</li>\n<li>A [mobile](https://example.com) app</li>\n</ul>", false, 0);
        assert_eq!(p.markdown, "•\u{a0}Site stability\n\n•\u{a0}A [mobile](https://example.com) app");
    }
}

//! A message's words, as the page draws them. Whatever a message says is only
//! words: the few things HTML may do here (bold, lists, quotes, code, links)
//! go through the core's `blocks`, and nothing in it is ever fetched.

use crate::blocks::{self, Block};
use crate::matrix::talk::Words;
use dom_query::{Document, NodeRef, Selection};
use std::sync::LazyLock;

/// Where hidden words lead when they're pressed. Nobody can own this name.
pub const REVEAL: &str = "https://reveal.invalid/";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub blocks: Vec<Block>,
    /// Links that say they go one place and go to another: the address, and
    /// where it really leads.
    pub odd: Vec<(String, String)>,
    /// It has words hidden behind a press.
    pub secret: bool,
}

/// Plain text as HTML: every character itself, lines and blank lines kept.
fn to_html(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.split("\n\n").filter(|p| !p.trim().is_empty()).map(|p| format!("<p>{}</p>", html(p.trim_matches('\n')).replace('\n', "<br>"))).collect()
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `open`: hidden words are shown. `lead`: a name before the first word, for
/// "/me waves".
pub fn read(w: &Words, open: bool, lead: Option<&str>) -> Said {
    let body = match &w.html {
        Some(h) => h.clone(),
        None => to_html(&w.text),
    };
    let body = match lead {
        Some(n) => format!("{} {}", html(n), body.strip_prefix("<p>").map(|b| b.replacen("</p>", "", 1)).unwrap_or(body)),
        None => body,
    };
    let doc = Document::from(format!("<div id=\"tubcal-words\">{body}</div>"));
    let mut out = Said::default();
    // an old kind of reply begins with what it answers: that's shown apart
    doc.select("mx-reply, script, style, iframe, object, embed, video, audio, source, svg, math").remove();
    // a picture inside words is its description (a custom emoji is its name)
    for n in doc.select("img, picture").nodes() {
        let alt = n.attr("alt").or_else(|| n.attr("title")).map(|a| a.to_string()).unwrap_or_default();
        Selection::from(n.clone()).replace_with_html(html(&alt).as_str());
    }
    if !open {
        for n in doc.select("[data-mx-spoiler]").nodes() {
            out.secret = true;
            let why = n.attr("data-mx-spoiler").map(|a| a.to_string()).unwrap_or_default();
            let n_blocks = n.text().chars().count().clamp(4, 24);
            let label = if why.trim().is_empty() { "▒".repeat(n_blocks) } else { format!("▒▒ {} ▒▒", html(&blocks::cut(&why, 60))) };
            Selection::from(n.clone()).replace_with_html(format!("<a href=\"{REVEAL}\">{label}</a>").as_str());
        }
    }
    let root = doc.select("#tubcal-words");
    if let Some(r) = root.nodes().first() {
        find_links(r, 0);
        for a in root.select("a[href]").nodes() {
            let href = a.attr("href").map(|h| h.to_string()).unwrap_or_default();
            // the other way to write a Matrix address
            if href.starts_with("matrix:") {
                if let Some(to) = matrix_to(&href) {
                    a.set_attr("href", &to);
                }
                continue;
            }
            if let Some(to) = elsewhere(&a.text(), &href) {
                out.odd.push((href, to));
            }
        }
    }
    let inner = root.inner_html().to_string();
    out.blocks = blocks::from_message(&inner).into_iter().filter(|b| !matches!(b, Block::Picture { .. } | Block::Video { .. })).collect();
    if out.blocks.is_empty() && !w.text.trim().is_empty() && w.html.is_some() {
        return read(&Words { text: w.text.clone(), html: None }, open, lead);
    }
    out
}

/// `matrix:u/anna:example.org` as the web address that means the same.
fn matrix_to(uri: &str) -> Option<String> {
    use matrix_sdk::ruma::MatrixUri;
    use matrix_sdk::ruma::matrix_uri::MatrixId;
    let u = MatrixUri::parse(uri).ok()?;
    Some(match u.id() {
        MatrixId::User(i) => i.matrix_to_uri().to_string(),
        MatrixId::RoomAlias(i) => i.matrix_to_uri().to_string(),
        MatrixId::Room(i) => i.matrix_to_uri_via(u.via().to_vec()).to_string(),
        MatrixId::Event(r, e) => match matrix_sdk::ruma::RoomId::parse(r.as_str()) {
            Ok(r) => r.matrix_to_event_uri_via(e.clone(), u.via().to_vec()).to_string(),
            Err(_) => return None,
        },
        _ => return None,
    })
}

/// A link whose words are an address, but another one than it leads to.
fn elsewhere(words: &str, href: &str) -> Option<String> {
    let host = |s: &str| {
        let u = url::Url::parse(s).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
        Some(u.host_str()?.trim_start_matches("www.").to_ascii_lowercase())
    };
    let words = words.trim();
    let first = words.split_whitespace().next()?;
    let said = if first.contains("://") {
        host(first)
    } else {
        // "example.org/a" is one too; "e.g." and "3.5" aren't
        let name = first.split(['/', '?', '#']).next()?;
        let end = name.rsplit('.').next()?;
        (name.contains('.') && end.len() >= 2 && end.chars().all(|c| c.is_alphabetic()) && !name.contains('@')).then(|| host(&format!("https://{first}"))).flatten()
    }?;
    let to = host(href)?;
    let same = to == said || to.ends_with(&format!(".{said}")) || said.ends_with(&format!(".{to}"));
    (!same).then_some(to)
}

static LINK: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?i)\bhttps?://[^\s<>"]+|\bmatrix:[a-z]+/[^\s<>"]+|(?:^|[\s(])([#@!][^\s:<>"()]{1,200}:[a-z0-9.\-]+(?::\d{1,5})?)"#).expect("a pattern")
});

/// Addresses written as words become links.
fn find_links(n: &NodeRef, depth: usize) {
    if depth > 60 {
        return;
    }
    for c in n.children() {
        if c.is_text() {
            let t = c.text().to_string();
            if let Some(h) = with_links(&t) {
                c.replace_with_html(h);
            }
        } else if c.is_element() {
            let name = c.node_name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
            if !matches!(name.as_str(), "a" | "code" | "pre") {
                find_links(&c, depth + 1);
            }
        }
    }
}

fn with_links(t: &str) -> Option<String> {
    let mut out = String::new();
    let mut at = 0;
    for c in LINK.captures_iter(t) {
        let m = c.get(1).or_else(|| c.get(0))?;
        // what ends a sentence isn't part of the address, nor is a bracket
        // that was opened before it
        let mut s = m.as_str();
        while let Some(l) = s.chars().last() {
            let drop = matches!(l, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '…' | '。' | '、' | '」')
                || (l == ')' && s.matches(')').count() > s.matches('(').count())
                || (l == ']' && s.matches(']').count() > s.matches('[').count());
            if !drop {
                break;
            }
            s = &s[..s.len() - l.len_utf8()];
        }
        let to = if s.starts_with(['#', '@', '!']) {
            match crate::matrix::find::link(s) {
                Some(_) => format!("https://matrix.to/#/{}", s.replace('#', "%23").replace('/', "%2F")),
                None => continue,
            }
        } else if s.starts_with("matrix:") {
            match matrix_to(s) {
                Some(t) => t,
                None => continue,
            }
        } else {
            match url::Url::parse(s) {
                Ok(u) if u.host_str().is_some() => u.to_string(),
                _ => continue,
            }
        };
        out.push_str(&html(&t[at..m.start()]));
        out.push_str(&format!("<a href=\"{}\">{}</a>", html(&to), html(s)));
        at = m.start() + s.len();
    }
    if at == 0 && out.is_empty() {
        return None;
    }
    out.push_str(&html(&t[at..]));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: &str) -> Said {
        read(&Words { text: s.into(), html: None }, false, None)
    }
    fn rich(h: &str) -> Said {
        read(&Words { text: "words".into(), html: Some(h.into()) }, false, None)
    }
    fn md(s: &Said) -> Vec<String> {
        s.blocks
            .iter()
            .map(|b| match b {
                Block::Text { md, .. } => md.clone(),
                Block::Quote { md, .. } => format!("> {md}"),
                Block::Code { text } => format!("`{text}`"),
                Block::Head { text, .. } => format!("# {text}"),
                b => format!("{b:?}"),
            })
            .collect()
    }

    #[test]
    fn plain_words_keep_their_lines_and_mean_nothing_else() {
        assert_eq!(md(&plain("one\ntwo\n\nthree")), ["one\ntwo", "three"]);
        assert_eq!(md(&plain("**not** <b>bold</b>")), ["\\*\\*not\\*\\* \\<b\\>bold\\</b\\>"]);
    }

    #[test]
    fn addresses_become_links_without_the_full_stop() {
        assert_eq!(md(&plain("See https://example.org/a_(b), or (https://example.org).")), [
            "See [https\\:\\/\\/example\\.org\\/a\\_\\(b\\)](https://example.org/a_%28b%29), or \\([https\\://example\\.org](https://example.org/)\\)\\."
        ]
        .map(|s: &str| s.replace("\\/", "/")));
        assert!(md(&plain("ask @anna:example.org in #tea:example.org"))[0].contains("(https://matrix.to/#/@anna:example.org)"));
        assert!(md(&plain("ask @anna:example.org in #tea:example.org"))[0].contains("(https://matrix.to/#/%23tea:example.org)"));
        // times and mail addresses aren't anybody
        assert_eq!(md(&plain("at 10:30, mail a@b.org")), ["at 10\\:30, mail a@b\\.org"]);
    }

    #[test]
    fn nothing_in_a_message_is_fetched() {
        let s = rich("Hi <img src=\"https://evil.example/pixel.png\" alt=\"wave\"><img src=\"mxc://a/b\" data-mx-emoticon alt=\":blob:\"><iframe src=\"https://www.youtube.com/embed/dQw4w9WgXcQ\"></iframe><video src=\"x\"></video>");
        assert_eq!(md(&s), ["Hi wave\\:blob\\:"]);
        assert!(!format!("{s:?}").contains("evil"));
        assert!(!format!("{:?}", rich("<a href=\"javascript:alert(1)\">x</a>")).contains("javascript"));
    }

    #[test]
    fn hidden_words_are_not_there_until_they_are_opened() {
        let w = Words { text: "it was the butler".into(), html: Some("it was <span data-mx-spoiler=\"the end\">the butler</span>".into()) };
        let shut = read(&w, false, None);
        assert!(shut.secret && !format!("{shut:?}").contains("butler") && format!("{shut:?}").contains("the end"));
        assert_eq!(md(&read(&w, true, None)), ["it was the butler"]);
    }

    #[test]
    fn a_link_that_says_another_place_is_noticed() {
        assert_eq!(rich("<a href=\"https://evil.example/x\">https://bank.example/login</a>").odd, [("https://evil.example/x".into(), "evil.example".to_string())]);
        assert_eq!(rich("<a href=\"https://evil.example\">www.bank.example</a>").odd.len(), 1);
        for fine in [
            "<a href=\"https://www.example.org/a\">example.org</a>",
            "<a href=\"https://docs.example.org/a\">example.org/docs</a>",
            "<a href=\"https://example.org\">the page, v3.5</a>",
            "<a href=\"https://example.org\">e.g. this</a>",
        ] {
            assert!(rich(fine).odd.is_empty(), "{fine}");
        }
    }

    #[test]
    fn a_reply_does_not_repeat_what_it_answers() {
        assert_eq!(md(&rich("<mx-reply><blockquote>before</blockquote></mx-reply>Yes")), ["Yes"]);
        assert_eq!(md(&rich("<p>no</p><p>no</p><pre><code>a  b\nc</code></pre>")), ["no", "no", "`a  b\nc`"]);
    }

    #[test]
    fn an_action_begins_with_who_does_it() {
        assert_eq!(md(&read(&Words { text: "waves".into(), html: None }, false, Some("An_na"))), ["An\\_na waves"]);
    }

    #[test]
    fn a_page_in_a_message_does_not_take_all_day() {
        let deep = format!("{}x{}", "<div>".repeat(5000), "</div>".repeat(5000));
        let t = std::time::Instant::now();
        let _ = rich(&deep);
        assert!(t.elapsed().as_secs() < 3);
    }
}

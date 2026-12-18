//! AniList's own markup, as people write it in character and staff bios, made
//! into the Markdown Slint draws: bold kept, links to AniList pages turned into
//! the app's own (a character, a voice, a title, a studio), links elsewhere kept
//! for the browser, pictures and videos dropped, and spoilers (`~!…!~`) hidden
//! behind a line you can press until you ask to see them. Everything else is
//! escaped, so nothing in a bio is ever taken as markup by accident.

use crate::rich::escape;

pub struct Bio {
    pub markdown: String,
    pub spoilers: bool,
    pub empty: bool,
}

/// Where a link goes: an app route for AniList's pages, the web for the rest,
/// nothing for anything else.
pub fn target(url: &str) -> Option<String> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return None;
    }
    let rest = u.split_once("anilist.co/").map(|x| x.1).filter(|_| {
        let host = u.split('/').nth(2).unwrap_or("");
        host == "anilist.co" || host == "www.anilist.co"
    });
    if let Some(rest) = rest {
        let mut parts = rest.split('/');
        let kind = parts.next().unwrap_or("");
        let arg = parts.next().unwrap_or("");
        let id = arg.parse::<i64>().ok();
        let route = match (kind, id) {
            ("character", Some(id)) => Some(format!("character:{id}")),
            ("staff", Some(id)) => Some(format!("person:{id}")),
            ("anime", Some(id)) => Some(format!("title:{id}")),
            ("studio", Some(id)) => Some(format!("studio:{id}")),
            ("user", _) if !arg.is_empty() => Some(format!("user:{arg}")),
            _ => None,
        };
        if route.is_some() {
            return route;
        }
    }
    Some(u.to_string())
}

fn link(text: &str, to: &str) -> String {
    let t: String = to
        .chars()
        .map(|c| match c {
            ' ' => "%20".to_string(),
            '(' => "%28".to_string(),
            ')' => "%29".to_string(),
            '<' => "%3C".to_string(),
            '>' => "%3E".to_string(),
            c => c.to_string(),
        })
        .collect();
    format!("[{}]({t})", escape(text))
}

fn entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

/// One line's inline markup: bold, links; the rest escaped.
fn inline(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut bold = false;
    while i < chars.len() {
        let c = chars[i];
        let pair = |a: char| i + 1 < chars.len() && chars[i] == a && chars[i + 1] == a;
        // __bold__ / **bold**, when it closes on this line
        if pair('_') || pair('*') {
            let mark = [c, c];
            let rest: String = chars[i + 2..].iter().collect();
            let closes = rest.contains(&mark.iter().collect::<String>());
            if bold || closes {
                out.push_str("**");
                bold = !bold;
                i += 2;
                continue;
            }
        }
        // [text](url)
        if c == '[' {
            let rest: String = chars[i..].iter().collect();
            if let Some(end) = rest.find("](") {
                let text = &rest[1..end];
                let after = &rest[end + 2..];
                if let Some(close) = after.find(')') {
                    let url = &after[..close];
                    if !text.contains('[') {
                        match target(url) {
                            Some(to) => out.push_str(&link(text, &to)),
                            None => out.push_str(&escape(text)),
                        }
                        i += 1 + text.chars().count() + 2 + url.chars().count() + 1;
                        continue;
                    }
                }
            }
        }
        out.push_str(&escape(&c.to_string()));
        i += 1;
    }
    if bold {
        out.push_str("**");
    }
    out
}

/// A run of text without spoilers in it, as Markdown paragraphs.
fn block(text: &str) -> String {
    let mut paras: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let flush = |lines: &mut Vec<String>, paras: &mut Vec<String>| {
        if !lines.is_empty() {
            paras.push(std::mem::take(lines).join("  \n"));
        }
    };
    for raw in text.split('\n') {
        let l = raw.trim();
        // pictures, videos and centring marks say nothing in a bio
        let l = l.trim_start_matches("~~~").trim_end_matches("~~~").trim();
        if l.is_empty() {
            flush(&mut lines, &mut paras);
            continue;
        }
        let lower = l.to_lowercase();
        if (lower.starts_with("img") || lower.starts_with("youtube(") || lower.starts_with("webm(")) && l.ends_with(')') && !l.contains(' ') {
            continue;
        }
        let (bullet, body) = if let Some(b) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).or_else(|| l.strip_prefix("• ")) {
            (true, b)
        } else {
            (false, l)
        };
        let heading = body.starts_with('#');
        let body = body.trim_start_matches('#').trim();
        let mut md = inline(body);
        if heading && !md.is_empty() {
            md = format!("**{md}**");
        }
        lines.push(if bullet { format!("•\u{a0}{md}") } else { md });
    }
    flush(&mut lines, &mut paras);
    paras.join("\n\n")
}

/// A bio as Markdown, its spoilers shown or kept behind a line you can press.
pub fn bio(text: &str, show_spoilers: bool) -> Bio {
    let text = entities(&text.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n"));
    let text = text.replace("\r", "");
    let mut out = String::new();
    let mut spoilers = false;
    let mut rest = text.as_str();
    loop {
        match rest.find("~!") {
            Some(a) => {
                let (before, after) = rest.split_at(a);
                let after = &after[2..];
                let (inside, next) = match after.find("!~") {
                    Some(b) => (&after[..b], &after[b + 2..]),
                    None => (after, ""),
                };
                spoilers = true;
                push(&mut out, &block(before));
                if show_spoilers {
                    push(&mut out, &block(inside));
                } else {
                    push(&mut out, &link("A part that gives the story away. Press to read it.", "spoilers:"));
                }
                rest = next;
            }
            None => {
                push(&mut out, &block(rest));
                break;
            }
        }
    }
    let empty = out.trim().is_empty();
    Bio { markdown: out, spoilers, empty }
}

fn push(out: &mut String, part: &str) {
    if part.trim().is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(part);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_anilist_pages_stay_in_the_app() {
        assert_eq!(target("https://anilist.co/character/127222").as_deref(), Some("character:127222"));
        assert_eq!(target("https://anilist.co/staff/108639/Maaya-Uchida").as_deref(), Some("person:108639"));
        assert_eq!(target("https://anilist.co/anime/21/").as_deref(), Some("title:21"));
        assert_eq!(target("https://anilist.co/user/Nand0rie").as_deref(), Some("user:Nand0rie"));
        assert_eq!(target("https://anilist.co/manga/30013").as_deref(), Some("https://anilist.co/manga/30013"));
        assert_eq!(target("https://twitter.com/x").as_deref(), Some("https://twitter.com/x"));
        assert_eq!(target("javascript:alert(1)"), None);
        // a look-alike host is the web, not a page of the app
        assert_eq!(target("https://evil.example/anilist.co/character/1").as_deref(), Some("https://evil.example/anilist.co/character/1"));
    }

    #[test]
    fn bold_and_links() {
        let b = bio("__Height:__ 174 cm\n\n[Maaya Uchida](https://anilist.co/staff/108639) is *here*", false);
        assert!(b.markdown.starts_with("**Height:** 174 cm"), "{}", b.markdown);
        assert!(b.markdown.contains("[Maaya Uchida](person:108639)"), "{}", b.markdown);
        assert!(!b.spoilers);
    }

    #[test]
    fn spoilers_are_kept_back_until_asked() {
        let src = "A student.\n~!Sakuta eventually dates [Mai](https://anilist.co/character/127222)!~\n(Source: X)";
        let hidden = bio(src, false);
        assert!(hidden.spoilers);
        assert!(!hidden.markdown.contains("Sakuta eventually"));
        assert!(hidden.markdown.contains("(spoilers:)"));
        let shown = bio(src, true);
        assert!(shown.markdown.contains("Sakuta eventually dates [Mai](character:127222)"), "{}", shown.markdown);
    }

    #[test]
    fn nothing_is_taken_as_markup_by_accident() {
        let b = bio("a <b>tag</b> and `code` and #hash and ![x](y)", false);
        assert!(!b.markdown.contains("<b>"));
        assert!(b.markdown.contains("\\<b\\>"));
        assert!(b.markdown.contains("\\`code\\`"));
        // an unclosed bold mark stays a character
        assert_eq!(bio("5 __ 6", false).markdown, "5 \\_\\_ 6");
    }

    #[test]
    fn pictures_and_empty_bios() {
        assert!(bio("img220(https://x/y.png)", false).empty);
        assert!(bio("", false).empty);
        let b = bio("- one\n- two", false);
        assert_eq!(b.markdown, "•\u{a0}one  \n•\u{a0}two");
    }
}

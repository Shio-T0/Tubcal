//! Descriptions and comments as text you can click: links open (in the browser,
//! or in the player when they're YouTube videos), times like 12:34 seek. They're
//! written as Markdown for Slint's StyledText; nothing from the page is ever
//! taken as markup: every character of it is escaped first.

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '[' | ']' | '(' | ')' | '#' | '<' | '>' | '`' | '~' | '!' | '|' | '&' | '+' | '-' | '.') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn link(text: &str, target: &str) -> String {
    // a target can't break out of (…): spaces and parentheses are encoded
    let t: String = target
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
    format!("[{}]({})", escape(text), t)
}

/// "1:02:03" / "12:34" → seconds.
fn timestamp(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || p.len() > 2 || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    if parts[parts.len() - 1].len() != 2 {
        return None;
    }
    let n: Vec<i64> = parts.iter().map(|p| p.parse().unwrap_or(0)).collect();
    let secs = if n.len() == 3 { n[0] * 3600 + n[1] * 60 + n[2] } else { n[0] * 60 + n[1] };
    if n[n.len() - 1] >= 60 || (n.len() == 3 && n[1] >= 60) { None } else { Some(secs) }
}

/// One line of plain text: links and times made live, the rest escaped.
fn line(text: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        let w = std::mem::take(word);
        if w.starts_with("https://") || w.starts_with("http://") {
            // trailing punctuation isn't part of the address
            let trimmed = w.trim_end_matches(['.', ',', ')', ';', ':', '!', '?', '»', '"', '\'']);
            let rest = &w[trimmed.len()..];
            out.push_str(&link(trimmed, trimmed));
            out.push_str(&escape(rest));
        } else {
            let core = w.trim_matches(|c: char| !c.is_ascii_digit() && c != ':');
            if let Some(t) = timestamp(core) {
                let start = w.find(core).unwrap_or(0);
                out.push_str(&escape(&w[..start]));
                out.push_str(&link(core, &format!("t:{t}")));
                out.push_str(&escape(&w[start + core.len()..]));
            } else {
                out.push_str(&escape(&w));
            }
        }
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut word, &mut out);
            out.push(if c == '\t' { ' ' } else { c });
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Times ("12:34") in Markdown that's already written, made live. What's in a
/// link stays that link.
pub fn times(md: &str) -> String {
    let b = md.as_bytes();
    let mut out = String::with_capacity(md.len());
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'[' => {
                // on to the end of its (target)
                let end = md[i..].find("](").and_then(|n| md[i + n..].find(')').map(|m| i + n + m + 1));
                i = end.unwrap_or(i + 1);
            }
            c if c.is_ascii_digit() => {
                let n = md[i..].bytes().take_while(|c| c.is_ascii_digit() || *c == b':').count();
                let part = &md[i..i + n];
                let joined = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'/' | b'.' | b'-'));
                let core = part.trim_end_matches(':');
                if let Some(t) = timestamp(core).filter(|_| !joined(i.checked_sub(1).and_then(|p| b.get(p))) && !b.get(i + n).is_some_and(u8::is_ascii_alphanumeric)) {
                    out.push_str(&md[from..i]);
                    out.push_str(&link(core, &format!("t:{t}")));
                    from = i + core.len();
                }
                i += n;
            }
            _ => i += 1,
        }
    }
    out.push_str(&md[from..]);
    out
}

/// Keep consecutive lines (such as a timestamp list) together. Separate
/// paragraphs so the player can give each one a little breathing room.
#[cfg(not(phone))]
pub fn paragraphs(text: &str) -> Vec<slint::StyledText> {
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    lines
        .split(|l| l.is_empty())
        .filter(|p| !p.is_empty())
        .map(|p| styled(&p.iter().map(|l| line(l)).collect::<Vec<_>>().join("  \n")))
        .collect()
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e < 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let i = tag.find(&format!("{name}=\""))?;
    let start = i + name.len() + 2;
    let end = tag[start..].find('"')? + start;
    Some(decode_entities(&tag[start..end]))
}

/// What a link in a comment points at: a time in this video, another video, or
/// the web. YouTube's own relative links are made absolute.
fn target(href: &str, video_id: &str) -> Option<String> {
    let abs = if href.starts_with('/') { format!("https://www.youtube.com{href}") } else { href.to_string() };
    if !(abs.starts_with("https://") || abs.starts_with("http://")) {
        return None;
    }
    if let Ok(u) = url::Url::parse(&abs) {
        let host = u.host_str().unwrap_or("");
        if host.ends_with("youtube.com") && u.path() == "/watch" {
            let v = u.query_pairs().find(|(k, _)| k == "v").map(|(_, v)| v.to_string()).unwrap_or_default();
            let t = u.query_pairs().find(|(k, _)| k == "t").map(|(_, v)| v.trim_end_matches('s').to_string());
            if v == video_id {
                if let Some(t) = t.and_then(|t| t.parse::<i64>().ok()) {
                    return Some(format!("t:{t}"));
                }
            }
        }
    }
    Some(abs)
}

/// A comment's HTML (links, line breaks, bold) as Markdown. Tags other than
/// links and breaks are dropped; their text is kept.
pub fn html(html: &str, video_id: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut in_link: Option<String> = None;
    let mut link_text = String::new();
    while !rest.is_empty() {
        if let Some(lt) = rest.find('<') {
            let text = decode_entities(&rest[..lt]);
            if in_link.is_some() {
                link_text.push_str(&text);
            } else {
                out.push_str(&plain_lines(&text));
            }
            let Some(gt) = rest[lt..].find('>') else {
                out.push_str(&escape(&decode_entities(&rest[lt..])));
                break;
            };
            let tag = &rest[lt + 1..lt + gt];
            let lower = tag.to_ascii_lowercase();
            if lower.starts_with("br") {
                out.push_str("  \n");
            } else if lower.starts_with("a ") || lower == "a" {
                in_link = attr(tag, "href").and_then(|h| target(&h, video_id)).or(Some(String::new()));
                link_text.clear();
            } else if lower == "/a" {
                match in_link.take() {
                    Some(t) if !t.is_empty() => out.push_str(&link(link_text.trim(), &t)),
                    _ => out.push_str(&escape(&link_text)),
                }
                link_text.clear();
            }
            rest = &rest[lt + gt + 1..];
        } else {
            out.push_str(&plain_lines(&decode_entities(rest)));
            break;
        }
    }
    if in_link.is_some() {
        out.push_str(&escape(&link_text));
    }
    out
}

fn plain_lines(text: &str) -> String {
    let mut out = String::new();
    for (i, l) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("  \n");
        }
        out.push_str(&line(l));
    }
    out
}

#[cfg(not(phone))]
pub fn styled(md: &str) -> slint::StyledText {
    slint::StyledText::from_markdown(md).unwrap_or_else(|_| slint::StyledText::from_plain_text(md))
}

#[cfg(all(test, not(phone)))]
mod tests {
    use super::*;

    #[test]
    fn description_preserves_paragraphs_and_clickable_chapter_lines() {
        let blocks = paragraphs("  Intro\r\n\r\n  \r\n0:00 Start\r\n1:23 Walk\n\nhttps://example.com");
        assert_eq!(blocks, [
            styled("Intro"),
            styled("[0:00](t:0) Start  \n[1:23](t:83) Walk"),
            styled("[https://example\\.com](https://example.com)"),
        ]);
        assert!(paragraphs("  \n\t\n").is_empty());
    }

    #[test]
    fn times_in_written_notes_are_made_live_once() {
        assert_eq!(times("0:00 Intro, 1:02:03: tea \\(12:34\\)"), "[0:00](t:0) Intro, [1:02:03](t:3723): tea \\([12:34](t:754)\\)");
        for same in ["[12:34](https://a.org/?t=12:34) on", "v1:23", "at 25:71", "10:30am", "2026-12:30", "a 5 b", "é 12", "\\[1:2"] {
            assert_eq!(times(same), same);
        }
    }
}

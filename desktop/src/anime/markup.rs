//! AniList's markup as people write it (`__bold__`, `~!spoilers!~`,
//! `img220(…)`, `youtube(…)`, `~~~centred~~~`…), turned into HTML close to what
//! AniList's own renderer makes of it. The writing boxes show it at once, while
//! AniList's render of the same words is on its way; both then go through
//! `html::post`, so the two look alike and the swap is quiet.

/// A draft as HTML, block by block.
pub fn to_html(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut html = String::new();
    let mut para: Vec<String> = Vec::new();
    let mut list: Option<&'static str> = None;
    let mut center = false;
    let close_para = |html: &mut String, para: &mut Vec<String>| {
        if !para.is_empty() {
            html.push_str(&format!("<p>{}</p>\n", para.join("<br />\n")));
            para.clear();
        }
    };
    let close_list = |html: &mut String, list: &mut Option<&'static str>| {
        if let Some(kind) = list.take() {
            html.push_str(&format!("</{kind}>\n"));
        }
    };
    for raw in text.split('\n') {
        let t = raw.trim();
        if t.is_empty() {
            close_para(&mut html, &mut para);
            close_list(&mut html, &mut list);
            continue;
        }
        // ~~~centred~~~ on one line, or a centred run over several
        if t.len() > 6 && t.starts_with("~~~") && t.ends_with("~~~") {
            close_para(&mut html, &mut para);
            close_list(&mut html, &mut list);
            html.push_str(&format!("<center>{}</center>\n", inline(&t[3..t.len() - 3])));
            continue;
        }
        if let Some(rest) = t.strip_prefix("~~~") {
            close_para(&mut html, &mut para);
            close_list(&mut html, &mut list);
            html.push_str(if center { "</center>\n" } else { "<center>" });
            center = !center;
            if !rest.trim().is_empty() {
                para.push(inline(rest.trim()));
            }
            continue;
        }
        if center && t.ends_with("~~~") {
            para.push(inline(t.trim_end_matches('~').trim()));
            close_para(&mut html, &mut para);
            html.push_str("</center>\n");
            center = false;
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            close_para(&mut html, &mut para);
            close_list(&mut html, &mut list);
            html.push_str(&format!("<h{hashes}>{}</h{hashes}>\n", inline(t[hashes..].trim())));
            continue;
        }
        if t.len() >= 3 && ["-", "*", "_"].iter().any(|m| t.chars().all(|c| c.to_string() == *m)) {
            close_para(&mut html, &mut para);
            close_list(&mut html, &mut list);
            html.push_str("<hr />\n");
            continue;
        }
        if let Some(q) = t.strip_prefix('>') {
            close_para(&mut html, &mut para);
            close_list(&mut html, &mut list);
            html.push_str(&format!("<blockquote><p>{}</p></blockquote>\n", inline(q.trim())));
            continue;
        }
        if let Some((kind, rest)) = list_item(t) {
            close_para(&mut html, &mut para);
            if list != Some(kind) {
                close_list(&mut html, &mut list);
                html.push_str(&format!("<{kind}>\n"));
                list = Some(kind);
            }
            html.push_str(&format!("<li>{}</li>\n", inline(rest)));
            continue;
        }
        close_list(&mut html, &mut list);
        para.push(inline(t));
    }
    close_para(&mut html, &mut para);
    close_list(&mut html, &mut list);
    if center {
        html.push_str("</center>");
    }
    html
}

pub(super) fn list_item(t: &str) -> Option<(&'static str, &str)> {
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")) {
        return Some(("ul", rest));
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 4 {
        if let Some(rest) = t[digits..].strip_prefix(". ") {
            return Some(("ol", rest));
        }
    }
    None
}

fn word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}

fn space(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace())
}

/// One line's inline markup as HTML tags; whatever isn't markup stays as typed
/// (AniList takes a little HTML too).
pub(super) fn inline(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let at = |i: usize| c.get(i).copied();
    let rest = |i: usize| c[i..].iter().collect::<String>();
    // where a closing mark is, after `from`
    let find = |from: usize, mark: &str| rest(from).find(mark).map(|b| from + rest(from)[..b].chars().count());
    let mut out = String::new();
    let (mut bold, mut italic, mut strike, mut spoiler) = (None::<char>, None::<char>, false, false);
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let two = (ch, at(i + 1).unwrap_or('\0'));
        // `code`
        if ch == '`' {
            if let Some(end) = find(i + 1, "`") {
                let inside: String = rest(i + 1).chars().take(end - i - 1).collect();
                // as typed: a tag inside code is words, not a tag
                let inside = inside.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                out.push_str(&format!("<code>{inside}</code>"));
                i = end + 1;
                continue;
            }
        }
        // ~!spoiler!~
        if two == ('~', '!') && !spoiler && find(i + 2, "!~").is_some() {
            out.push_str("<span class='markdown_spoiler'><span>");
            spoiler = true;
            i += 2;
            continue;
        }
        if two == ('!', '~') && spoiler {
            out.push_str("</span></span>");
            spoiler = false;
            i += 2;
            continue;
        }
        // ~~strike~~
        if two == ('~', '~') && (strike || find(i + 2, "~~").is_some()) {
            out.push_str(if strike { "</del>" } else { "<del>" });
            strike = !strike;
            i += 2;
            continue;
        }
        // __bold__ / **bold**
        if (two == ('_', '_') || two == ('*', '*')) && (bold == Some(ch) || bold.is_none() && find(i + 2, &format!("{ch}{ch}")).is_some()) {
            let closing = bold == Some(ch);
            if closing || !space(at(i + 2)) {
                out.push_str(if closing { "</strong>" } else { "<strong>" });
                bold = if closing { None } else { Some(ch) };
                i += 2;
                continue;
            }
        }
        // _italics_ / *italics*; a `_` closes only before a space or a mark,
        // so snake_case stays as it is (AniList's own rule, checked against it)
        if ch == '_' || ch == '*' {
            let closes_at = |j: usize| {
                c[j] == ch
                    && j > 0
                    && !space(at(j - 1))
                    && at(j - 1) != Some(ch)
                    && at(j + 1) != Some(ch)
                    && (ch == '*' || !word(at(j + 1)))
            };
            if italic == Some(ch) && closes_at(i) {
                out.push_str("</em>");
                italic = None;
                i += 1;
                continue;
            }
            let prev = if i == 0 { None } else { at(i - 1) };
            let opens = italic.is_none()
                && prev != Some(ch)
                && at(i + 1) != Some(ch)
                && !space(at(i + 1))
                && (i + 1..c.len()).any(closes_at);
            if opens {
                out.push_str("<em>");
                italic = Some(ch);
                i += 1;
                continue;
            }
        }
        // [text](address)
        if ch == '[' {
            if let (Some(mid), r) = (find(i + 1, "]("), rest(i)) {
                if let Some(close) = find(mid + 2, ")") {
                    let label: String = c[i + 1..mid].iter().collect();
                    let url: String = c[mid + 2..close].iter().collect();
                    if !label.contains('[') && !r.is_empty() {
                        out.push_str(&format!("<a href=\"{}\">{}</a>", url.trim(), inline(&label)));
                        i = close + 1;
                        continue;
                    }
                }
            }
        }
        // img220(…), youtube(…), webm(…)
        if let Some((tag, end)) = media(&c, i) {
            out.push_str(&tag);
            i = end;
            continue;
        }
        // a bare address
        if (ch == 'h') && (rest(i).starts_with("https://") || rest(i).starts_with("http://")) {
            let prev = if i == 0 { None } else { at(i - 1) };
            if !matches!(prev, Some('"' | '\'' | '=')) {
                let mut end = i;
                while end < c.len() && !c[end].is_whitespace() && c[end] != '<' {
                    end += 1;
                }
                while end > i && matches!(c[end - 1], '.' | ',' | ';' | ':' | '!' | '?' | ')') {
                    end -= 1;
                }
                let url: String = c[i..end].iter().collect();
                out.push_str(&format!("<a href=\"{url}\">{url}</a>"));
                i = end;
                continue;
            }
        }
        // @someone
        if ch == '@' && (i == 0 || space(at(i - 1))) {
            let name: String = c[i + 1..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
            if !name.is_empty() {
                out.push_str(&format!("<a href='https://anilist.co/user/{name}'>@{name}</a>"));
                i += 1 + name.chars().count();
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    // nothing left open past the line
    if italic.is_some() {
        out.push_str("</em>");
    }
    if bold.is_some() {
        out.push_str("</strong>");
    }
    if strike {
        out.push_str("</del>");
    }
    if spoiler {
        out.push_str("</span></span>");
    }
    out
}

/// A picture or a video at `i`: its tag, and where the markup ends.
fn media(c: &[char], i: usize) -> Option<(String, usize)> {
    let rest: String = c[i..].iter().collect::<String>();
    let lower = rest.to_lowercase();
    let (kind, after) = if let Some(r) = lower.strip_prefix("img") {
        let size: String = r.chars().take_while(|c| c.is_ascii_digit() || *c == '%').collect();
        ("img:".to_string() + &size, 3 + size.len())
    } else if lower.starts_with("youtube") {
        ("youtube".to_string(), 7)
    } else if lower.starts_with("webm") {
        ("webm".to_string(), 4)
    } else {
        return None;
    };
    if i > 0 && c[i - 1].is_alphanumeric() {
        return None;
    }
    let tail = &rest[after..];
    let inside = tail.strip_prefix('(')?;
    let close = inside.find(')')?;
    let arg = inside[..close].trim();
    if arg.is_empty() || arg.contains(char::is_whitespace) {
        return None;
    }
    let end = i + rest[..after + 1 + close + 1].chars().count();
    let tag = match kind.as_str() {
        "youtube" => format!("<div class='youtube' id='{arg}'></div>"),
        "webm" => format!("<video muted loop autoplay controls><source src='{arg}'></video>"),
        k => {
            let width = k.trim_start_matches("img:");
            format!("<img width='{width}' src='{arg}'>")
        }
    };
    Some((tag, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anime::html;

    /// What AniList's own renderer gave for the same draft (2026-12-12).
    const ANILIST: &str = "<p><strong>bold</strong> <em>it</em> <del>strike</del> <strong>b2</strong> <em>i2</em> snake_case_word<br />\nline2</p>\n<h1>Head</h1>\n<h3>Small head</h3>\n<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n<ol>\n<li>one</li>\n<li>two</li>\n</ol>\n<p>before <span class='markdown_spoiler'><span>spoil <strong>x</strong></span></span> after</p>\n<center>centered</center>\n<img width='220' src='https://x.test/a.jpg'>\n<img width='' src='https://x.test/b.png'>\n<div class='youtube' id='dQw4w9WgXcQ'></div>\n<div class='youtube' id='https://www.youtube.com/watch?v=abc123'></div>\n<video muted loop autoplay controls><source src='https://x.test/c.webm'>Your browser does not support the video tag.</video>\n<p><a href=\"https://anilist.co/anime/1\">link</a><br />\n<a href=\"https://example.com/page\">https://example.com/page</a><br />\n<a target='_blank' href='https://anilist.co/user/Nand0rie'>@Nand0rie</a> hi</p>\n<blockquote>\n<p>quote line</p>\n</blockquote>\n<p><code>code</code> and <b>html bold</b></p>\n<hr />\n<p>end</p>";

    const DRAFT: &str = "__bold__ _it_ ~~strike~~ **b2** *i2* snake_case_word\nline2\n\n# Head\n### Small head\n- a\n- b\n\n1. one\n2. two\n\nbefore ~!spoil **x**!~ after\n\n~~~centered~~~\n\nimg220(https://x.test/a.jpg)\nimg(https://x.test/b.png)\n\nyoutube(dQw4w9WgXcQ)\nyoutube(https://www.youtube.com/watch?v=abc123)\nwebm(https://x.test/c.webm)\n\n[link](https://anilist.co/anime/1)\nhttps://example.com/page\n@Nand0rie hi\n\n> quote line\n\n`code` and <b>html bold</b>\n\n---\n\nend";

    #[test]
    fn reads_like_anilist_would_show_it() {
        for spoilers in [false, true] {
            let ours = html::post(&to_html(DRAFT), spoilers, 0);
            let theirs = html::post(ANILIST, spoilers, 0);
            assert_eq!(ours.markdown, theirs.markdown);
            assert_eq!(ours.pictures, theirs.pictures);
        }
    }

    /// Odd corners, each beside what AniList's renderer gave for it.
    #[test]
    fn the_odd_corners_too() {
        let cases = [
            ("a_b_c and 2*3*4 a*", "<p>a_b_c and 2<em>3</em>4 a*</p>"),
            ("__half", "<p>__half</p>"),
            ("~!secret", "<p>~!secret</p>"),
            ("mail me @ home, or @x", "<p>mail me @ home, or <a target='_blank' href='https://anilist.co/user/x'>@x</a></p>"),
            ("see (https://example.com).", "<p>see (<a href=\"https://example.com\">https://example.com</a>).</p>"),
            ("*a* _b_ x_y_ (_c_) **d**e", "<p><em>a</em> <em>b</em> x<em>y</em> (<em>c</em>) <strong>d</strong>e</p>"),
        ];
        for (draft, anilist) in cases {
            assert_eq!(html::post(&to_html(draft), false, 0).markdown, html::post(anilist, false, 0).markdown, "{draft}");
        }
    }

}

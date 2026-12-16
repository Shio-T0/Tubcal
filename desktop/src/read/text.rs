//! A chapter's HTML as the reader's blocks.
//!
//! English sites (Royal Road, AO3) go through the News room's walker, which
//! keeps bold, italics and links and escapes everything else, after what a
//! site hides from view is taken out. Japanese sites (Syosetu, Kakuyomu)
//! write a line per paragraph and leave blank lines for pacing; they're read
//! line by line, blank lines kept.
//!
//! Ruby (furigana: the small reading over a word) can't be drawn above the
//! line, so it's kept in two private characters around the reading and
//! shown after the word, in brackets, or left out, as you choose (`ruby`).

use super::model::Block;
use crate::news::blocks::{self, Block as NewsBlock};
use dom_query::{Document, NodeRef, Selection};

pub const RUBY_OPEN: char = '\u{E000}';
pub const RUBY_CLOSE: char = '\u{E001}';

/// Readings shown after their word in brackets, or left out.
pub fn ruby(s: &str, show: bool) -> String {
    if !s.contains(RUBY_OPEN) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for c in s.chars() {
        match c {
            RUBY_OPEN => {
                inside = true;
                if show {
                    out.push('（');
                }
            }
            RUBY_CLOSE => {
                inside = false;
                if show {
                    out.push('）');
                }
            }
            _ if inside && !show => {}
            c => out.push(c),
        }
    }
    out
}

/// Ruby written into the text: `<ruby>漢字<rt>かんじ</rt></ruby>` becomes
/// 漢字 + the reading between the private marks. `<rp>` (the brackets meant
/// for browsers without ruby) goes.
fn flatten_ruby(sel: &Selection) {
    for rp in sel.select("rp").nodes() {
        rp.remove_from_parent();
    }
    for rt in sel.select("rt").nodes() {
        let reading = rt.text().trim().to_string();
        if reading.is_empty() {
            rt.remove_from_parent();
        } else {
            // the walkers read an <rt> as words in the line, like a <span>
            rt.set_text(format!("{RUBY_OPEN}{reading}{RUBY_CLOSE}"));
        }
    }
}


/// Royal Road hides a line in each chapter (a class its stylesheet sets to
/// `display: none`), saying the chapter was copied, for sites that copy it.
/// It isn't meant to be read here: what the page hides goes.
pub fn hidden_classes(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    for style in doc.select("style").nodes() {
        let css = style.text().to_string();
        let mut rest = css.as_str();
        while let Some(open) = rest.find('{') {
            let selector = rest[..open].trim();
            let Some(close) = rest[open..].find('}') else { break };
            let body = rest[open + 1..open + close].replace(' ', "").to_lowercase();
            if body.contains("display:none") {
                for part in selector.split(',') {
                    let part = part.trim();
                    if let Some(name) = part.strip_prefix('.') {
                        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                            out.push(name.to_string());
                        }
                    }
                }
            }
            rest = &rest[open + close + 1..];
        }
    }
    out
}

fn from_news(b: NewsBlock) -> Option<Block> {
    Some(match b {
        NewsBlock::Text { md, plain } => Block::P { md, plain },
        NewsBlock::Quote { md, plain } => Block::P { md, plain },
        NewsBlock::Head { text, .. } => Block::Head { text },
        NewsBlock::Code { text } => Block::P { md: String::new(), plain: text },
        NewsBlock::Picture { url, .. } => Block::Picture { url },
        NewsBlock::Video { .. } => return None,
        NewsBlock::Rule => Block::Rule,
    })
}

/// An English chapter: the walker's blocks, ruby flattened, hidden lines out.
pub fn english(node: &NodeRef, base: &str, hide: &[String]) -> Vec<Block> {
    let sel = Selection::from(node.clone());
    for class in hide {
        for n in sel.select(&format!(".{class}")).nodes() {
            n.remove_from_parent();
        }
    }
    for n in sel.select("script, style, iframe, .ads, .ad, [id^='Chapter_']").nodes() {
        n.remove_from_parent();
    }
    flatten_ruby(&sel);
    blocks::from_node(node, base).into_iter().filter_map(from_news).collect()
}

/// An author's note: one block of plain words and Markdown.
pub fn note(node: &NodeRef, base: &str) -> Option<Block> {
    let parts = blocks::from_node(node, base);
    let md: Vec<String> = parts.iter().filter_map(|b| match b {
        NewsBlock::Text { md, .. } | NewsBlock::Quote { md, .. } => Some(md.clone()),
        _ => None,
    }).collect();
    let plain: Vec<String> = parts.iter().filter_map(|b| match b {
        NewsBlock::Text { plain, .. } | NewsBlock::Quote { plain, .. } => Some(plain.clone()),
        _ => None,
    }).collect();
    (!plain.is_empty()).then(|| Block::Note { md: md.join("\n\n"), plain: plain.join("\n") })
}

/// A Japanese chapter: a paragraph per `<p>` (its `<br>`s kept as line
/// breaks), a blank line as a gap (two at most in a row), pictures as
/// pictures.
pub fn japanese(node: &NodeRef, base: &str) -> Vec<Block> {
    let sel = Selection::from(node.clone());
    flatten_ruby(&sel);
    let mut out = Vec::new();
    let mut gaps = 0;
    let mut lines = Vec::new();
    collect_lines(node, &mut lines);
    for line in lines {
        match line {
            Line::Text(t) => {
                let t = t.trim_end().to_string();
                if t.trim().is_empty() {
                    gaps += 1;
                    if gaps <= 2 && !out.is_empty() {
                        out.push(Block::Gap);
                    }
                } else {
                    gaps = 0;
                    out.push(Block::P { md: String::new(), plain: t });
                }
            }
            Line::Picture(src) => {
                if let Some(url) = crate::news::feeds::absolute(&src, base) {
                    gaps = 0;
                    out.push(Block::Picture { url });
                }
            }
        }
    }
    while matches!(out.last(), Some(Block::Gap)) {
        out.pop();
    }
    out
}

enum Line {
    Text(String),
    Picture(String),
}

fn collect_lines(node: &NodeRef, out: &mut Vec<Line>) {
    for child in node.children() {
        if !child.is_element() {
            if child.is_text() {
                let t = child.text().to_string();
                if !t.trim().is_empty() {
                    out.push(Line::Text(t));
                }
            }
            continue;
        }
        let name = child.node_name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
        match name.as_str() {
            "p" => {
                if let Some(img) = Selection::from(child.clone()).select("img").nodes().first() {
                    if let Some(src) = img.attr("src").or_else(|| img.attr("data-src")) {
                        out.push(Line::Picture(src.to_string()));
                    }
                }
                out.push(Line::Text(line_text(&child)));
            }
            "div" | "section" => collect_lines(&child, out),
            "img" => {
                if let Some(src) = child.attr("src") {
                    out.push(Line::Picture(src.to_string()));
                }
            }
            "br" => out.push(Line::Text(String::new())),
            "script" | "style" => {}
            _ => {
                let t = line_text(&child);
                if !t.trim().is_empty() {
                    out.push(Line::Text(t));
                }
            }
        }
    }
}

/// A line's words, `<br>` as a line break.
fn line_text(node: &NodeRef) -> String {
    let mut out = String::new();
    fn walk(n: &NodeRef, out: &mut String) {
        for c in n.children() {
            if c.is_text() {
                out.push_str(&c.text());
            } else if c.is_element() {
                match c.node_name().map(|x| x.to_ascii_lowercase()).as_deref() {
                    Some("br") => out.push('\n'),
                    Some("script") | Some("style") | Some("img") => {}
                    _ => walk(&c, out),
                }
            }
        }
    }
    walk(node, &mut out);
    out.replace('\u{a0}', " ").trim_end_matches('\n').to_string()
}

/// A page with the room's two private marks taken out, before its ruby is
/// read: only the room writes them.
pub fn clean_page(html: &str) -> String {
    html.chars().filter(|c| *c != RUBY_OPEN && *c != RUBY_CLOSE).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_in_brackets_or_left_out() {
        let html = clean_page("<div id='t'><p>「<ruby><rb>魔王</rb><rp>（</rp><rt>まおう</rt><rp>）</rp></ruby>を倒した」</p><p><br /></p><p><br /></p><p><br /></p><p>　次の行</p></div>");
        let doc = Document::from(html);
        let n = doc.select("#t").nodes().first().cloned().unwrap();
        let b = japanese(&n, "https://ncode.syosetu.com/n1/1/");
        assert_eq!(b.len(), 4, "{b:?}");
        let Block::P { plain, .. } = &b[0] else { panic!() };
        assert_eq!(ruby(plain, true), "「魔王（まおう）を倒した」");
        assert_eq!(ruby(plain, false), "「魔王を倒した」");
        assert!(matches!(b[1], Block::Gap) && matches!(b[2], Block::Gap));
        let Block::P { plain, .. } = &b[3] else { panic!() };
        assert_eq!(plain, "　次の行");
    }

    #[test]
    fn what_a_page_hides_goes() {
        let html = r#"<html><head><style>
            .cjgyNDVl{
                display: none;
                speak: never;
            }
            .shown { color: red }
        </style></head><body><div id="c"><p>One.</p><span class="cjgyNDVl"><br>Copied without the author's permission.<br></span><p>Two.</p></div></body></html>"#;
        let doc = Document::from(html);
        let hide = hidden_classes(&doc);
        assert_eq!(hide, vec!["cjgyNDVl".to_string()]);
        let n = doc.select("#c").nodes().first().cloned().unwrap();
        let b = english(&n, "https://www.royalroad.com/", &hide);
        let words: Vec<String> = b.iter().filter_map(|x| if let Block::P { plain, .. } = x { Some(plain.clone()) } else { None }).collect();
        assert_eq!(words, vec!["One.".to_string(), "Two.".to_string()]);
    }

    #[test]
    fn a_page_cant_write_the_rooms_marks() {
        assert_eq!(clean_page("a\u{E000}b\u{E001}c"), "abc");
    }
}

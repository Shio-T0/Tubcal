//! An article's HTML as the reader lays it out: a list of blocks (paragraphs,
//! headings, quotes, lists, code, pictures, videos, rules). The text of each
//! block is the Markdown Slint draws, with every character from the page
//! escaped first, so nothing in an article is ever taken as markup: only the
//! bold, italics, links and lists this file writes itself.

// `phone`: the Android app has the same blocks and draws them itself (android/native/core)
#[cfg(not(phone))]
use crate::images::{self, Size};
#[cfg(not(phone))]
use crate::{NewsBlock, store::ss};
use dom_query::{NodeRef, Selection};

/// A CSS query under a node.
fn sel<'a>(n: &NodeRef<'a>, css: &str) -> Selection<'a> {
    Selection::from(n.clone()).select(css)
}
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "k")]
pub enum Block {
    /// A paragraph or a list: Markdown, and the same words plain (drawn if
    /// the Markdown can't be).
    Text { md: String, plain: String },
    Head { level: u8, text: String },
    Quote { md: String, plain: String },
    Code { text: String },
    Picture { url: String, caption: String },
    /// A YouTube video, by id: it plays in the app.
    Video { id: String },
    Rule,
}

impl Block {
    pub fn words(&self) -> usize {
        match self {
            Block::Text { plain, .. } | Block::Quote { plain, .. } => plain.split_whitespace().count(),
            Block::Head { text, .. } => text.split_whitespace().count(),
            Block::Code { text } => text.split_whitespace().count() / 2,
            _ => 0,
        }
    }
}

/// Markdown's own characters, escaped. `=` too: a line of them would make the
/// line above it a heading, which the reader doesn't draw.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '[' | ']' | '(' | ')' | '#' | '<' | '>' | '`' | '~' | '!' | '|' | '&' | '+' | '-' | '.' | '=' | '{' | '}' | ':' | '"' | '\'') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub fn link_target(url: &str) -> String {
    url.chars()
        .map(|c| match c {
            ' ' => "%20".to_string(),
            '(' => "%28".to_string(),
            ')' => "%29".to_string(),
            '<' => "%3C".to_string(),
            '>' => "%3E".to_string(),
            '\\' => "%5C".to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace())
}

#[derive(Clone, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: Option<String>,
}

#[derive(Default)]
struct Span {
    text: String,
    style: Style,
    brk: bool,
}

/// The words of one paragraph as they come in, with their styles.
#[derive(Default)]
struct Line {
    spans: Vec<Span>,
}

impl Line {
    fn push(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
        }
        // white space runs together across tags, as a browser does
        let mut t = String::with_capacity(text.len());
        let ends_space = self.spans.last().is_none_or(|s| s.brk || s.text.ends_with(' '));
        let mut last_space = ends_space;
        for c in text.chars() {
            if c.is_whitespace() {
                if !last_space {
                    t.push(' ');
                }
                last_space = true;
            } else {
                t.push(c);
                last_space = false;
            }
        }
        if t.is_empty() {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if !last.brk && last.style == *style => last.text.push_str(&t),
            _ => self.spans.push(Span { text: t, style: style.clone(), brk: false }),
        }
    }

    fn brk(&mut self) {
        if let Some(last) = self.spans.last_mut() {
            let trimmed = last.text.trim_end().len();
            last.text.truncate(trimmed);
        }
        if self.spans.last().is_some_and(|s| !s.brk) {
            self.spans.push(Span { brk: true, ..Default::default() });
        }
    }

    fn plain(&self) -> String {
        let mut out = String::new();
        for s in &self.spans {
            if s.brk {
                out.push('\n');
            } else {
                out.push_str(&s.text);
            }
        }
        out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
    }

    fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.brk || s.text.trim().is_empty())
    }

    /// The Markdown. A style is only written where Markdown would read it as
    /// one (its markers against letters on the inside, and not glued to the
    /// next marker); otherwise its words go in plain.
    fn markdown(&self) -> String {
        let mut out = String::new();
        let n = self.spans.len();
        let mut i = 0;
        while i < n {
            let s = &self.spans[i];
            if s.brk {
                while out.ends_with(' ') {
                    out.pop();
                }
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                i += 1;
                continue;
            }
            // a link takes every span that shares its target
            if let Some(target) = &s.style.link {
                let mut j = i;
                let mut words = String::new();
                while j < n && !self.spans[j].brk && self.spans[j].style.link.as_ref() == Some(target) {
                    words.push_str(&self.spans[j].text);
                    j += 1;
                }
                let lead = words.len() - words.trim_start().len();
                let trail = words.len() - words.trim_end().len();
                let inner = words.trim();
                if lead > 0 && !out.is_empty() && !out.ends_with('\n') && !out.ends_with(' ') {
                    out.push(' ');
                }
                // a link around nothing (a picture that was taken out) leaves nothing
                if !inner.is_empty() {
                    out.push_str(&format!("[{}]({})", esc(inner), link_target(target)));
                }
                if trail > 0 {
                    out.push(' ');
                }
                i = j;
                continue;
            }
            let text = if out.is_empty() || out.ends_with('\n') { s.text.trim_start() } else { s.text.as_str() };
            let lead = &text[..text.len() - text.trim_start().len()];
            let trail = &text[text.trim_end().len()..];
            let inner = text.trim();
            if inner.is_empty() {
                if !out.ends_with(' ') && !out.ends_with('\n') && !out.is_empty() {
                    out.push(' ');
                }
                i += 1;
                continue;
            }
            out.push_str(lead);
            if s.style.code && !inner.contains('`') {
                out.push('`');
                out.push_str(inner);
                out.push('`');
            } else {
                let mark = match (s.style.bold, s.style.italic, s.style.strike) {
                    (_, _, true) => "~~",
                    (true, true, _) => "***",
                    (true, false, _) => "**",
                    (false, true, _) => "*",
                    _ => "",
                };
                let before = out.chars().last();
                let after = trail.chars().next().or_else(|| {
                    self.spans.get(i + 1).filter(|x| !x.brk).and_then(|x| x.text.chars().next())
                });
                let first = inner.chars().next().unwrap_or(' ');
                let last = inner.chars().last().unwrap_or(' ');
                let opens = before.is_none_or(|b| b.is_whitespace() || is_punct(b) && b != '*' && b != '~') || !is_punct(first);
                let closes = after.is_none_or(|a| a.is_whitespace() || is_punct(a)) || !is_punct(last);
                let glued = before.is_some_and(|b| b == '*' || b == '~');
                if !mark.is_empty() && opens && closes && !glued {
                    out.push_str(mark);
                    out.push_str(&esc(inner));
                    out.push_str(mark);
                } else {
                    out.push_str(&esc(inner));
                }
            }
            out.push_str(trail);
            i += 1;
        }
        out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
    }
}

struct Walk {
    base: String,
    blocks: Vec<Block>,
    line: Line,
    /// Inside a quote: paragraphs go to it.
    quote: Option<Vec<(String, String)>>,
    words: usize,
    /// A mail's HTML, not a page's (see `from_mail`).
    mail: Option<std::rc::Rc<MailOpts>>,
    /// Where the earlier mail quoted under a reply starts.
    fold_at: Option<usize>,
}

/// How a mail's HTML is read: pictures sent inside it (`cid:`) by the
/// address the app draws them from.
#[derive(Default)]
pub struct MailOpts {
    pub cids: std::collections::HashMap<String, String>,
}

/// A mail's own words hide some things from view (a preview line for the
/// inbox, Outlook-only parts): they stay hidden.
fn hidden_in_mail(node: &NodeRef) -> bool {
    let Some(style) = node.attr("style") else { return node.has_attr("hidden") };
    let s: String = style.to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    s.contains("display:none") || s.contains("mso-hide:all") || s.contains("visibility:hidden") || (s.contains("max-height:0") && s.contains("overflow:hidden"))
}

/// Where a reply's mailer put the mail it answers: Gmail, Apple Mail and
/// Thunderbird (`blockquote type=cite`), Outlook, Yahoo.
fn starts_earlier_mail(node: &NodeRef, name: &str) -> bool {
    let class = node.attr("class").map(|c| c.to_ascii_lowercase()).unwrap_or_default();
    let id = node.attr("id").map(|c| c.to_ascii_lowercase()).unwrap_or_default();
    class.split_whitespace().any(|c| c == "gmail_quote" || c == "yahoo_quoted" || c == "moz-cite-prefix" || c == "protonmail_quote")
        || id == "divrplyfwdmsg"
        || id == "appendonsend"
        || (name == "blockquote" && node.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("cite")) && nothing_after(node))
}

/// No words after a node (in its parent, or the parent's): a quote someone
/// answered between the lines isn't folded away.
fn nothing_after(node: &NodeRef) -> bool {
    let quiet = |n: &NodeRef| {
        let mut next = n.next_sibling();
        while let Some(x) = next {
            if !x.text().trim().is_empty() {
                return false;
            }
            next = x.next_sibling();
        }
        true
    };
    quiet(node) && node.parent().is_none_or(|p| quiet(&p))
}

/// A picture in a mail: one sent inside it, or one on the web (which the
/// reader shows only when you let it).
fn mail_picture(img: &NodeRef, opts: &MailOpts) -> Option<String> {
    let small = |a: &str| img.attr(a).and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok()).is_some_and(|n| n < 40);
    if small("width") || small("height") || hidden_in_mail(img) {
        return None;
    }
    let src = img.attr("src")?.trim().to_string();
    if let Some(cid) = src.strip_prefix("cid:").or_else(|| src.strip_prefix("CID:")) {
        let cid = cid.trim().trim_matches(['<', '>']);
        return opts.cids.get(cid).cloned();
    }
    let u = url::Url::parse(&src).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

fn mail_link(href: &str) -> Option<String> {
    let u = url::Url::parse(href.trim()).ok()?;
    matches!(u.scheme(), "http" | "https" | "mailto").then(|| u.to_string())
}

const MAX_BLOCKS: usize = 900;
const MAX_DEPTH: usize = 80;

/// The address of a picture: its `src`, or the lazy-loading attributes and
/// the widest of a `srcset`.
fn picture_of(img: &NodeRef, base: &str) -> Option<String> {
    let small = |a: &str| img.attr(a).and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok()).is_some_and(|n| n < 80);
    if small("width") || small("height") {
        return None;
    }
    let mut cands: Vec<String> = Vec::new();
    for a in ["data-src", "data-original", "data-lazy-src", "src"] {
        if let Some(v) = img.attr(a) {
            cands.push(v.to_string());
        }
    }
    for a in ["srcset", "data-srcset"] {
        if let Some(set) = img.attr(a) {
            // "a.jpg 480w, b.jpg 1080w": the widest
            let best = set
                .split(',')
                .filter_map(|part| {
                    let mut it = part.split_whitespace();
                    let u = it.next()?;
                    let w = it.next().and_then(|w| w.trim_end_matches(['w', 'x']).parse::<f32>().ok()).unwrap_or(1.0);
                    Some((u.to_string(), w))
                })
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((u, _)) = best {
                cands.insert(0, u);
            }
        }
    }
    for c in cands {
        let lower = c.to_ascii_lowercase();
        if lower.starts_with("data:") || lower.ends_with(".svg") || lower.contains(".svg?") || lower.contains("pixel") || lower.contains("spacer") {
            continue;
        }
        if let Some(u) = absolute(&c, base) {
            return Some(u);
        }
    }
    None
}

/// A YouTube video's id in an embed's address.
pub fn youtube_id(src: &str) -> Option<String> {
    let u = url::Url::parse(src).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").to_string();
    let id = match host.as_str() {
        "youtube.com" | "youtube-nocookie.com" | "m.youtube.com" => {
            let p = u.path();
            if let Some(rest) = p.strip_prefix("/embed/").or_else(|| p.strip_prefix("/shorts/")) {
                rest.split('/').next().unwrap_or("").to_string()
            } else if p == "/watch" {
                u.query_pairs().find(|(k, _)| k == "v").map(|(_, v)| v.to_string()).unwrap_or_default()
            } else {
                String::new()
            }
        }
        "youtu.be" => u.path().trim_start_matches('/').split('/').next().unwrap_or("").to_string(),
        _ => String::new(),
    };
    (id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(id)
}

impl Walk {
    fn flush(&mut self) {
        if self.line.is_empty() {
            self.line = Line::default();
            return;
        }
        let md = self.line.markdown();
        let plain = self.line.plain();
        self.line = Line::default();
        if plain.is_empty() {
            return;
        }
        self.words += plain.split_whitespace().count();
        match &mut self.quote {
            Some(q) => q.push((md, plain)),
            None => self.blocks.push(Block::Text { md, plain }),
        }
    }

    fn add(&mut self, b: Block) {
        self.flush();
        if self.blocks.len() < MAX_BLOCKS {
            self.blocks.push(b);
        }
    }

    fn picture(&mut self, node: &NodeRef, caption: String) {
        let img = if node.node_name().as_deref() == Some("img") { Some(node.clone()) } else { sel(&node, "img").nodes().first().cloned() };
        let Some(img) = img else { return };
        let found = match &self.mail {
            Some(opts) => mail_picture(&img, opts),
            None => picture_of(&img, &self.base),
        };
        if let Some(url) = found {
            if !self.blocks.iter().any(|b| matches!(b, Block::Picture { url: u, .. } if *u == url)) {
                self.add(Block::Picture { url, caption });
            }
        }
    }

    fn inline(&mut self, node: &NodeRef, style: &Style, depth: usize) {
        for child in node.children() {
            if child.is_text() {
                self.line.push(&child.text(), style);
                continue;
            }
            if !child.is_element() {
                continue;
            }
            self.element(&child, style, depth + 1);
        }
    }

    fn element(&mut self, node: &NodeRef, style: &Style, depth: usize) {
        if depth > MAX_DEPTH || self.blocks.len() >= MAX_BLOCKS {
            return;
        }
        let name = node.node_name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
        if self.mail.is_some() {
            if hidden_in_mail(node) {
                return;
            }
            if self.fold_at.is_none() && self.quote.is_none() && starts_earlier_mail(node, &name) {
                self.flush();
                self.fold_at = Some(self.blocks.len());
            }
            // a mail's tables are mostly its layout: their cells are blocks
            if matches!(name.as_str(), "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" | "caption") {
                self.flush();
                self.inline_blocks(node, style, depth);
                self.flush();
                return;
            }
            if name == "table" && !sel(&node, "th").exists() || name == "table" && sel(&node, "table").exists() {
                self.flush();
                self.inline_blocks(node, style, depth);
                self.flush();
                return;
            }
        }
        match name.as_str() {
            "script" | "style" | "noscript" | "template" | "svg" | "math" | "form" | "button" | "input" | "select" | "textarea" | "nav" | "canvas" | "audio" | "video" | "object" | "embed" | "head" | "title" | "meta" | "link" => {}
            "br" => self.line.brk(),
            "b" | "strong" => self.inline(node, &Style { bold: true, ..style.clone() }, depth),
            "i" | "em" | "cite" | "dfn" | "var" => self.inline(node, &Style { italic: true, ..style.clone() }, depth),
            "s" | "del" | "strike" => self.inline(node, &Style { strike: true, ..style.clone() }, depth),
            "code" | "kbd" | "samp" | "tt" => self.line.push(&node.text(), &Style { code: true, ..style.clone() }),
            "a" => {
                let target = match &self.mail {
                    Some(_) => node.attr("href").and_then(|h| mail_link(&h)),
                    None => node.attr("href").and_then(|h| absolute(&h, &self.base)),
                };
                let mut st = style.clone();
                if target.is_some() && style.link.is_none() {
                    st.link = target;
                }
                // a picture inside a link is a picture
                if sel(&node, "img").exists() && node.text().trim().is_empty() {
                    self.picture(node, String::new());
                    return;
                }
                self.inline(node, &st, depth);
            }
            "img" => self.picture(node, String::new()),
            "picture" => self.picture(node, String::new()),
            "figure" => {
                let caption = sel(&node, "figcaption").nodes().first().map(|c| squash(&c.text())).unwrap_or_default();
                if let Some(iframe) = sel(&node, "iframe").nodes().first() {
                    self.element(iframe, style, depth + 1);
                }
                let has_img = sel(&node, "img").exists();
                if has_img {
                    self.picture(node, cut(&caption, 300));
                }
                // anything else in it (a quote, a table) goes in as it is
                for child in node.children() {
                    if child.is_element() {
                        let n = child.node_name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
                        if matches!(n.as_str(), "figcaption" | "img" | "picture" | "iframe") || (has_img && sel(&child, "img").exists()) {
                            continue;
                        }
                        self.element(&child, style, depth + 1);
                    } else if child.is_text() {
                        self.line.push(&child.text(), style);
                    }
                }
                self.flush();
                if !has_img && !caption.is_empty() {
                    self.line.push(&caption, &Style { italic: true, ..Style::default() });
                    self.flush();
                }
            }
            "iframe" => {
                let src = node.attr("src").or_else(|| node.attr("data-src")).map(|s| s.to_string()).unwrap_or_default();
                if let Some(id) = absolute(&src, &self.base).as_deref().and_then(youtube_id) {
                    self.add(Block::Video { id });
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let text = squash(&node.text());
                if !text.is_empty() {
                    let level = name.as_bytes()[1] - b'0';
                    self.add(Block::Head { level, text });
                }
            }
            "hr" => {
                if !matches!(self.blocks.last(), Some(Block::Rule) | None) {
                    self.add(Block::Rule);
                }
            }
            "pre" => {
                let text = node.text().to_string();
                let text = text.trim_matches('\n').to_string();
                if !text.trim().is_empty() {
                    let text: String = text.lines().take(400).collect::<Vec<_>>().join("\n");
                    self.add(Block::Code { text });
                }
            }
            "blockquote" => {
                self.flush();
                let outer = self.quote.take();
                self.quote = Some(Vec::new());
                self.inline_blocks(node, style, depth);
                self.flush();
                let parts = self.quote.take().unwrap_or_default();
                self.quote = outer;
                if !parts.is_empty() {
                    let md = parts.iter().map(|p| p.0.clone()).collect::<Vec<_>>().join("\n\n");
                    let plain = parts.iter().map(|p| p.1.clone()).collect::<Vec<_>>().join("\n");
                    match &mut self.quote {
                        Some(q) => q.extend(parts),
                        None => self.add(Block::Quote { md, plain }),
                    }
                }
            }
            "ul" | "ol" => {
                self.flush();
                let mut md = Vec::new();
                let mut plain = Vec::new();
                self.list(node, name == "ol", 0, &mut md, &mut plain, depth);
                if !md.is_empty() {
                    self.words += plain.iter().map(|p: &String| p.split_whitespace().count()).sum::<usize>();
                    let b = Block::Text { md: md.join("\n"), plain: plain.join("\n") };
                    match &mut self.quote {
                        Some(q) => {
                            if let Block::Text { md, plain } = b {
                                q.push((md, plain));
                            }
                        }
                        None => self.add(b),
                    }
                }
            }
            "table" => {
                self.flush();
                for row in sel(&node, "tr").nodes().iter().take(80) {
                    let cells: Vec<String> = row
                        .children()
                        .iter()
                        .filter(|c| c.is_element())
                        .map(|c| squash(&c.text()))
                        .filter(|t| !t.is_empty())
                        .collect();
                    if !cells.is_empty() {
                        self.line.push(&cells.join("  ·  "), &Style::default());
                        self.line.brk();
                    }
                }
                self.flush();
            }
            "p" | "div" | "section" | "article" | "main" | "header" | "footer" | "aside" | "center" | "dl" | "dt" | "dd" | "details" | "summary" | "address" | "figcaption" | "li" | "body" | "html" | "hgroup" => {
                self.flush();
                self.inline_blocks(node, style, depth);
                self.flush();
            }
            // anything else is words in the line
            _ => self.inline(node, style, depth),
        }
    }

    /// The children of a block: text into the line, blocks as blocks.
    fn inline_blocks(&mut self, node: &NodeRef, style: &Style, depth: usize) {
        for child in node.children() {
            if child.is_text() {
                self.line.push(&child.text(), style);
            } else if child.is_element() {
                self.element(&child, style, depth + 1);
            }
        }
    }

    /// A list as Markdown's own list, nested lists indented under their item.
    fn list(&mut self, node: &NodeRef, ordered: bool, indent: usize, md: &mut Vec<String>, plain: &mut Vec<String>, depth: usize) {
        if depth > MAX_DEPTH || md.len() > 300 {
            return;
        }
        let mut n = 0;
        for li in node.children().iter().filter(|c| c.is_element()) {
            if li.node_name().as_deref().map(|x| x.to_ascii_lowercase()).as_deref() != Some("li") {
                continue;
            }
            n += 1;
            let mut line = Line::default();
            let mut nested = Vec::new();
            for child in li.children() {
                let cname = child.node_name().map(|x| x.to_ascii_lowercase()).unwrap_or_default();
                if cname == "ul" || cname == "ol" {
                    nested.push((child.clone(), cname == "ol"));
                } else if child.is_text() {
                    line.push(&child.text(), &Style::default());
                } else if child.is_element() {
                    // the item's words, with their links and styles
                    let mut w = Walk { base: self.base.clone(), blocks: Vec::new(), line: std::mem::take(&mut line), quote: None, words: 0, mail: self.mail.clone(), fold_at: None };
                    if matches!(cname.as_str(), "p" | "div") {
                        w.inline(&child, &Style::default(), depth + 1);
                        w.line.push(" ", &Style::default());
                    } else {
                        w.element(&child, &Style::default(), depth + 1);
                    }
                    line = std::mem::take(&mut w.line);
                }
            }
            let marker = if ordered { format!("{n}. ") } else { "- ".to_string() };
            let text = line.markdown().replace('\n', " ");
            let words = line.plain().replace('\n', " ");
            if !words.trim().is_empty() {
                md.push(format!("{}{}{}", " ".repeat(indent), marker, text));
                plain.push(format!("{}{}{}", " ".repeat(indent), if ordered { format!("{n}. ") } else { "• ".into() }, words));
            }
            for (list, ord) in nested {
                self.list(&list, ord, indent + marker.len(), md, plain, depth + 1);
            }
        }
    }
}

/// The blocks of an article's HTML (a node of a page already parsed).
pub fn from_node(root: &NodeRef, base: &str) -> Vec<Block> {
    let mut w = Walk { base: base.to_string(), blocks: Vec::new(), line: Line::default(), quote: None, words: 0, mail: None, fold_at: None };
    w.element(root, &Style::default(), 0);
    w.flush();
    tidy(w.blocks)
}

/// The blocks of a piece of HTML (a feed's text of a story).
pub fn from_html(html: &str, base: &str) -> Vec<Block> {
    let doc = dom_query::Document::from(format!("<div id=\"tubcal-root\">{html}</div>"));
    let root = doc.select("#tubcal-root");
    match root.nodes().first() {
        Some(n) => from_node(n, base),
        None => Vec::new(),
    }
}

/// The blocks of a chat message's HTML. An article's repeats and stray headings
/// are tidied away; what somebody said stays as they said it.
pub fn from_message(html: &str) -> Vec<Block> {
    let doc = dom_query::Document::from(format!("<div id=\"tubcal-root\">{html}</div>"));
    let root = doc.select("#tubcal-root");
    let Some(n) = root.nodes().first().cloned() else { return Vec::new() };
    let mut w = Walk { base: String::new(), blocks: Vec::new(), line: Line::default(), quote: None, words: 0, mail: None, fold_at: None };
    w.element(&n, &Style::default(), 0);
    w.flush();
    w.blocks
}

/// The blocks of a mail's HTML, and apart from them the earlier mail a reply
/// quotes (shown only when asked for).
pub fn from_mail(html: &str, opts: MailOpts) -> (Vec<Block>, Vec<Block>) {
    let doc = dom_query::Document::from(html);
    let root = doc.select("body");
    let root = if root.exists() { root } else { doc.select("html") };
    let Some(n) = root.nodes().first().cloned() else { return (Vec::new(), Vec::new()) };
    let mut w = Walk { base: String::new(), blocks: Vec::new(), line: Line::default(), quote: None, words: 0, mail: Some(std::rc::Rc::new(opts)), fold_at: None };
    w.element(&n, &Style::default(), 0);
    w.flush();
    let mut all = w.blocks;
    let earlier = match w.fold_at {
        Some(at) if at < all.len() => all.split_off(at),
        _ => Vec::new(),
    };
    (tidy(all), tidy(earlier))
}

/// No rule first or last, no two together, no heading at the very end, and
/// no paragraph twice in a row (a video's caption repeated as text).
fn tidy(mut blocks: Vec<Block>) -> Vec<Block> {
    fn words_of(b: &Block) -> Option<String> {
        match b {
            Block::Text { plain, .. } | Block::Quote { plain, .. } => Some(plain.to_lowercase()),
            _ => None,
        }
    }
    blocks.dedup_by(|a, b| matches!((&*a, &*b), (Block::Rule, Block::Rule)) || (words_of(a).is_some() && words_of(a) == words_of(b)));
    while matches!(blocks.first(), Some(Block::Rule)) {
        blocks.remove(0);
    }
    while matches!(blocks.last(), Some(Block::Rule) | Some(Block::Head { .. })) {
        blocks.pop();
    }
    blocks
}

pub fn words(blocks: &[Block]) -> usize {
    blocks.iter().map(Block::words).sum()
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

/// Text with its runs of white space made single, trimmed.
pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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

/// A block as the window draws it.
#[cfg(not(phone))]
pub fn block_row(b: &Block) -> NewsBlock {
    let styled = |md: &str, plain: &str| slint::StyledText::from_markdown(md).unwrap_or_else(|_| slint::StyledText::from_plain_text(plain));
    match b {
        Block::Text { md, plain } => NewsBlock { kind: ss("text"), text: styled(md, plain), ..Default::default() },
        Block::Quote { md, plain } => NewsBlock { kind: ss("quote"), text: styled(md, plain), ..Default::default() },
        Block::Head { level, text } => NewsBlock { kind: ss("head"), plain: ss(text), level: *level as i32, ..Default::default() },
        Block::Code { text } => NewsBlock { kind: ss("code"), plain: ss(text), ..Default::default() },
        Block::Picture { url, caption } => NewsBlock { kind: ss("picture"), plain: ss(caption), picture: images::get(url, Size::Large), picture_url: ss(url), ..Default::default() },
        Block::Video { id } => {
            let url = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
            NewsBlock { kind: ss("video"), video: ss(id), picture: images::get(&url, Size::Large), picture_url: ss(url), ..Default::default() }
        }
        Block::Rule => NewsBlock { kind: ss("rule"), ..Default::default() },
    }
}

#[cfg(all(test, not(phone)))]
mod tests {
    use super::*;

    fn md(html: &str) -> Vec<Block> {
        from_html(html, "https://site.example/post/")
    }

    fn ok(s: &str) {
        assert!(slint::StyledText::from_markdown(s).is_ok(), "bad markdown: {s:?}");
    }

    #[test]
    fn paragraphs_links_and_styles() {
        let b = md(r#"<p>Hello <b>bold</b> and <em>soft</em> words, a <a href="/x">link</a>.</p><p>Second   line<br>broken</p>"#);
        let Block::Text { md: m, plain } = &b[0] else { panic!() };
        assert_eq!(m, r"Hello **bold** and *soft* words, a [link](https://site.example/x)\.");
        assert_eq!(plain, "Hello bold and soft words, a link.");
        let Block::Text { md: m2, .. } = &b[1] else { panic!() };
        assert_eq!(m2, "Second line\nbroken");
        for x in &b {
            if let Block::Text { md, .. } = x {
                ok(md);
            }
        }
    }

    #[test]
    fn nothing_from_the_page_is_markup() {
        let nasty = r#"<p># not a heading</p><p>1. not a list</p><p>* star</p><p>a**b**c [x](javascript:alert(1)) <font color=red>x</font> &lt;u&gt;u&lt;/u&gt;</p><p>===</p><p>    indented</p><p><b>"quoted"</b>word</p><p><b>a</b><i>b</i></p>"#;
        for b in md(nasty) {
            match b {
                Block::Text { md, plain } | Block::Quote { md, plain } => {
                    ok(&md);
                    let styled = slint::StyledText::from_markdown(&md).unwrap();
                    let _ = (styled, plain);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn lists_quotes_code_pictures() {
        let b = md(r#"<ul><li>one <a href="https://a.example">a</a></li><li>two<ol><li>inner</li></ol></li></ul>
<blockquote><p>Said</p><p>twice</p></blockquote><pre>let x = 1;
let y = 2;</pre><figure><img src="/p.jpg" width="900"><figcaption>A caption</figcaption></figure><img src="/tiny.gif" width="1">
<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ"></iframe><h2>Heading</h2><p>end</p>"#);
        let Block::Text { md: list, .. } = &b[0] else { panic!("{b:?}") };
        assert_eq!(list, "- one [a](https://a.example/)\n- two\n  1. inner");
        ok(list);
        assert!(matches!(&b[1], Block::Quote { plain, .. } if plain == "Said\ntwice"));
        assert!(matches!(&b[2], Block::Code { text } if text == "let x = 1;\nlet y = 2;"));
        assert!(matches!(&b[3], Block::Picture { url, caption } if url == "https://site.example/p.jpg" && caption == "A caption"));
        assert!(matches!(&b[4], Block::Video { id } if id == "dQw4w9WgXcQ"));
        assert!(matches!(&b[5], Block::Head { level: 2, text } if text == "Heading"));
        assert_eq!(b.len(), 7);
    }

    #[test]
    fn mail_layout_tables_hidden_bits_and_quotes() {
        let mut opts = MailOpts::default();
        opts.cids.insert("logo@x".into(), "mail-part:1/2".into());
        let html = r#"<html><head><style>p{}</style></head><body>
<span style="display: none; max-height:0">Preview text for the inbox</span>
<table role="presentation"><tr><td><img src="cid:logo@x" width="200"></td></tr>
<tr><td><p>Hello <a href="mailto:anna@example.org">Anna</a>,</p><p>See <a href="https://example.org/a">this</a>.</p></td><td><img src="https://track.example/p.gif" width="1" height="1"></td></tr></table>
<div class="gmail_quote"><div>On Monday, Ben wrote:</div><blockquote type="cite"><p>Earlier words</p></blockquote></div></body></html>"#;
        let (b, earlier) = from_mail(html, opts);
        assert!(matches!(&b[0], Block::Picture { url, .. } if url == "mail-part:1/2"), "{b:?}");
        assert!(matches!(&b[1], Block::Text { md, .. } if md.contains("[Anna](mailto:anna@example.org)")), "{b:?}");
        assert!(matches!(&b[2], Block::Text { plain, .. } if plain == "See this."), "{b:?}");
        assert_eq!(b.len(), 3, "{b:?}");
        assert!(!b.iter().any(|x| matches!(x, Block::Text { plain, .. } if plain.contains("Preview"))));
        assert!(earlier.iter().any(|x| matches!(x, Block::Quote { plain, .. } if plain == "Earlier words")), "{earlier:?}");
    }

    #[test]
    fn a_message_keeps_what_an_article_loses() {
        let b = from_message("<p>no</p><p>no</p><h1>Really</h1>");
        assert_eq!(b.len(), 3, "{b:?}");
        assert!(matches!(&b[2], Block::Head { text, .. } if text == "Really"));
    }

    #[test]
    fn lazy_pictures() {
        let b = md(r#"<img src="data:image/gif;base64,R0lGOD" data-src="/real.jpg"><img srcset="/s.jpg 480w, /l.jpg 1200w" src="/s.jpg">"#);
        assert!(matches!(&b[0], Block::Picture { url, .. } if url == "https://site.example/real.jpg"));
        assert!(matches!(&b[1], Block::Picture { url, .. } if url == "https://site.example/l.jpg"));
    }
}

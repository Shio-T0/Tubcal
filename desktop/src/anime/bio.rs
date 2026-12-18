//! A person's AniList bio as their profile page on anilist.co shows it, in
//! blocks: paragraphs, headings, code lines, pictures at the width they were
//! written at, numbered and bulleted items, a card for a title linked on its
//! own, YouTube videos, rules, spoilers and folds, quotes as a box around the
//! blocks inside them, and a picture floated to one side with the blocks that
//! follow it standing beside it.
//!
//! It reads the markup people write (the `about` field), not the HTML AniList's
//! API sends with it: that HTML is an older renderer's and disagrees with the
//! site (an indented line becomes a code box, `~~~~~~` becomes crossed-out
//! tildes). Each paragraph's own markup goes through `markup::inline` (AniList's
//! inline rules) and `html::post_with` (escaped Markdown for Slint), as posts do.

use super::{html, markup};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// A paragraph, or one item of a list (`marker` "1." or "•").
    Text { md: String, center: bool, marker: String },
    Head { md: String, level: u8, center: bool },
    /// A line of code, as typed.
    Code { text: String, center: bool },
    /// `width` in pixels as written (0: its own), or `share` of the column.
    Picture { url: String, width: i32, share: f32, center: bool },
    /// A title of AniList's linked on its own: drawn as a card.
    Card { id: i64, marker: String },
    /// A YouTube video, by its id.
    Video { id: String, center: bool },
    Rule,
    /// Something kept back until asked for: a spoiler (`~!…!~`), or a fold
    /// (`<div rel="spoiler">`). `n` counts them from the top.
    Secret { n: usize, fold: bool, center: bool },
}

/// A picture floated to one side of the blocks in its part.
#[derive(Debug, Clone, PartialEq)]
pub struct Float {
    pub url: String,
    pub width: i32,
    pub right: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub quote: bool,
    pub float: Option<Float>,
    pub blocks: Vec<Block>,
}

/// Which secrets have been asked for: all of them, or some by number.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    pub all: bool,
    pub some: HashSet<usize>,
}

impl Shown {
    fn has(&self, n: usize) -> bool {
        self.all || self.some.contains(&n)
    }
}

/// The title a line is, when the line is only an address of one:
/// `https://anilist.co/anime/20912/Sound-Euphonium/`, or that as a link's words.
pub fn card_id(line: &str) -> Option<i64> {
    let t = line.trim();
    let t = match (t.strip_prefix('['), t.find("](")) {
        (Some(_), Some(mid)) if t.ends_with(')') && t[1..mid] == t[mid + 2..t.len() - 1] => &t[1..mid],
        _ => t,
    };
    if t.contains(char::is_whitespace) {
        return None;
    }
    let rest = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://"))?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.strip_prefix("anilist.co/anime/")?;
    rest.split('/').next()?.parse().ok()
}

/// A line that's only code: ``like this`` or `like this`.
fn code_line(t: &str) -> Option<String> {
    let ticks = t.chars().take_while(|c| *c == '`').count();
    if ticks == 0 || ticks > 2 || t.len() <= 2 * ticks {
        return None;
    }
    let close = "`".repeat(ticks);
    let inner = t.strip_prefix(&close)?.strip_suffix(&close)?;
    if inner.contains('`') || inner.trim().is_empty() {
        return None;
    }
    Some(html::entities(inner.trim()))
}

/// A line that's only a video: `youtube(…)`.
fn video_line(t: &str) -> Option<String> {
    let lower = t.to_ascii_lowercase();
    let inner = lower.strip_prefix("youtube(")?.strip_suffix(')')?;
    html::youtube_id(&t[8..8 + inner.len()])
}

fn picture(url: String, written: &str, center: bool) -> Block {
    let w = written.trim().trim_end_matches("px");
    let (width, share) = match w.strip_suffix('%').map(str::parse::<f32>) {
        Some(Ok(p)) if p > 0.0 => (0, (p / 100.0).min(1.0)),
        _ => (w.parse::<i32>().unwrap_or(0).max(0), 0.0),
    };
    Block::Picture { url, width, share, center }
}

/// AniList's centring: each `~~~` pairs with the next one, wherever they are,
/// and what's between is centred (nothing, for `~~~~~~`).
fn centre_marks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(a) = rest.find("~~~") {
        let Some(b) = rest[a + 3..].find("~~~") else { break };
        out.push_str(&rest[..a]);
        out.push_str("<center>");
        out.push_str(&rest[a + 3..a + 3 + b]);
        out.push_str("</center>");
        rest = &rest[a + 3 + b + 3..];
    }
    out.push_str(rest);
    out
}

/// An HTML heading in a line: where `<hN>` starts and ends, where `</hN>`
/// starts and ends (the line's end when it isn't closed), and N.
fn html_head(t: &str) -> Option<(usize, usize, usize, usize, u8)> {
    let lower = t.to_ascii_lowercase();
    let b = lower.as_bytes();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<h") {
        let at = from + i;
        let level = b.get(at + 2).copied().filter(|d| (b'1'..=b'6').contains(d));
        let after = b.get(at + 3).copied();
        if let (Some(d), Some(b'>' | b' ')) = (level, after) {
            let open_end = at + lower[at..].find('>')? + 1;
            let close = format!("</h{}>", d as char);
            let (close_at, close_end) = match lower[open_end..].find(&close) {
                Some(c) => (open_end + c, open_end + c + close.len()),
                None => (t.len(), t.len()),
            };
            return Some((at, open_end, close_at, close_end, d - b'0'));
        }
        from = at + 2;
    }
    None
}

/// A heading opened on a line and closed on a later one is one line.
fn join_heads(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        if let Some((_, _, close_at, _, level)) = html_head(lines[i]) {
            if close_at == lines[i].len() {
                let close = format!("</h{level}>");
                let mut joined = lines[i].to_string();
                let mut j = i + 1;
                while j < lines.len() && j <= i + 4 && !joined.to_ascii_lowercase().contains(&close) {
                    joined.push(' ');
                    joined.push_str(lines[j].trim());
                    j += 1;
                }
                if joined.to_ascii_lowercase().contains(&close) {
                    out.push(joined);
                    i = j;
                    continue;
                }
            }
        }
        out.push(lines[i].to_string());
        i += 1;
    }
    out
}

/// Some markup without its tags or spaces (a picture left as ▣): is anything
/// there to show?
fn bare(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let tag = rest[lt + 1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/');
        match rest[lt..].find('>').filter(|_| tag) {
            Some(gt) => {
                // a picture or a video is something to show
                let name = rest[lt + 1..].to_ascii_lowercase();
                if name.starts_with("img") || name.starts_with("video") {
                    out.push('▣');
                }
                rest = &rest[lt + gt + 1..];
            }
            None => {
                out.push('<');
                rest = &rest[lt + 1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect()
}

/// Is an `<a>` that goes nowhere still open at the end of this markup?
fn open_plain_anchor(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    let opens = lower.matches("<a>").count() + lower.matches("<a ").filter(|_| !lower.contains("href")).count();
    opens > lower.matches("</a>").count()
}

/// What a `<div>` opened.
enum Div {
    Plain,
    Center,
    /// a fold; hidden or not
    Fold(bool),
}

struct Reader<'a> {
    shown: &'a Shown,
    tint: &'a str,
    parts: Vec<Part>,
    quote: bool,
    float: Option<Float>,
    blocks: Vec<Block>,
    para: Vec<String>,
    para_center: bool,
    centers: usize,
    divs: Vec<Div>,
    /// inside a secret not asked for: nothing is shown, but secrets are still
    /// counted, so their numbers don't change when one opens
    hide: usize,
    secrets: usize,
}

impl Reader<'_> {
    fn push(&mut self, b: Block) {
        if self.hide == 0 {
            self.blocks.push(b);
        }
    }

    fn post(&self, html_text: &str) -> html::Post {
        html::post_with(html_text, self.shown.all, 0, self.tint)
    }

    fn centred(&self) -> bool {
        self.centers > 0 || self.divs.iter().any(|d| matches!(d, Div::Center))
    }

    /// The blocks so far become a part of their own.
    fn close_part(&mut self) {
        self.flush();
        let blocks = std::mem::take(&mut self.blocks);
        let float = self.float.take();
        if !blocks.is_empty() || float.is_some() {
            self.parts.push(Part { quote: self.quote, float, blocks });
        }
    }

    fn set_quote(&mut self, quote: bool) {
        if quote != self.quote {
            self.close_part();
            self.quote = quote;
        }
    }

    /// A heading or a rule ends a floated picture's company.
    fn end_float(&mut self) {
        if self.float.is_some() && self.hide == 0 {
            self.close_part();
        }
    }

    /// Some markup as blocks: its words, then any pictures in it.
    fn words(&mut self, html_text: &str, center: bool, marker: &str) {
        let post = self.post(html_text);
        let md = post.markdown.trim().to_string();
        if !md.is_empty() {
            self.push(Block::Text { md, center, marker: marker.to_string() });
        }
        for (url, w) in post.pictures.into_iter().zip(post.widths) {
            self.push(picture(url, &w, center));
        }
    }

    fn flush(&mut self) {
        if self.para.is_empty() {
            return;
        }
        // the paragraph's markup is read whole, so bold and italics can run
        // over its lines, as on AniList
        let lines = std::mem::take(&mut self.para);
        let html_text = markup::inline(&lines.join("\n")).replace('\n', "<br />\n");
        let center = self.para_center;
        self.words(&html_text, center, "");
    }

    /// A secret: shown in place when asked for, else a line to press.
    fn secret(&mut self, fold: bool) -> bool {
        let n = self.secrets;
        self.secrets += 1;
        if self.shown.has(n) {
            return true;
        }
        self.flush();
        let center = self.centred();
        self.push(Block::Secret { n, fold, center });
        self.hide += 1;
        false
    }

    /// A spoiler over several lines.
    fn spoiler(&mut self, inner: &[String]) {
        self.flush();
        let open = self.secret(false);
        for l in inner {
            let t = l.trim();
            if t.is_empty() {
                self.flush();
            } else {
                self.line(t);
            }
        }
        self.flush();
        if !open {
            self.hide -= 1;
        }
    }

    /// One line of the bio: centring and folds are found in it, then the rest
    /// is read as blocks.
    fn line(&mut self, t: &str) {
        let mut run = String::new();
        let mut run_center = false;
        let mut rest = t;
        loop {
            let lt = rest.find('<').unwrap_or(rest.len());
            let text = &rest[..lt];
            if self.hide == 0 {
                if !text.trim().is_empty() && self.centred() {
                    run_center = true;
                }
                run.push_str(text);
            }
            if lt == rest.len() {
                break;
            }
            let after = &rest[lt..];
            let Some(gt) = after.find('>') else {
                if self.hide == 0 {
                    run.push_str(after);
                }
                break;
            };
            let tag = &after[1..gt];
            let lower = tag.to_ascii_lowercase();
            let name: String = lower.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            let closing = lower.starts_with('/');
            rest = &after[gt + 1..];
            match (name.as_str(), closing) {
                // what was beside the tag stays beside something that isn't a
                // space (`**<center>Male**` is bold), a mark nothing else reads
                ("center", false) => {
                    self.centers += 1;
                    run.push_str("<centre>");
                }
                ("center", true) => {
                    self.centers = self.centers.saturating_sub(1);
                    run.push_str("<centre>");
                }
                ("div", false) => {
                    if html::attr(tag, "rel").is_some_and(|r| r.eq_ignore_ascii_case("spoiler")) {
                        self.run(&mut run, &mut run_center);
                        let open = self.secret(true);
                        self.divs.push(Div::Fold(!open));
                    } else if html::attr(tag, "align").is_some_and(|a| a.eq_ignore_ascii_case("center")) {
                        self.divs.push(Div::Center);
                    } else {
                        self.divs.push(Div::Plain);
                    }
                }
                ("div", true) => {
                    if let Some(Div::Fold(hidden)) = self.divs.pop() {
                        self.run(&mut run, &mut run_center);
                        self.flush();
                        if hidden {
                            self.hide = self.hide.saturating_sub(1);
                        }
                    }
                }
                ("img", false) if html::attr(tag, "align").is_some_and(|a| a.eq_ignore_ascii_case("left") || a.eq_ignore_ascii_case("right")) => {
                    let url = html::attr(tag, "src").unwrap_or_default();
                    if self.hide == 0 && (url.starts_with("https://") || url.starts_with("http://")) {
                        self.run(&mut run, &mut run_center);
                        self.close_part();
                        let width = html::attr(tag, "width").and_then(|w| w.trim().trim_end_matches("px").parse().ok()).unwrap_or(0);
                        let right = html::attr(tag, "align").is_some_and(|a| a.eq_ignore_ascii_case("right"));
                        self.float = Some(Float { url, width, right });
                    }
                }
                _ => {
                    if self.hide == 0 {
                        run.push_str(&after[..gt + 1]);
                    }
                }
            }
        }
        self.run(&mut run, &mut run_center);
    }

    /// What a line held between its centring and its folds.
    fn run(&mut self, run: &mut String, center: &mut bool) {
        let t = std::mem::take(run);
        let c = std::mem::take(center);
        if self.hide == 0 && !bare(&t).is_empty() {
            self.blocks_of(t.trim(), c);
        }
    }

    /// One line's markup as blocks, or one more line of a paragraph.
    fn blocks_of(&mut self, t: &str, center: bool) {
        // <h4>…</h4>, and whatever is around it
        if let Some((open, open_end, close, close_end, level)) = html_head(t) {
            let (before, inner, after) = (&t[..open], &t[open_end..close], &t[close_end..]);
            if !bare(before).is_empty() {
                self.blocks_of(before.trim(), center);
            }
            self.flush();
            self.end_float();
            let inner = markup::inline(inner.trim());
            // a heading in an <a> that goes nowhere takes the writer's colour
            let inner = if open_plain_anchor(before) { format!("<a>{inner}</a>") } else { inner };
            let md = self.post(&inner).markdown.trim().to_string();
            if !md.is_empty() {
                self.push(Block::Head { md, level, center });
            }
            if !bare(after).is_empty() {
                self.blocks_of(after.trim(), center);
            }
            return;
        }
        // the whole-line forms are read without the centring's marks
        let whole = t.replace("<centre>", "");
        let full = t;
        let t = whole.trim();
        let lower = t.to_ascii_lowercase();
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            self.flush();
            self.end_float();
            let md = self.post(&markup::inline(t[hashes..].trim())).markdown.trim().to_string();
            if !md.is_empty() {
                self.push(Block::Head { md, level: hashes as u8, center });
            }
            return;
        }
        let rule = t.len() >= 3 && ['-', '*', '_'].iter().any(|m| t.chars().filter(|c| !c.is_whitespace()).all(|c| c == *m));
        if rule || matches!(lower.as_str(), "<hr>" | "<hr/>" | "<hr />") {
            self.flush();
            self.end_float();
            self.push(Block::Rule);
            return;
        }
        if let Some((kind, rest)) = markup::list_item(t) {
            self.flush();
            let marker = if kind == "ol" { format!("{}.", t.chars().take_while(|c| c.is_ascii_digit()).collect::<String>()) } else { "•".to_string() };
            match card_id(rest) {
                Some(id) => self.push(Block::Card { id, marker }),
                None => self.words(&markup::inline(rest.trim()), center, &marker),
            }
            return;
        }
        if let Some(id) = card_id(t) {
            self.flush();
            self.push(Block::Card { id, marker: String::new() });
            return;
        }
        if let Some(text) = code_line(t) {
            self.flush();
            self.push(Block::Code { text, center });
            return;
        }
        if let Some(id) = video_line(t) {
            self.flush();
            self.push(Block::Video { id, center });
            return;
        }
        let t = full;
        // a line of pictures (and nothing else) is a row of its own
        let post = self.post(&markup::inline(t));
        if post.markdown.trim().is_empty() {
            self.flush();
            for (url, w) in post.pictures.into_iter().zip(post.widths) {
                self.push(picture(url, &w, center));
            }
            return;
        }
        if !self.para.is_empty() && self.para_center != center {
            self.flush();
        }
        self.para_center = center;
        self.para.push(t.to_string());
    }
}

/// A bio's markup as parts and blocks. `tint` colours words in an `<a>` that
/// goes nowhere ("#5a7fa8"; "" for none).
pub fn parts(raw: &str, shown: &Shown, tint: &str) -> Vec<Part> {
    let text = centre_marks(&raw.replace("\r\n", "\n").replace('\r', "\n"));
    let mut r = Reader {
        shown,
        tint,
        parts: Vec::new(),
        quote: false,
        float: None,
        blocks: Vec::new(),
        para: Vec::new(),
        para_center: false,
        centers: 0,
        divs: Vec::new(),
        hide: 0,
        secrets: 0,
    };
    let mut fence: Option<Vec<String>> = None;
    let mut spoiler: Option<Vec<String>> = None;
    for raw_line in join_heads(&text) {
        if let Some(code) = fence.as_mut() {
            if raw_line.trim().starts_with("```") {
                for l in fence.take().unwrap_or_default() {
                    r.push(Block::Code { text: l, center: false });
                }
            } else {
                code.push(raw_line.trim_end().to_string());
            }
            continue;
        }
        // "> " at the start: a quote (one level is drawn, however many)
        let mut body = raw_line.trim_start();
        let mut quote = false;
        while let Some(rest) = body.strip_prefix('>') {
            quote = true;
            body = rest.strip_prefix(' ').unwrap_or(rest).trim_start();
        }
        let t = body.trim();
        if let Some(inner) = spoiler.as_mut() {
            match t.find("!~") {
                Some(end) => {
                    inner.push(t[..end].to_string());
                    let inner = spoiler.take().unwrap_or_default();
                    r.spoiler(&inner);
                    let after = t[end + 2..].trim();
                    if !after.is_empty() {
                        r.line(after);
                    }
                }
                None => inner.push(t.to_string()),
            }
            continue;
        }
        r.set_quote(quote);
        if t.is_empty() {
            r.flush();
            continue;
        }
        // ~!a spoiler that runs over lines!~
        if let Some(start) = t.find("~!") {
            if !t[start + 2..].contains("!~") {
                if start > 0 {
                    r.line(t[..start].trim());
                }
                r.flush();
                spoiler = Some(vec![t[start + 2..].to_string()]);
                continue;
            }
        }
        if t.starts_with("```") {
            r.flush();
            let rest = t.trim_start_matches('`');
            match rest.find("```") {
                Some(end) => r.push(Block::Code { text: rest[..end].trim().to_string(), center: false }),
                None => fence = Some(Vec::new()),
            }
            continue;
        }
        r.line(t);
    }
    if let Some(inner) = spoiler.take() {
        r.spoiler(&inner);
    }
    for l in fence.take().unwrap_or_default() {
        r.push(Block::Code { text: l, center: false });
    }
    r.hide = 0;
    r.close_part();
    r.parts
}

/// Every title a bio draws as a card.
/// Something in a bio that probably isn't what was meant, and where it is in
/// the text (bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub words: String,
    pub start: usize,
    pub end: usize,
}

fn check(out: &mut Vec<Check>, words: &str, start: usize, end: usize) {
    out.push(Check { words: words.to_string(), start, end });
}

/// Where `what` starts, from `at` on, ignoring case (ASCII).
fn find_from(raw: &str, lower: &str, what: &str, at: usize) -> Option<usize> {
    let _ = raw;
    lower.get(at..)?.find(what).map(|i| at + i)
}

/// What to look at again before saving: marks with no partner, spoilers never
/// closed, videos and pictures AniList can't read, links to nowhere, and HTML
/// boxes never closed. In the order they come in the text.
pub fn checks(raw: &str) -> Vec<Check> {
    let mut out = Vec::new();
    let lower = raw.to_ascii_lowercase();
    // ~~~ pairs with the next ~~~, wherever it is
    let mut marks = Vec::new();
    let mut at = 0;
    while let Some(a) = find_from(raw, &lower, "~~~", at) {
        marks.push(a);
        at = a + 3;
    }
    if marks.len() % 2 == 1 {
        let a = marks[marks.len() - 1];
        check(&mut out, "This ~~~ has nothing after it to pair with, so it centres nothing and shows as it is.", a, a + 3);
    }
    // a spoiler runs from ~! to the next !~
    let mut at = 0;
    while let Some(a) = find_from(raw, &lower, "~!", at) {
        match find_from(raw, &lower, "!~", a + 2) {
            Some(b) => at = b + 2,
            None => {
                check(&mut out, "This spoiler is never closed. End it with !~.", a, a + 2);
                break;
            }
        }
    }
    // videos
    let mut at = 0;
    while let Some(a) = find_from(raw, &lower, "youtube(", at) {
        let Some(b) = find_from(raw, &lower, ")", a + 8) else {
            check(&mut out, "This video is never closed with a bracket.", a, a + 8);
            break;
        };
        if html::youtube_id(&raw[a + 8..b]).is_none() {
            check(&mut out, "AniList can't find a YouTube video in this address.", a, b + 1);
        }
        at = b + 1;
    }
    // pictures: img(…), img220(…), img50%(…), and webm(…)
    for word in ["img", "webm"] {
        let mut at = 0;
        while let Some(a) = find_from(raw, &lower, word, at) {
            at = a + word.len();
            if raw[..a].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '<') {
                continue;
            }
            let rest = &raw[at..];
            let size = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '%' || *c == 'p' || *c == 'x').map(char::len_utf8).sum::<usize>();
            if word == "webm" && size > 0 || !rest[size..].starts_with('(') {
                continue;
            }
            let open = at + size + 1;
            let Some(b) = find_from(raw, &lower, ")", open) else { break };
            let url = raw[open..b].trim();
            let l = url.to_ascii_lowercase();
            if !(l.starts_with("https://") || l.starts_with("http://")) {
                let words = if url.is_empty() { "This picture has no address." } else { "A picture needs its whole address, starting with https://." };
                check(&mut out, words, a, b + 1);
            }
            at = b + 1;
        }
    }
    // a link to nowhere: [words]()
    let mut at = 0;
    while let Some(a) = find_from(raw, &lower, "](", at) {
        let close = raw[a + 2..].find(')').map(|b| a + 2 + b);
        if let Some(b) = close.filter(|b| raw[a + 2..*b].trim().is_empty()) {
            let start = raw[..a].rfind('[').unwrap_or(a);
            check(&mut out, "This link has no address.", start, b + 1);
        }
        at = a + 2;
    }
    // boxes opened and never closed
    for tag in ["center", "div"] {
        let (open, close) = (format!("<{tag}"), format!("</{tag}"));
        let mut opened: Vec<usize> = Vec::new();
        let mut at = 0;
        loop {
            let o = find_from(raw, &lower, &open, at).filter(|o| lower[o + open.len()..].starts_with(['>', ' ', '\n', '\t', '/']));
            let c = find_from(raw, &lower, &close, at);
            match (o, c) {
                (Some(o), Some(c)) if o < c => {
                    opened.push(o);
                    at = o + open.len();
                }
                (_, Some(c)) => {
                    opened.pop();
                    at = c + close.len();
                }
                (Some(o), None) => {
                    opened.push(o);
                    at = o + open.len();
                }
                (None, None) => break,
            }
        }
        for o in opened {
            let end = raw[o..].find('>').map(|e| o + e + 1).unwrap_or(o + open.len());
            check(&mut out, &format!("This <{tag}> is never closed with </{tag}>."), o, end);
        }
    }
    out.sort_by_key(|c| c.start);
    out
}

pub fn card_ids(parts: &[Part]) -> Vec<i64> {
    let mut out = Vec::new();
    for p in parts {
        for b in &p.blocks {
            if let Block::Card { id, .. } = b {
                if !out.contains(id) {
                    out.push(*id);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIF: &str = "https://x.test/line.gifv";

    fn none() -> Shown {
        Shown::default()
    }

    fn text(md: &str, center: bool) -> Block {
        Block::Text { md: md.into(), center, marker: String::new() }
    }

    /// stell4rAL's bio (2026-12-15), shortened, and what anilist.co shows of it.
    #[test]
    fn reads_a_bio_the_way_the_site_shows_it() {
        let raw = format!(
            "img220({GIF})\n                [Re:Solution 2027](https://anilist.co/activity/1219189215)\n\nimg220({GIF})\n\n\
             ~~~~~~``17 || he/him || 🇬🇧``~~~~~~\n**“And so… the next piece begins.”**\n\
             > # <u>Top 5 Animes </u>\n> 1. https://anilist.co/anime/20912/Sound-Euphonium/ \n\
             > 2. https://anilist.co/anime/21355/ReZERO-Starting-Life-in-Another-World-/\n\n\n\
             ``Fall 2026 watches:``\n\n*Even The Student Council Has It’s Holes!*\n*The Ramparts of Ice Season 2* ❤️\n\n\
             <a href=\"https://info.flagcounter.com/BiHT\"><img src=\"https://s05.flagcounter.com/countxl/BiHT/\" alt=\"Flag Counter\" border=\"0\"></a>"
        );
        let p = parts(&raw, &none(), "");
        let pic = |w| Block::Picture { url: GIF.into(), width: w, share: 0.0, center: false };
        assert_eq!(p.len(), 3, "{p:#?}");
        assert!(!p[0].quote && p[1].quote && !p[2].quote);
        assert_eq!(
            p[0].blocks,
            vec![
                pic(220),
                text("[Re:Solution 2027](https://anilist.co/activity/1219189215)", false),
                pic(220),
                Block::Code { text: "17 || he/him || 🇬🇧".into(), center: false },
                text("**“And so… the next piece begins\\.”**", false),
            ]
        );
        assert_eq!(
            p[1].blocks,
            vec![
                Block::Head { md: "<u>Top 5 Animes</u>".into(), level: 1, center: false },
                Block::Card { id: 20912, marker: "1.".into() },
                Block::Card { id: 21355, marker: "2.".into() },
            ]
        );
        assert_eq!(p[2].blocks[0], Block::Code { text: "Fall 2026 watches:".into(), center: false });
        assert_eq!(p[2].blocks[1], text("*Even The Student Council Has It’s Holes\\!*  \n*The Ramparts of Ice Season 2* ❤️", false));
        assert_eq!(p[2].blocks[2], Block::Picture { url: "https://s05.flagcounter.com/countxl/BiHT/".into(), width: 0, share: 0.0, center: false });
        assert_eq!(card_ids(&p), vec![20912, 21355]);
    }

    #[test]
    fn centring_in_its_forms() {
        let p = parts("~~~one line~~~\n\n~~~\nimg50%(https://x.test/a.png)\nunder it\n~~~\n<center>\n## Head\n</center>\nafter", &none(), "");
        let b = &p[0].blocks;
        assert_eq!(b[0], text("one line", true));
        assert_eq!(b[1], Block::Picture { url: "https://x.test/a.png".into(), width: 0, share: 0.5, center: true });
        assert_eq!(b[2], text("under it", true));
        assert_eq!(b[3], Block::Head { md: "Head".into(), level: 2, center: true });
        assert_eq!(b[4], text("after", false));
        // a run of tildes opened at a line's end (Artemis) and closed lines later
        let p = parts("[](jsonABC)~~~\nimg(https://x.test/a.png)\n~~~\n\nhttps://anilist.co/activity/1", &none(), "");
        assert_eq!(p[0].blocks[0], Block::Picture { url: "https://x.test/a.png".into(), width: 0, share: 0.0, center: true });
        assert!(matches!(&p[0].blocks[1], Block::Text { center: false, md, .. } if !md.contains('~')), "{p:?}");
        // <div align=center>, and <center> left open
        let p = parts("<div align=\"center\">\nin\n</div>\nout\n<center>open", &none(), "");
        assert_eq!(p[0].blocks, vec![text("in", true), text("out", false), text("open", true)]);
    }

    /// Bold opened on one line of a paragraph and closed on another.
    #[test]
    fn marks_run_over_the_lines_of_a_paragraph() {
        let p = parts("~~~__<a>_I'm Aug_</a>.\n(he, [him](https://anilist.co/character/5/x))__\nnext~~~", &none(), "#123456");
        let Block::Text { md, center: true, .. } = &p[0].blocks[0] else { panic!("{p:?}") };
        assert!(md.starts_with("***<font color=\"#123456\">I'm Aug</font>*\\.**") && md.contains("**\\(he, [him](character:5)\\)**"), "{md}");
    }

    #[test]
    fn secrets_wait_to_be_asked_one_by_one() {
        let raw = "before\n~!line one\nline two!~\nTop 5 <div rel=\"spoiler\">\nfolded <div rel=\"spoiler\">inner</div>\n</div>\nafter ~!inline!~ too\n~!last\n!~";
        let hidden = parts(raw, &none(), "");
        let b = &hidden[0].blocks;
        assert_eq!(b[0], text("before", false));
        assert_eq!(b[1], Block::Secret { n: 0, fold: false, center: false });
        assert_eq!(b[2], text("Top 5", false));
        assert_eq!(b[3], Block::Secret { n: 1, fold: true, center: false });
        assert!(matches!(&b[4], Block::Text { md, .. } if md.starts_with("after") && !md.contains("inline")), "{b:?}");
        // the inner fold is counted though hidden, so the last is still 3
        assert_eq!(b[5], Block::Secret { n: 3, fold: false, center: false });
        let fold = Shown { all: false, some: [1].into() };
        let opened = format!("{:?}", parts(raw, &fold, ""));
        assert!(opened.contains("folded") && opened.contains("Secret { n: 2, fold: true,") && opened.contains("Secret { n: 3"), "{opened}");
        assert!(!opened.contains("line one"));
        let all = format!("{:?}", parts(raw, &Shown { all: true, ..none() }, ""));
        assert!(all.contains("line one") && all.contains("inner") && all.contains("inline") && !all.contains("Secret"), "{all}");
    }

    /// Killaru's layout: pictures floated beside the words, headings inside
    /// links as dividers, videos on their own line.
    #[test]
    fn floats_headings_and_videos() {
        let raw = "<img align=left width=202 src=\"https://x.test/a.webp\"><center>\n\n**<center> <a>♦︎ </a> Male**\n\n\
                   ~~~~~~\n~~~~~~<center><a> <h4>   \n**•☽──<✦⋆☆⋆✦>──☾•** </h4>  </a></center>\n\
                   youtube(https://www.youtube.com/watch?v=dFlDRhvM4L0)\n<img align=right width=172 src=\"https://x.test/b.png\">";
        let p = parts(raw, &none(), "#5a7fa8");
        assert_eq!(p.len(), 3, "{p:#?}");
        assert_eq!(p[0].float, Some(Float { url: "https://x.test/a.webp".into(), width: 202, right: false }));
        assert_eq!(p[0].blocks, vec![text("**<font color=\"#5a7fa8\">♦︎</font> Male**", true)]);
        assert_eq!(p[1].float, None);
        let Block::Head { md, level: 4, center: true } = &p[1].blocks[0] else { panic!("{p:#?}") };
        assert!(md.contains("<font color=\"#5a7fa8\">") && md.contains("\\<✦⋆☆⋆✦\\>"), "{md}");
        assert_eq!(p[1].blocks[1], Block::Video { id: "dFlDRhvM4L0".into(), center: true });
        assert_eq!(p[2].float, Some(Float { url: "https://x.test/b.png".into(), width: 172, right: true }));
    }

    #[test]
    fn checks_find_what_wont_show_as_meant() {
        let raw = "~~~a~~~ ~~~b\n~!secret\nyoutube(nope) youtube(https://youtu.be/dQw4w9WgXcQ)\nimg220(pic.png) img(https://x.y/a.png) <img src=\"z\">\n[go]() [ok](https://a.b)\n<center>x</center><div>open";
        let all = checks(raw);
        let found: Vec<(&str, &str)> = all.iter().map(|c| (&raw[c.start..c.end], c.words.as_str())).collect();
        let spans: Vec<&str> = found.iter().map(|f| f.0).collect();
        assert_eq!(spans, ["~~~", "~!", "youtube(nope)", "img220(pic.png)", "[go]()", "<div>"], "{found:?}");
        assert!(checks("~~~a~~~ ~!b!~ img50%(https://a.b/c.gif) <center>c</center>").is_empty());
    }

    #[test]
    fn lists_rules_fences_and_cards() {
        let p = parts("- a\n- [https://anilist.co/anime/1](https://anilist.co/anime/1)\n---\n```\n  let x = 1;\n```\nhttps://anilist.co/anime/5/Bebop\nsee https://anilist.co/anime/5/Bebop here", &none(), "");
        let b = &p[0].blocks;
        assert_eq!(b[0], Block::Text { md: "a".into(), center: false, marker: "•".into() });
        assert_eq!(b[1], Block::Card { id: 1, marker: "•".into() });
        assert_eq!(b[2], Block::Rule);
        assert_eq!(b[3], Block::Code { text: "  let x = 1;".into(), center: false });
        assert_eq!(b[4], Block::Card { id: 5, marker: String::new() });
        assert!(matches!(&b[5], Block::Text { md, .. } if md.contains("(title:5)")));
    }

    #[test]
    fn nothing_written_is_taken_as_markup() {
        let p = parts("<script>x</script> *a* `b <i>` [c](javascript:alert(1)) <font color=red>d</font>", &none(), "");
        let Block::Text { md, .. } = &p[0].blocks[0] else { panic!("{p:?}") };
        assert!(!md.contains("<script>") && !md.contains("javascript") && !md.contains("<font"), "{md}");
        assert!(md.contains("`b <i>`"), "{md}");
    }
}

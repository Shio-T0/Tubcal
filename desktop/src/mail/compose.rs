//! Writing: what you write (Markdown, from the composer's toolbar) becomes
//! a mail with an HTML part and a plain-text part that says the same, or
//! plain text alone. Replies quote the mail they answer, forwards carry its
//! files, and pictures can sit inside the words.

use super::account::Account;
use super::parse::{self, Person};
use super::store::Msg;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Attach {
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// A file on this computer…
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// …or a part of a mail here (a forward's files): its row and part.
    #[serde(default)]
    pub row: i64,
    #[serde(default)]
    pub part: usize,
    /// Shown inside the words, as `cid:` this.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cid: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Quoted {
    /// "On Monday, 14 December, Anna wrote:", or the forward's header.
    pub intro: String,
    pub text: String,
    #[serde(default)]
    pub forward: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Draft {
    pub id: String,
    pub account: String,
    /// The address it goes out from (the account's, or an alias).
    pub from: String,
    #[serde(default)]
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    #[serde(default)]
    pub bcc: Vec<Person>,
    #[serde(default)]
    pub subject: String,
    /// What you wrote, as Markdown.
    #[serde(default)]
    pub text: String,
    /// Plain text only, no HTML part.
    #[serde(default)]
    pub plain: bool,
    #[serde(default)]
    pub files: Vec<Attach>,
    #[serde(default)]
    pub quote: Option<Quoted>,
    #[serde(default)]
    pub in_reply: String,
    #[serde(default)]
    pub refs: Vec<String>,
    /// The row this answers: marked answered once it's sent.
    #[serde(default)]
    pub answers: i64,
    /// new, reply, all, forward
    #[serde(default)]
    pub kind: String,
    /// Put the signature in.
    #[serde(default = "yes")]
    pub sign: bool,
    #[serde(default)]
    pub created: i64,
}

fn yes() -> bool {
    true
}

impl Draft {
    pub fn blank(account: &Account) -> Draft {
        Draft { id: new_id(), account: account.id.clone(), from: account.address.clone(), created: crate::fmt::now(), sign: true, kind: "new".into(), ..Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.to.is_empty() && self.cc.is_empty() && self.bcc.is_empty() && self.subject.trim().is_empty() && self.text.trim().is_empty() && self.files.is_empty()
    }

    /// Holds something you wrote: a new mail with anything in it, an answer
    /// or a forward with words or files of your own (what a reply fills in
    /// by itself, the address, the subject and the quote, doesn't count).
    pub fn worth_keeping(&self) -> bool {
        if self.kind == "new" || self.kind.is_empty() {
            return !self.is_empty();
        }
        !self.text.trim().is_empty() || self.files.iter().any(|f| f.row == 0)
    }

    pub fn everyone(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in self.to.iter().chain(self.cc.iter()).chain(self.bcc.iter()) {
            let a = p.addr.trim().to_string();
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                out.push(a);
            }
        }
        out
    }

    pub fn to_line(&self) -> String {
        let mut names: Vec<String> = self.to.iter().chain(self.cc.iter()).chain(self.bcc.iter()).map(|p| p.short()).collect();
        names.dedup();
        names.join(", ")
    }
}

pub fn new_id() -> String {
    use base64::Engine;
    match super::oauth::random(12) {
        Ok(bytes) => base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
        // Draft and message IDs only need uniqueness. This fallback is never
        // used for sign-in state or a PKCE verifier.
        Err(_) => {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            format!("{}-{n}", t.as_nanos())
        }
    }
}

// ── replies and forwards ────────────────────────────────────────────────────

fn re(subject: &str, prefix: &str) -> String {
    let s = subject.trim();
    let low = s.to_ascii_lowercase();
    let already: &[&str] = if prefix == "Re:" { &["re:", "aw:", "sv:", "antw:", "réf:"] } else { &["fwd:", "fw:", "wg:", "tr:"] };
    if already.iter().any(|p| low.starts_with(p)) { s.to_string() } else { format!("{prefix} {s}") }
}

fn when_line(t: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(t, 0).single().map(|d| d.format("%A, %-d %B %Y at %H:%M").to_string()).unwrap_or_default()
}

/// The words of a mail, for a quote: its own words, without the mail it
/// quoted in turn.
pub fn quotable(raw: &[u8]) -> String {
    let l = parse::letter(raw);
    let w = match &l.text {
        Some(t) => parse::plain_words(t, l.flowed),
        None => parse::words(&l, Default::default(), true),
    };
    let mut out = Vec::new();
    for b in &w.blocks {
        use crate::news::blocks::Block;
        match b {
            Block::Text { plain, .. } => out.push(plain.clone()),
            Block::Head { text, .. } => out.push(text.clone()),
            Block::Quote { plain, .. } => out.push(plain.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n")),
            Block::Code { text, .. } => out.push(text.clone()),
            _ => {}
        }
    }
    out.join("\n\n")
}

/// Which of your addresses a mail was sent to (so a reply goes out from it).
fn identity_for(a: &Account, m: &Msg) -> String {
    for p in m.to.iter().chain(m.cc.iter()) {
        if let Some(id) = a.identities().into_iter().find(|i| i.address.eq_ignore_ascii_case(&p.addr)) {
            return id.address;
        }
    }
    a.address.clone()
}

/// A reply (or to everyone) to `m`, whose whole text is `raw`.
pub fn reply(a: &Account, m: &Msg, raw: Option<&[u8]>, all: bool) -> Draft {
    let mut d = Draft::blank(a);
    d.kind = if all { "all".into() } else { "reply".into() };
    d.from = identity_for(a, m);
    let from_me = a.is_mine(&m.from.addr);
    d.to = if from_me {
        m.to.clone()
    } else if !m.reply_to.is_empty() {
        m.reply_to.clone()
    } else {
        vec![m.from.clone()]
    };
    if all {
        let mut cc: Vec<Person> = Vec::new();
        for p in m.to.iter().chain(m.cc.iter()) {
            if a.is_mine(&p.addr) || d.to.iter().any(|t| t.addr.eq_ignore_ascii_case(&p.addr)) || cc.iter().any(|c| c.addr.eq_ignore_ascii_case(&p.addr)) {
                continue;
            }
            cc.push(p.clone());
        }
        d.cc = cc;
    }
    d.subject = re(&m.subject, "Re:");
    d.in_reply = m.msgid.clone();
    let mut refs: Vec<String> = m.refs.split_whitespace().map(str::to_string).collect();
    if !m.msgid.is_empty() {
        refs.push(m.msgid.clone());
    }
    // the first and the last twenty are enough to keep a long chain together
    if refs.len() > 21 {
        let first = refs[0].clone();
        refs = std::iter::once(first).chain(refs[refs.len() - 20..].iter().cloned()).collect();
    }
    d.refs = refs;
    d.answers = m.id;
    if let Some(raw) = raw {
        d.quote = Some(Quoted { intro: format!("On {}, {} wrote:", when_line(m.date), m.from.full()), text: quotable(raw), forward: false });
    }
    d
}

pub fn forward(a: &Account, m: &Msg, raw: Option<&[u8]>) -> Draft {
    let mut d = Draft::blank(a);
    d.kind = "forward".into();
    d.from = identity_for(a, m);
    d.subject = re(&m.subject, "Fwd:");
    let to = m.to.iter().map(|p| p.header()).collect::<Vec<_>>().join(", ");
    let mut intro = format!("---------- Forwarded message ----------\nFrom: {}\nDate: {}\nSubject: {}\nTo: {}", m.from.header(), when_line(m.date), m.subject, to);
    if !m.cc.is_empty() {
        intro.push_str(&format!("\nCc: {}", m.cc.iter().map(|p| p.header()).collect::<Vec<_>>().join(", ")));
    }
    if let Some(raw) = raw {
        let l = parse::letter(raw);
        let text = match &l.text {
            Some(t) => t.replace("\r\n", "\n").trim().to_string(),
            None => quotable(raw),
        };
        d.quote = Some(Quoted { intro, text, forward: true });
        for f in l.files.iter().filter(|f| !f.inline) {
            d.files.push(Attach { name: f.name.clone(), mime: f.mime.clone(), size: f.size as u64, row: m.id, part: f.part, ..Default::default() });
        }
    }
    d
}

// ── Markdown into HTML and plain text ───────────────────────────────────────

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES
}

/// What you wrote as HTML. HTML typed into the text stays text.
pub fn html_of(md: &str) -> String {
    let events = Parser::new_ext(md, options()).map(|e| match e {
        Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
        // a single line break is a line break in a mail, as you typed it
        Event::SoftBreak => Event::HardBreak,
        e => e,
    });
    let mut out = String::new();
    pulldown_cmark::html::push_html(&mut out, events);
    out.replace("<blockquote>", "<blockquote style=\"margin:0 0 0 .8ex;border-left:2px solid #c9c4bc;padding-left:1.2ex;color:#5a5650\">")
        .replace("<img ", "<img style=\"max-width:100%;height:auto\" ")
        .replace("<a href=\"javascript:", "<a href=\"#")
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// What you wrote as plain text: Markdown is meant to read as it is, so
/// most of it stays; links get their address beside them and pictures a
/// note.
pub fn plain_of(md: &str) -> String {
    struct B {
        quote: usize,
        lead: String,
        item: bool,
        text: String,
    }
    let mut blocks: Vec<B> = Vec::new();
    let mut cur = String::new();
    let mut quote = 0usize;
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut lead = String::new();
    let mut in_item = false;
    let mut links: Vec<(String, usize)> = Vec::new();
    let mut image = false;
    let push = |blocks: &mut Vec<B>, cur: &mut String, lead: &mut String, quote: usize, item: bool| {
        if !cur.trim().is_empty() || !lead.is_empty() {
            blocks.push(B { quote, lead: std::mem::take(lead), item, text: std::mem::take(cur).trim_end().to_string() });
        }
        cur.clear();
    };
    for e in Parser::new_ext(md, options()) {
        match e {
            Event::Start(Tag::Paragraph) | Event::Start(Tag::Heading { .. }) | Event::Start(Tag::CodeBlock(_)) => {
                if !in_item {
                    cur.clear();
                }
            }
            Event::End(TagEnd::Paragraph) | Event::End(TagEnd::Heading(_)) | Event::End(TagEnd::CodeBlock) => {
                push(&mut blocks, &mut cur, &mut lead, quote, in_item);
            }
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::List(start)) => {
                if in_item {
                    push(&mut blocks, &mut cur, &mut lead, quote, true);
                }
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                in_item = true;
                let depth = lists.len().saturating_sub(1);
                let mark = match lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}. ");
                        *n += 1;
                        m
                    }
                    _ => "- ".to_string(),
                };
                lead = format!("{}{mark}", "  ".repeat(depth));
            }
            Event::End(TagEnd::Item) => {
                push(&mut blocks, &mut cur, &mut lead, quote, true);
                in_item = !lists.is_empty() && lists.len() > 1;
            }
            Event::Text(t) | Event::Code(t) => cur.push_str(&t),
            Event::SoftBreak | Event::HardBreak => cur.push('\n'),
            Event::Start(Tag::Link { dest_url, .. }) => links.push((dest_url.to_string(), cur.len())),
            Event::End(TagEnd::Link) => {
                if let Some((url, at)) = links.pop() {
                    let text = cur[at.min(cur.len())..].to_string();
                    let bare = url.trim_start_matches("mailto:");
                    if text.trim() != url && text.trim() != bare {
                        cur.push_str(&format!(" <{bare}>"));
                    }
                }
            }
            Event::Start(Tag::Image { .. }) => {
                image = true;
                cur.push_str("[picture: ");
            }
            Event::End(TagEnd::Image) => {
                if image {
                    cur.push(']');
                }
                image = false;
            }
            Event::Rule => {
                cur.push_str("----");
                push(&mut blocks, &mut cur, &mut lead, quote, false);
            }
            Event::Html(h) | Event::InlineHtml(h) => cur.push_str(&h),
            _ => {}
        }
    }
    push(&mut blocks, &mut cur, &mut lead, quote, false);
    let mut out = String::new();
    let mut prev_item = false;
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push_str(if prev_item && b.item { "\n" } else { "\n\n" });
        }
        let q = "> ".repeat(b.quote);
        let pad = " ".repeat(b.lead.chars().count());
        for (j, line) in b.text.lines().enumerate() {
            if j > 0 {
                out.push('\n');
            }
            out.push_str(&q);
            out.push_str(if j == 0 { &b.lead } else { &pad });
            out.push_str(line);
        }
        prev_item = b.item;
    }
    out
}

fn quote_html(q: &Quoted) -> String {
    let intro = esc_html(&q.intro).replace('\n', "<br>");
    let body = esc_html(&q.text).replace('\n', "<br>\n");
    if q.forward {
        format!("<div class=\"tubcal_forward\"><p style=\"color:#5a5650\">{intro}</p><div>{body}</div></div>")
    } else {
        format!(
            "<div class=\"tubcal_quote\"><p style=\"color:#5a5650\">{intro}</p><blockquote type=\"cite\" style=\"margin:0 0 0 .8ex;border-left:2px solid #c9c4bc;padding-left:1.2ex;color:#5a5650\">{body}</blockquote></div>"
        )
    }
}

fn quote_plain(q: &Quoted) -> String {
    if q.forward {
        format!("{}\n\n{}", q.intro, q.text)
    } else {
        format!("{}\n{}", q.intro, q.text.lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"))
    }
}

/// The HTML part, whole: what you wrote, your signature, the quote.
pub fn html_document(d: &Draft, signature: &str) -> String {
    let mut body = html_of(&d.text);
    if d.sign && !signature.trim().is_empty() {
        body.push_str(&format!("<div class=\"tubcal_signature\" style=\"color:#5a5650\">-- <br>{}</div>", esc_html(signature.trim()).replace('\n', "<br>")));
    }
    if let Some(q) = &d.quote {
        body.push_str("<br>");
        body.push_str(&quote_html(q));
    }
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body><div style=\"font-family:-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;font-size:15px;line-height:1.55;color:#1f1d1a\">{body}</div></body></html>"
    )
}

pub fn plain_document(d: &Draft, signature: &str) -> String {
    let mut out = plain_of(&d.text);
    if d.sign && !signature.trim().is_empty() {
        out.push_str("\n\n-- \n");
        out.push_str(signature.trim());
    }
    if let Some(q) = &d.quote {
        out.push_str("\n\n");
        out.push_str(&quote_plain(q));
    }
    out.push('\n');
    out
}

// ── the mail itself ─────────────────────────────────────────────────────────

pub struct Built {
    pub raw: Vec<u8>,
    pub from: String,
    pub rcpt: Vec<String>,
    pub msgid: String,
}

fn address(p: &Person) -> Address<'static> {
    let name = p.name.trim().to_string();
    Address::new_address(if name.is_empty() { None } else { Some(name) }, p.addr.trim().to_string())
}

fn list(v: &[Person]) -> Address<'static> {
    Address::new_list(v.iter().map(address).collect())
}

pub fn guess_mime(name: &str) -> String {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "json" => "application/json",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// A file from this computer, to attach.
pub fn attach_file(path: &std::path::Path) -> Result<Attach, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Can't read {} ({e}).", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} isn't a file.", path.display()));
    }
    let name = parse::safe_name(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    Ok(Attach { mime: guess_mime(&name), name, size: meta.len(), path: path.to_string_lossy().to_string(), ..Default::default() })
}

pub fn bytes_of(f: &Attach, db: &rusqlite::Connection) -> Result<Vec<u8>, String> {
    if !f.path.is_empty() {
        return std::fs::read(&f.path).map_err(|e| format!("{} can't be read any more ({e}).", f.name));
    }
    let raw = super::store::body(db, f.row).ok_or_else(|| format!("{} isn't here any more.", f.name))?;
    parse::part_bytes(&raw, f.part).ok_or_else(|| format!("{} isn't in the mail any more.", f.name))
}

/// The mail as it goes out. With `for_draft`, missing recipients are fine.
pub fn build(d: &Draft, a: &Account, db: &rusqlite::Connection, for_draft: bool) -> Result<Built, String> {
    let ident = a.identities().into_iter().find(|i| i.address.eq_ignore_ascii_case(&d.from)).unwrap_or_else(|| super::account::Identity { address: a.address.clone(), name: a.name.clone() });
    let from = Person { name: if ident.name.is_empty() { a.name.clone() } else { ident.name.clone() }, addr: ident.address.clone() };
    let rcpt = d.everyone();
    if !for_draft {
        if rcpt.is_empty() {
            return Err("Who is it to? Add an address.".into());
        }
        if let Some(bad) = rcpt.iter().find(|r| !super::account::plausible(r)) {
            return Err(format!("\"{bad}\" doesn't look like an address."));
        }
    }
    let domain = super::account::domain_of(&from.addr);
    let msgid = format!("{}@{}", new_id(), if domain.is_empty() { "tubcal.local".to_string() } else { domain });
    let mut m = MessageBuilder::new().from(address(&from)).subject(d.subject.trim().to_string()).message_id(msgid.clone()).date(crate::fmt::now());
    if !d.to.is_empty() {
        m = m.to(list(&d.to));
    }
    if !d.cc.is_empty() {
        m = m.cc(list(&d.cc));
    }
    // Bcc goes in a draft (so it isn't lost), never in what's sent
    if for_draft && !d.bcc.is_empty() {
        m = m.bcc(list(&d.bcc));
    }
    if !d.in_reply.is_empty() {
        m = m.in_reply_to(d.in_reply.clone());
    }
    if !d.refs.is_empty() {
        m = m.references(d.refs.clone());
    }
    let sig = a.signature.clone();
    m = m.text_body(plain_document(d, &sig));
    if !d.plain {
        m = m.html_body(html_document(d, &sig));
    }
    for f in &d.files {
        let bytes = bytes_of(f, db)?;
        if !f.cid.is_empty() && !d.plain && d.text.contains(&format!("cid:{}", f.cid)) {
            m = m.inline(f.mime.clone(), f.cid.clone(), bytes);
        } else {
            m = m.attachment(f.mime.clone(), f.name.clone(), bytes);
        }
    }
    let raw = m.write_to_vec().map_err(|e| format!("The mail couldn't be put together ({e})."))?;
    Ok(Built { raw, from: from.addr, rcpt, msgid })
}

/// Addresses typed or pasted in a line: "Anna <a@x.org>, b@y.org; …".
pub fn people_in(line: &str) -> Vec<Person> {
    let mut out = Vec::new();
    for part in split_addresses(line) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let (Some(a), Some(b)) = (p.rfind('<'), p.rfind('>')) {
            if a < b {
                let addr = p[a + 1..b].trim().to_string();
                let name = p[..a].trim().trim_matches('"').trim().to_string();
                out.push(Person { name, addr });
                continue;
            }
        }
        out.push(Person { name: String::new(), addr: p.trim_matches(['<', '>']).to_string() });
    }
    out
}

fn split_addresses(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut angle = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            '<' => {
                angle = true;
                cur.push(c);
            }
            '>' => {
                angle = false;
                cur.push(c);
            }
            ',' | ';' | '\n' if !quoted && !angle => out.push(std::mem::take(&mut cur)),
            ' ' if !quoted && !angle && cur.contains('@') && !cur.contains('<') && !cur.trim().is_empty() => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_reads_as_plain_text() {
        let md = "Hi **Anna**,\n\nSee [the plan](https://x.org/p) and write to [me](mailto:me@x.org).\n\n- one\n- two\n  - two and a half\n\n> quoted\n> lines\n\n![cat](cid:c1)";
        let p = plain_of(md);
        assert!(p.starts_with("Hi Anna,\n\nSee the plan <https://x.org/p> and write to me <me@x.org>."), "{p}");
        assert!(p.contains("- one\n- two\n  - two and a half"), "{p}");
        assert!(p.contains("> quoted\n> lines"), "{p}");
        assert!(p.contains("[picture: cat]"), "{p}");
        let h = html_of(md);
        assert!(h.contains("<strong>Anna</strong>"));
        assert!(h.contains("blockquote style="));
        assert!(html_of("<script>alert(1)</script>").contains("&lt;script&gt;"));
    }

    #[test]
    fn replies_go_to_the_right_people() {
        let a = Account { id: "a".into(), address: "me@x.org".into(), name: "Me".into(), ..Default::default() };
        let m = Msg {
            id: 7,
            msgid: "m1@x".into(),
            refs: "r0@x".into(),
            subject: "Lunch".into(),
            from: Person { name: "Anna".into(), addr: "anna@x.org".into() },
            to: vec![Person { name: "Me".into(), addr: "ME@x.org".into() }, Person { name: "Ben".into(), addr: "ben@x.org".into() }],
            cc: vec![Person { name: "Cy".into(), addr: "cy@x.org".into() }],
            ..Default::default()
        };
        let r = reply(&a, &m, Some(b"Subject: Lunch\r\n\r\nFriday?\r\n"), true);
        assert_eq!(r.subject, "Re: Lunch");
        assert_eq!(r.to[0].addr, "anna@x.org");
        assert_eq!(r.cc.iter().map(|p| p.addr.as_str()).collect::<Vec<_>>(), vec!["ben@x.org", "cy@x.org"]);
        assert_eq!(r.refs, vec!["r0@x", "m1@x"]);
        assert_eq!(r.quote.as_ref().unwrap().text, "Friday?");
        assert_eq!(re("RE: Lunch", "Re:"), "RE: Lunch");
        assert_eq!(forward(&a, &m, None).subject, "Fwd: Lunch");
    }

    #[test]
    fn mail_is_built_with_both_parts_and_no_bcc() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let a = Account { id: "a".into(), address: "me@x.org".into(), name: "Me Here".into(), signature: "Me".into(), ..Default::default() };
        let mut d = Draft::blank(&a);
        d.to = people_in("Anna Sato <anna@x.org>, ben@x.org");
        d.bcc = people_in("secret@x.org");
        d.subject = "Tea".into();
        d.text = "Shall we have *tea*?".into();
        let b = build(&d, &a, &db, false).unwrap();
        let raw = String::from_utf8_lossy(&b.raw).to_string();
        assert!(raw.contains("text/plain") && raw.contains("text/html"));
        assert!(!raw.to_ascii_lowercase().contains("bcc:"));
        assert!(b.rcpt.contains(&"secret@x.org".to_string()));
        let back = parse::letter(&b.raw);
        assert_eq!(back.head.to.len(), 2);
        assert_eq!(back.head.to[0].name, "Anna Sato");
        let text = back.text.unwrap().replace("\r\n", "\n");
        assert!(text.contains("Shall we have tea?\n\n-- \nMe"), "{text:?}");
        d.plain = true;
        let raw = String::from_utf8_lossy(&build(&d, &a, &db, false).unwrap().raw).to_string();
        assert!(!raw.contains("text/html"));
        d.to.clear();
        d.bcc.clear();
        assert!(build(&d, &a, &db, false).is_err());
    }

    #[test]
    fn addresses_in_a_line() {
        let p = people_in("\"Sato, Anna\" <anna@x.org>; ben@x.org cy@x.org");
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].name, "Sato, Anna");
        assert_eq!(p[2].addr, "cy@x.org");
    }
}

//! A mail, read: its headers (who, to whom, about what, in answer to what,
//! from which list), its words (plain or HTML), and what came with it.

use crate::blocks::{self, Block, MailOpts, esc, link_target};
use mail_parser::{Address, HeaderValue, Message, MessageParser, MimeHeaders, PartType};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Person {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub addr: String,
}

impl Person {
    /// The name, else the address's own part ("anna" of anna@…).
    pub fn short(&self) -> String {
        let n = self.name.trim();
        if !n.is_empty() {
            // "Sato, Anna" reads as Anna
            if let Some((last, first)) = n.split_once(", ") {
                if !first.contains(' ') && !last.contains(' ') {
                    return first.to_string();
                }
            }
            // a person's first name; a name that isn't one ("The Weekly
            // Garden", "GitHub Team", "Ville de Paris") stays whole
            let words: Vec<&str> = n.split_whitespace().collect();
            let first = words.first().copied().unwrap_or(n);
            let article = ["the", "a", "an", "le", "la", "les", "der", "die", "das", "el", "il", "de"].contains(&first.to_lowercase().as_str());
            let made = words.iter().any(|w| ["team", "news", "newsletter", "support", "inc", "inc.", "ltd", "gmbh", "club", "service", "services", "notifications", "updates", "weekly", "daily"].contains(&w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string().as_str()));
            if article || made || words.len() > 3 || first.chars().any(|c| c.is_ascii_digit()) {
                return n.to_string();
            }
            return first.to_string();
        }
        self.addr.split('@').next().unwrap_or(&self.addr).to_string()
    }

    pub fn full(&self) -> String {
        if self.name.trim().is_empty() { self.addr.clone() } else { self.name.trim().to_string() }
    }

    /// As it goes in a header line: Name <addr>.
    pub fn header(&self) -> String {
        if self.name.trim().is_empty() { self.addr.clone() } else { format!("{} <{}>", self.name.trim(), self.addr) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Head {
    pub msgid: String,
    pub in_reply: String,
    pub refs: Vec<String>,
    pub subject: String,
    pub from: Person,
    pub reply_to: Vec<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub date: i64,
    pub list_id: String,
    pub list_post: String,
    /// List-Unsubscribe's addresses (mailto: and https:).
    pub unsub: Vec<String>,
    /// List-Unsubscribe-Post: One-Click: one POST unsubscribes.
    pub unsub_post: bool,
    pub precedence: String,
    pub auto_submitted: String,
    /// The marks bulk senders put on what they send (Feedback-ID, campaign
    /// ids, a mailing service's mailer).
    pub bulk: bool,
    /// GitHub, GitLab and the like say why they wrote.
    pub notice: bool,
}

pub fn parser() -> MessageParser {
    MessageParser::default()
}

fn people(v: Option<&Address>) -> Vec<Person> {
    let Some(a) = v else { return Vec::new() };
    a.iter()
        .filter_map(|x| {
            let addr = x.address.as_deref()?.trim().to_string();
            if !addr.contains('@') {
                return None;
            }
            let name = x.name.as_deref().unwrap_or("").trim().trim_matches(['"', '\'']).trim().to_string();
            let name = if name.eq_ignore_ascii_case(&addr) { String::new() } else { name };
            Some(Person { name, addr })
        })
        .collect()
}

fn ids(v: &HeaderValue) -> Vec<String> {
    match v {
        HeaderValue::Text(t) => vec![clean_id(t)],
        HeaderValue::TextList(l) => l.iter().map(|t| clean_id(t)).collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect()
}

pub fn clean_id(s: &str) -> String {
    s.trim().trim_start_matches('<').trim_end_matches('>').trim().to_string()
}

/// `<mailto:a@b>, <https://…>`: the addresses inside the brackets.
fn bracketed(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(a) = rest.find('<') {
        let Some(b) = rest[a..].find('>') else { break };
        let inner: String = rest[a + 1..a + b].chars().filter(|c| !c.is_whitespace()).collect();
        if inner.starts_with("mailto:") || inner.starts_with("https://") || inner.starts_with("http://") {
            out.push(inner);
        }
        rest = &rest[a + b + 1..];
    }
    out
}

fn raw_header<'a>(m: &'a Message, name: &str) -> String {
    m.header_raw(name).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

pub fn head_of(m: &Message) -> Head {
    let from = people(m.from()).into_iter().next().or_else(|| people(m.sender()).into_iter().next()).unwrap_or_default();
    let refs = ids(m.references());
    let in_reply = ids(m.in_reply_to()).into_iter().next().unwrap_or_default();
    let low = |s: String| s.to_ascii_lowercase();
    let mailer = low(raw_header(m, "X-Mailer"));
    let bulk = m.header_raw("Feedback-ID").is_some()
        || m.header_raw("X-Campaign").is_some()
        || m.header_raw("X-CampaignID").is_some()
        || m.header_raw("X-Mailchimp-Campaign").is_some()
        || m.header_raw("X-MC-User").is_some()
        || m.header_raw("X-SG-EID").is_some()
        || m.header_raw("X-CSA-Complaints").is_some()
        || ["mailchimp", "sendgrid", "mailgun", "sendinblue", "brevo", "campaign", "substack", "hubspot", "klaviyo", "constant contact", "beehiiv", "convertkit", "buttondown", "ghost"]
            .iter()
            .any(|w| mailer.contains(w));
    let notice = ["X-GitHub-Reason", "X-GitLab-Project", "X-Gitlab-NotificationReason", "X-Bugzilla-Reason", "X-Redmine-Project", "X-Jenkins-Job", "X-Discourse-Post-Id", "X-Linkedin-Class"]
        .iter()
        .any(|h| m.header_raw(*h).is_some());
    Head {
        msgid: m.message_id().map(clean_id).unwrap_or_default(),
        in_reply,
        refs,
        subject: m.subject().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "),
        from,
        reply_to: people(m.reply_to()),
        to: people(m.to()),
        cc: people(m.cc()),
        date: m.date().map(|d| d.to_timestamp()).unwrap_or(0),
        list_id: raw_header(m, "List-Id"),
        list_post: raw_header(m, "List-Post"),
        unsub: bracketed(&raw_header(m, "List-Unsubscribe")),
        unsub_post: low(raw_header(m, "List-Unsubscribe-Post")).contains("one-click"),
        precedence: low(raw_header(m, "Precedence")),
        auto_submitted: low(raw_header(m, "Auto-Submitted")),
        bulk,
        notice,
    }
}

pub fn head(raw: &[u8]) -> Head {
    parser().parse_headers(raw).map(|m| head_of(&m)).unwrap_or_default()
}

// ── the inbox's three piles ─────────────────────────────────────────────────

pub const PEOPLE: i64 = 0;
pub const NEWS: i64 = 1;
pub const NOTICES: i64 = 2;

fn machine_name(addr: &str) -> bool {
    let local = addr.split('@').next().unwrap_or("").to_ascii_lowercase();
    let local = local.split('+').next().unwrap_or("");
    let words = [
        "noreply", "no-reply", "no_reply", "donotreply", "do-not-reply", "do_not_reply", "notification", "notifications", "notify", "alert", "alerts",
        "mailer-daemon", "postmaster", "bounce", "bounces", "automated", "auto-confirm", "account", "accounts", "security", "billing", "receipts", "receipt",
        "orders", "order", "invoice", "invoices", "verify", "verification", "updates", "system", "admin", "calendar-notification", "reminders", "reminder",
        "shipping", "tracking", "service", "info-noreply",
    ];
    words.contains(&local)
        || local.starts_with("noreply")
        || local.starts_with("no-reply")
        || local.starts_with("donotreply")
        || local.ends_with("-noreply")
        || local.ends_with("_noreply")
        || local.starts_with("notification")
        || local.starts_with("bounce")
}

/// People, Newsletters or Notifications, from the mail's own headers. A
/// discussion list (where people write to each other) is people.
pub fn pile(h: &Head) -> i64 {
    let auto = !h.auto_submitted.is_empty() && h.auto_submitted != "no";
    let discussion = !h.list_post.is_empty() && !h.list_post.eq_ignore_ascii_case("NO") && !h.list_post.to_ascii_lowercase().contains("<no>");
    if discussion && !h.bulk && !machine_name(&h.from.addr) {
        return PEOPLE;
    }
    if auto || h.notice || machine_name(&h.from.addr) || h.precedence == "auto_reply" {
        return NOTICES;
    }
    if !h.unsub.is_empty() || h.bulk || h.precedence == "bulk" || h.precedence == "list" || !h.list_id.is_empty() {
        return NEWS;
    }
    PEOPLE
}

// ── the whole mail ──────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default)]
pub struct FilePart {
    /// The part's number in the parsed message.
    pub part: usize,
    pub name: String,
    pub mime: String,
    pub size: usize,
    pub cid: String,
    /// Shown in the words (a picture the HTML points at).
    pub inline: bool,
}

#[derive(Default)]
pub struct Letter {
    pub head: Head,
    pub text: Option<String>,
    pub html: Option<String>,
    pub flowed: bool,
    pub files: Vec<FilePart>,
    /// An invitation's summary, from a text/calendar part.
    pub invite: Option<Invite>,
}

#[derive(Clone, Debug, Default)]
pub struct Invite {
    pub summary: String,
    pub when: i64,
    pub place: String,
    pub method: String,
    /// The calendar file itself.
    pub ics: String,
}

fn mime_of(p: &mail_parser::MessagePart) -> String {
    p.content_type()
        .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")).to_ascii_lowercase())
        .unwrap_or_else(|| "application/octet-stream".into())
}

pub fn letter(raw: &[u8]) -> Letter {
    let Some(m) = parser().parse(raw) else { return Letter::default() };
    let head = head_of(&m);
    let mut text = None;
    let mut html = None;
    let mut flowed = false;
    for id in &m.text_body {
        if let Some(p) = m.parts.get(*id as usize) {
            if let PartType::Text(t) = &p.body {
                if text.is_none() {
                    flowed = p.content_type().and_then(|c| c.attribute("format")).is_some_and(|f| f.eq_ignore_ascii_case("flowed"));
                    text = Some(t.to_string());
                } else if let Some(x) = text.as_mut() {
                    x.push_str("\n\n");
                    x.push_str(t);
                }
            }
        }
    }
    for id in &m.html_body {
        if let Some(p) = m.parts.get(*id as usize) {
            if let PartType::Html(t) = &p.body {
                if html.is_none() {
                    html = Some(t.to_string());
                }
            }
        }
    }
    let mut files = Vec::new();
    let mut invite = None;
    for id in &m.attachments {
        let Some(p) = m.parts.get(*id as usize) else { continue };
        let mime = mime_of(p);
        if mime == "text/calendar" || mime == "application/ics" {
            if let Some(t) = p.text_contents() {
                invite = invite.or_else(|| ics(t));
            }
        }
        let cid = p.content_id().map(clean_id).unwrap_or_default();
        let inline = !cid.is_empty() && html.as_deref().is_some_and(|h| h.contains(&format!("cid:{cid}")));
        let name = p
            .attachment_name()
            .map(str::to_string)
            .or_else(|| if let PartType::Message(inner) = &p.body { Some(format!("{}.eml", inner.subject().unwrap_or("Attached mail"))) } else { None })
            .unwrap_or_else(|| default_name(&mime));
        files.push(FilePart { part: *id as usize, name: safe_name(&name), mime, size: p.contents().len(), cid, inline });
    }
    // a calendar part sent as the body itself
    if invite.is_none() {
        for p in &m.parts {
            if mime_of(p) == "text/calendar" {
                if let Some(t) = p.text_contents() {
                    invite = ics(t);
                    break;
                }
            }
        }
    }
    Letter { head, text, html, flowed, files, invite }
}

fn default_name(mime: &str) -> String {
    let ext = match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "application/pdf" => "pdf",
        "text/calendar" => "ics",
        "message/rfc822" => "eml",
        "text/plain" => "txt",
        "text/html" => "html",
        _ => "bin",
    };
    format!("attachment.{ext}")
}

/// A name safe to save under: no folders, no control characters, no dots
/// to start.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base.chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let name = cleaned.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if name.is_empty() {
        return "attachment".into();
    }
    // Keep the extension visible and intact for the save-only check, even
    // when the original has a very long or multibyte filename.
    let suffix = name.rfind('.').map(|i| &name[i..]).unwrap_or("");
    if suffix.len() > 180 {
        return "attachment".into();
    }
    let stem = &name[..name.len() - suffix.len()];
    let short = &stem[..stem.floor_char_boundary(180 - suffix.len())];
    let first = short.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let reserved = matches!(first.as_str(), "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$")
        || first.strip_prefix("COM").or_else(|| first.strip_prefix("LPT")).is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    format!("{}{suffix}", if reserved || short.is_empty() { "attachment" } else { short })
}

/// The bytes of one part (an attachment, an inline picture).
pub fn part_bytes(raw: &[u8], part: usize) -> Option<Vec<u8>> {
    let m = parser().parse(raw)?;
    let p = m.parts.get(part)?;
    if let PartType::Message(inner) = &p.body {
        return Some(inner.raw_message().to_vec());
    }
    Some(p.contents().to_vec())
}

/// The first event of an iCalendar text: what, when, where.
fn ics(t: &str) -> Option<Invite> {
    // unfold continuation lines first
    let mut lines: Vec<String> = Vec::new();
    for l in t.lines() {
        if (l.starts_with(' ') || l.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&l[1..]);
        } else {
            lines.push(l.to_string());
        }
    }
    let mut inv = Invite { ics: if t.len() < 1_000_000 { t.to_string() } else { String::new() }, ..Default::default() };
    let mut in_event = false;
    for l in lines {
        let (k, v) = match l.split_once(':') {
            Some(x) => x,
            None => continue,
        };
        let key = k.split(';').next().unwrap_or(k).to_ascii_uppercase();
        match key.as_str() {
            "METHOD" => inv.method = v.trim().to_string(),
            "BEGIN" if v.trim().eq_ignore_ascii_case("VEVENT") => in_event = true,
            "END" if v.trim().eq_ignore_ascii_case("VEVENT") => break,
            "SUMMARY" if in_event => inv.summary = v.replace("\\,", ",").replace("\\n", " ").trim().to_string(),
            "LOCATION" if in_event => inv.place = v.replace("\\,", ",").replace("\\n", " ").trim().to_string(),
            "DTSTART" if in_event => inv.when = ics_time(v.trim(), k),
            _ => {}
        }
    }
    (in_event || !inv.summary.is_empty()).then_some(inv)
}

fn ics_time(v: &str, key: &str) -> i64 {
    use chrono::{NaiveDate, NaiveDateTime, TimeZone};
    if v.len() == 8 {
        return NaiveDate::parse_from_str(v, "%Y%m%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)).and_then(|d| chrono::Local.from_local_datetime(&d).single()).map(|d| d.timestamp()).unwrap_or(0);
    }
    let utc = v.ends_with('Z');
    let Ok(n) = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S") else { return 0 };
    if utc {
        return chrono::Utc.from_utc_datetime(&n).timestamp();
    }
    // a TZID we can't look up is read as this computer's own time
    let _ = key;
    chrono::Local.from_local_datetime(&n).single().map(|d| d.timestamp()).unwrap_or(0)
}

// ── the words, for the reader ───────────────────────────────────────────────

/// What the reader shows: the mail's words, and (folded away) the earlier
/// mail a reply quotes, and the sign-off.
#[derive(Default, Debug)]
pub struct Words {
    pub blocks: Vec<Block>,
    pub earlier: Vec<Block>,
    pub signature: String,
    /// Pictures on the web the HTML would load.
    pub remote: usize,
}

/// `cids`: inline pictures, by Content-ID, as the addresses the app draws
/// them from. `formatted`: the HTML when there is some.
pub fn words(l: &Letter, cids: std::collections::HashMap<String, String>, formatted: bool) -> Words {
    if formatted {
        if let Some(h) = &l.html {
            let (blocks, earlier) = blocks::from_mail(h, MailOpts { cids: cids.clone() });
            let remote = blocks.iter().chain(earlier.iter()).filter(|b| matches!(b, Block::Picture { url, .. } if url.starts_with("http"))).count();
            if !blocks.is_empty() || l.text.is_none() {
                return Words { blocks, earlier, signature: String::new(), remote };
            }
        }
    }
    match &l.text {
        Some(t) => plain_words(t, l.flowed),
        None => match &l.html {
            Some(h) => {
                let (blocks, earlier) = blocks::from_mail(h, MailOpts { cids });
                Words { blocks, earlier, ..Default::default() }
            }
            None => Words::default(),
        },
    }
}

/// Addresses and links inside plain words, as Markdown links; everything
/// else escaped.
pub fn linked(text: &str) -> String {
    let mut out = String::new();
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let trimmed = word.trim_end_matches(['.', ',', ';', ':', ')', '!', '?', '"', '\'']);
        let tail = &word[trimmed.len()..];
        let core = trimmed.trim_start_matches(['(', '<', '"', '\'']);
        let lead = &trimmed[..trimmed.len() - core.len()];
        let core = core.trim_end_matches('>');
        let tail2 = &trimmed[lead.len() + core.len()..];
        let is_web = (core.starts_with("https://") || core.starts_with("http://")) && core.len() > 10;
        let is_mail = !is_web && super::account::plausible(core) && !core.contains('/');
        if is_web || is_mail {
            let target = if is_mail { format!("mailto:{core}") } else { core.to_string() };
            out.push_str(&esc(lead));
            out.push_str(&format!("[{}]({})", esc(core), link_target(&target)));
            out.push_str(&esc(tail2));
            out.push_str(&esc(tail));
        } else {
            out.push_str(&esc(word));
        }
    }
    out
}

fn is_wrote_line(l: &str) -> bool {
    let t = l.trim().to_ascii_lowercase();
    (t.ends_with("wrote:") || t.ends_with("schrieb:") || t.ends_with("a écrit :") || t.ends_with("a écrit:") || t.ends_with("escribió:") || t.ends_with("scritto:"))
        && t.len() < 220
        || t.starts_with("-----original message-----")
        || t.starts_with("________________________________")
}

fn list_item(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with("- ") || t.starts_with("* ") || t.starts_with("• ") || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_digit()))
}

/// Plain text as blocks: paragraphs, quotes (">"), the signature after
/// "-- ", and the earlier mail a reply quotes at its end, folded.
pub fn plain_words(text: &str, flowed: bool) -> Words {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.lines().collect();
    // the earlier mail: the quote at the end, from the "… wrote:" line
    let mut cut = lines.len();
    let mut j = lines.len();
    while j > 0 && (lines[j - 1].trim().is_empty() || lines[j - 1].starts_with('>')) {
        j -= 1;
    }
    let quoted_tail = lines[j..].iter().any(|l| l.starts_with('>'));
    if quoted_tail {
        cut = j;
        if j > 0 && is_wrote_line(lines[j - 1]) {
            cut = j - 1;
        } else if j > 1 && lines[j - 1].trim().is_empty() && is_wrote_line(lines[j - 2]) {
            cut = j - 2;
        }
    } else if let Some(at) = lines.iter().position(|l| l.trim().to_ascii_lowercase().starts_with("-----original message-----")) {
        cut = at;
    }
    let (mine, earlier) = lines.split_at(cut);
    let mut mine: Vec<&str> = mine.to_vec();
    // the signature: from the last "-- " line on (a sign-off: not too long,
    // and no quoted mail after it)
    let mut signature = String::new();
    if let Some(at) = mine.iter().rposition(|l| *l == "-- " || *l == "--") {
        if mine.len() - at <= 14 && !mine[at..].iter().any(|l| l.starts_with('>')) {
            signature = mine[at + 1..].join("\n").trim().to_string();
            mine.truncate(at);
        }
    }
    Words { blocks: plain_blocks(&mine, flowed), earlier: plain_blocks(earlier, flowed), signature, remote: 0 }
}

fn plain_blocks(lines: &[&str], flowed: bool) -> Vec<Block> {
    let mut out = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut quote: Vec<String> = Vec::new();
    let flush_para = |para: &mut Vec<String>, out: &mut Vec<Block>| {
        if para.is_empty() {
            return;
        }
        let plain = para.join("\n");
        let md = para.iter().map(|l| linked(l)).collect::<Vec<_>>().join("\n");
        if !plain.trim().is_empty() {
            out.push(Block::Text { md, plain });
        }
        para.clear();
    };
    let flush_quote = |quote: &mut Vec<String>, out: &mut Vec<Block>| {
        if quote.is_empty() {
            return;
        }
        let ws: Vec<&str> = quote.iter().map(|s| s.as_str()).collect();
        let inner = plain_blocks(&ws, false);
        let plain = inner.iter().filter_map(|b| if let Block::Text { plain, .. } | Block::Quote { plain, .. } = b { Some(plain.clone()) } else { None }).collect::<Vec<_>>().join("\n\n");
        let md = inner.iter().filter_map(|b| if let Block::Text { md, .. } | Block::Quote { md, .. } = b { Some(md.clone()) } else { None }).collect::<Vec<_>>().join("\n\n");
        if !plain.trim().is_empty() {
            out.push(Block::Quote { md, plain });
        }
        quote.clear();
    };
    for raw in lines {
        let l = raw.trim_end_matches('\r');
        if let Some(q) = l.strip_prefix('>') {
            flush_para(&mut para, &mut out);
            quote.push(q.strip_prefix(' ').unwrap_or(q).to_string());
            continue;
        }
        flush_quote(&mut quote, &mut out);
        if l.trim().is_empty() {
            flush_para(&mut para, &mut out);
            continue;
        }
        // a soft break (format=flowed's trailing space, or a hard wrap at
        // the usual width before an ordinary word) joins the lines again
        if let Some(prev) = para.last_mut() {
            let soft = if flowed {
                prev.ends_with(' ')
            } else {
                let n = prev.chars().count();
                (60..=80).contains(&n) && !list_item(l) && !l.starts_with(' ') && !prev.ends_with(':')
            };
            if soft {
                let p = prev.trim_end().to_string();
                *prev = format!("{p} {}", l.trim_start());
                continue;
            }
        }
        para.push(l.to_string());
    }
    flush_para(&mut para, &mut out);
    flush_quote(&mut quote, &mut out);
    out
}

/// A short line of what a mail says, for the list: its own words, not the
/// mail it quotes.
pub fn snippet(l: &Letter) -> String {
    let words = match &l.text {
        Some(t) => plain_words(t, l.flowed).blocks.iter().filter_map(|b| if let Block::Text { plain, .. } = b { Some(plain.clone()) } else { None }).collect::<Vec<_>>().join(" "),
        None => l.html.as_deref().map(html_text).unwrap_or_default(),
    };
    let squashed: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
    squashed.chars().take(220).collect()
}

/// An HTML mail's words, without its markup or its hidden parts' styles.
pub fn html_text(html: &str) -> String {
    let doc = dom_query::Document::from(html);
    doc.select("style, script, head, title").remove();
    let t = doc.select("body").text();
    let t = if t.trim().is_empty() { doc.root().text() } else { t };
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Everything a search should find in a mail.
pub fn search_text(l: &Letter) -> String {
    let mut s = String::new();
    if let Some(t) = &l.text {
        s.push_str(t);
    } else if let Some(h) = &l.html {
        s.push_str(&html_text(h));
    }
    for f in &l.files {
        s.push(' ');
        s.push_str(&f.name);
    }
    s.chars().take(60_000).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_names_preserve_the_real_extension() {
        assert_eq!(safe_name("../NUL.txt"), "attachment.txt");
        assert_eq!(safe_name("a/.. .."), "attachment");
        assert_eq!(safe_name("réunion.pdf"), "réunion.pdf");
        assert_eq!(safe_name("a\u{202e}b.CMD. "), "ab.CMD");
        let long = safe_name(&format!("{}.exe", "雨".repeat(200)));
        assert!(long.len() <= 180 && long.ends_with(".exe"));
    }

    #[test]
    fn short_names() {
        let p = |n: &str| Person { name: n.into(), addr: "x@y.z".into() }.short();
        assert_eq!(p("Anna Lindqvist"), "Anna");
        assert_eq!(p("Sato, Anna"), "Anna");
        assert_eq!(p("The Weekly Garden"), "The Weekly Garden");
        assert_eq!(p("GitHub Team"), "GitHub Team");
        assert_eq!(p(""), "x");
    }

    #[test]
    fn signature_before_the_quote() {
        let w = plain_words("Eleven is fine.\n\n-- \nAnna\nGarden club\n\nOn Thursday you wrote:\n> Eleven?\n", false);
        assert_eq!(w.signature, "Anna\nGarden club");
        assert_eq!(w.blocks.len(), 1);
        assert!(!w.earlier.is_empty());
    }

    const NEWSLETTER: &[u8] = b"From: The Weekly <news@weekly.example>\r\nTo: me@x.org\r\nSubject: Issue 12\r\nMessage-ID: <abc@weekly.example>\r\nList-Unsubscribe: <mailto:u@weekly.example?subject=stop>, <https://weekly.example/u/1>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\nDate: Tue, 15 Dec 2026 09:00:00 +0000\r\nContent-Type: text/plain\r\n\r\nHello\r\n";

    #[test]
    fn heads_and_piles() {
        let h = head(NEWSLETTER);
        assert_eq!(h.msgid, "abc@weekly.example");
        assert_eq!(h.from.name, "The Weekly");
        assert_eq!(h.unsub, vec!["mailto:u@weekly.example?subject=stop", "https://weekly.example/u/1"]);
        assert!(h.unsub_post);
        assert_eq!(pile(&h), NEWS);
        let gh = head(b"From: GitHub <notifications@github.com>\r\nList-Unsubscribe: <https://github.com/x>\r\nX-GitHub-Reason: mention\r\nSubject: x\r\n\r\n");
        assert_eq!(pile(&gh), NOTICES);
        let anna = head(b"From: Anna <anna@x.org>\r\nTo: me@x.org\r\nSubject: lunch?\r\nIn-Reply-To: <a@x>\r\nReferences: <root@x> <a@x>\r\n\r\n");
        assert_eq!(pile(&anna), PEOPLE);
        assert_eq!(anna.refs, vec!["root@x", "a@x"]);
        assert_eq!(anna.in_reply, "a@x");
        let list = head(b"From: Ben <ben@x.org>\r\nList-Id: <dev.lists.x.org>\r\nList-Post: <mailto:dev@lists.x.org>\r\nList-Unsubscribe: <mailto:x>\r\n\r\n");
        assert_eq!(pile(&list), PEOPLE);
    }

    #[test]
    fn plain_text_quotes_and_signature() {
        let t = "Hi Anna,\n\nYes, Friday works.\n\nBen\n-- \nBen Sato\nPhone 123\n";
        let w = plain_words(t, false);
        assert_eq!(w.signature, "Ben Sato\nPhone 123");
        assert_eq!(w.blocks.len(), 3);
        let r = "Sounds good.\n\nOn Mon, 14 Dec 2026, Anna <a@x.org> wrote:\n> Friday?\n> Or Saturday.\n";
        let w = plain_words(r, false);
        assert_eq!(w.blocks.len(), 1);
        assert!(matches!(&w.earlier[0], Block::Text { plain, .. } if plain.ends_with("wrote:")));
        assert!(matches!(&w.earlier[1], Block::Quote { plain, .. } if plain == "Friday?\nOr Saturday."));
    }

    #[test]
    fn interleaved_quotes_stay() {
        let t = "> Can you come?\nYes.\n> And bring a cake?\nOf course.\n";
        let w = plain_words(t, false);
        assert!(w.earlier.is_empty());
        assert_eq!(w.blocks.len(), 4);
    }

    #[test]
    fn links_in_plain_words() {
        let md = linked("See https://example.org/a?b=1. Or write to anna@x.org, thanks (really)");
        assert!(md.contains("](https://example.org/a?b=1)\\. Or"), "{md}");
        assert!(md.contains("](mailto:anna@x.org), thanks"), "{md}");
        #[cfg(not(phone))]
        assert!(slint::StyledText::from_markdown(&md).is_ok());
    }

    #[test]
    fn hard_wrapped_lines_join() {
        let t = "This is a line that was wrapped by the mailer at about seventy\ncharacters wide, as plain mail is.\n\n- a list\n- stays";
        let w = plain_words(t, false);
        assert!(matches!(&w.blocks[0], Block::Text { plain, .. } if !plain.contains('\n')));
        assert!(matches!(&w.blocks[1], Block::Text { plain, .. } if plain.contains('\n')));
    }

    #[test]
    fn letters_with_files_and_invites() {
        let raw = b"From: a@x.org\r\nTo: b@x.org\r\nSubject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=XX\r\n\r\n--XX\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n--XX\r\nContent-Type: application/pdf; name=\"../../etc/report.pdf\"\r\nContent-Disposition: attachment; filename=\"../../etc/report.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0x\r\n--XX\r\nContent-Type: text/calendar; method=REQUEST\r\n\r\nBEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nSUMMARY:Tea\\, at four\r\nDTSTART:20261220T160000Z\r\nLOCATION:The garden\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n--XX--\r\n";
        let l = letter(raw);
        assert_eq!(l.text.as_deref().map(str::trim), Some("See attached."));
        let pdf = l.files.iter().find(|f| f.mime == "application/pdf").unwrap();
        assert_eq!(pdf.name, "report.pdf");
        assert_eq!(part_bytes(raw, pdf.part).unwrap(), b"%PDF-1");
        let inv = l.invite.unwrap();
        assert_eq!(inv.summary, "Tea, at four");
        assert_eq!(inv.place, "The garden");
        assert_eq!(inv.when, 1797782400);
        assert_eq!(snippet(&letter(raw)), "See attached.");
    }
}

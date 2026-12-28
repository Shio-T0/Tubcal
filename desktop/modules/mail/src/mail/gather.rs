//! What the Mail room works out that isn't tied to a window: your choices, the
//! boxes, how a line reads, times to snooze until, what a draft becomes, and an
//! account from its form. The phone's Mail (android/native/mail) uses this file too.

use super::account::{self, Account, Identity, Kind, Security, Server};
use super::compose::{self, Draft, Quoted};
use super::net::MailError;
use super::parse::{self, Person};
use super::store::{self, Conv, Msg};
use super::work::{self, Job};
use super::{imap, smtp};
use crate::blocks::{self, Block, MailOpts};
use crate::{fmt, local};
use serde_json::Value;
use std::collections::HashMap;

// ── your choices ──────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct Prefs {
    /// What's kept here: 3m | 1y | all | open (only what you open).
    pub keep: String,
    /// push | 5 | 15 | 60
    pub check: String,
    /// Pictures from the web in a mail: ask | always.
    pub pictures: String,
    /// Show mail as it was laid out (HTML), else its plain words.
    pub formatted: bool,
    /// The inbox in three: People, Newsletters, Notifications.
    pub piles: bool,
    pub mark_read: bool,
    /// After archiving or deleting: next | list.
    pub after: String,
    pub undo_send: i64,
    pub quote: bool,
    pub plain_default: bool,
    pub drafts_on_server: bool,
    /// people | all | none
    pub notify: String,
    pub notify_words: bool,
    pub text_size: i32,
}

pub fn prefs() -> Prefs {
    let v = local::get("mail");
    let s = |k: &str, ok: &[&str], d: &str| v.get(k).and_then(Value::as_str).filter(|x| ok.contains(x)).unwrap_or(d).to_string();
    let b = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
    Prefs {
        keep: s("keep", &["3m", "1y", "all", "open"], "3m"),
        check: s("check", &["push", "5", "15", "60"], "push"),
        pictures: s("pictures", &["ask", "always"], "ask"),
        formatted: b("formatted", true),
        piles: b("piles", true),
        mark_read: b("mark_read", true),
        after: s("after", &["next", "list"], "next"),
        undo_send: v.get("undo_send").and_then(Value::as_i64).filter(|n| [0, 5, 10, 20, 30].contains(n)).unwrap_or(10),
        quote: b("quote", true),
        plain_default: b("plain_default", false),
        drafts_on_server: b("drafts_on_server", true),
        notify: s("notify", &["people", "all", "none"], "people"),
        notify_words: b("notify_words", true),
        text_size: v.get("text_size").and_then(Value::as_i64).map(|n| n.clamp(0, 2) as i32).unwrap_or(1),
    }
}

pub fn plan_of(p: &Prefs) -> work::Plan {
    let days = match p.keep.as_str() {
        "1y" => 366,
        "all" => 0,
        _ => 92,
    };
    let (every, push) = match p.check.as_str() {
        "push" => (15, true),
        n => (n.parse().unwrap_or(10), false),
    };
    work::Plan { days, bodies: p.keep != "open", every, push }
}

// ── boxes and folders ─────────────────────────────────────────────────────────

/// The folders a box stands for, account by account.
pub fn box_folders(db: &rusqlite::Connection, accounts: &[Account], key: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(rest) = key.strip_prefix("folder:") {
        if let Some((a, p)) = rest.split_once('\u{1f}') {
            if accounts.iter().any(|x| x.id == a) {
                out.push((a.to_string(), p.to_string()));
            }
        }
        return out;
    }
    for a in accounts {
        let fs = store::folders(db, &a.id);
        let pick = |role: &str| fs.iter().find(|f| f.role == role).map(|f| f.path.clone());
        let path = match key {
            "inbox" => pick("inbox").or_else(|| Some("INBOX".into())),
            "sent" => pick("sent"),
            "drafts" => pick("drafts"),
            "archive" => pick("archive").or_else(|| pick("all")),
            "junk" => pick("junk"),
            "trash" => pick("trash"),
            "starred" => {
                for f in fs.iter().filter(|f| f.selectable && !matches!(f.role.as_str(), "junk" | "trash" | "flagged" | "important")) {
                    out.push((a.id.clone(), f.path.clone()));
                }
                None
            }
            _ => None,
        };
        if let Some(p) = path {
            out.push((a.id.clone(), p));
        }
    }
    out
}

pub fn skip_for(db: &rusqlite::Connection, accounts: &[Account], key: &str) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    for a in accounts {
        let fs = store::folders(db, &a.id);
        let mut skip: Vec<String> = Vec::new();
        for f in &fs {
            let role = f.role.as_str();
            let keep = (key == "trash" && role == "trash") || (key == "junk" && role == "junk");
            if (role == "trash" || role == "junk") && !keep {
                skip.push(f.path.clone());
            }
        }
        out.insert(a.id.clone(), skip);
    }
    out
}

pub fn title_of(key: &str, gmail: bool) -> String {
    match key {
        "inbox" => "Inbox".into(),
        "starred" => "Starred".into(),
        "snoozed" => "Snoozed".into(),
        "drafts" => "Drafts".into(),
        "sent" => "Sent".into(),
        "outbox" => "Outbox".into(),
        "archive" => if gmail { "All mail".into() } else { "Archive".into() },
        "junk" => "Spam".into(),
        "trash" => "Bin".into(),
        k => k.strip_prefix("folder:").and_then(|r| r.split_once('\u{1f}')).map(|(_, p)| p.rsplit(['/', '.']).next().unwrap_or(p).to_string()).map(|p| imap::utf7_decode(&p)).unwrap_or_else(|| "Mail".into()),
    }
}

pub fn role_path(account: &str, role: &str) -> Option<String> {
    store::with(|db| {
        let fs = store::folders(db, account);
        fs.iter().find(|f| f.role == role).map(|f| f.path.clone()).or_else(|| if role == "archive" { fs.iter().find(|f| f.role == "all").map(|f| f.path.clone()) } else { None })
    })
    .flatten()
}

/// The folder a mail is in, when it isn't the one being looked at.
pub fn folder_word(m: &Msg, box_key: &str, searching: bool) -> String {
    let (db_role, delim) = store::with(|db| store::folder(db, &m.account, &m.folder).map(|f| (f.role, f.delim))).flatten().unwrap_or_default();
    let here = match box_key {
        "inbox" => db_role == "inbox",
        "sent" => db_role == "sent",
        "archive" => db_role == "archive" || db_role == "all",
        "junk" => db_role == "junk",
        "trash" => db_role == "trash",
        "drafts" => db_role == "drafts",
        "starred" | "snoozed" => true,
        k => k.ends_with(&format!("\u{1f}{}", m.folder)),
    };
    // a search shows where each mail is
    let here = here && !searching;
    // a draft says so itself; Sent shows as the tag of your own mail
    if here || db_role == "drafts" {
        return String::new();
    }
    match db_role.as_str() {
        "inbox" => "Inbox".into(),
        "sent" => "Sent".into(),
        "archive" => "Archive".into(),
        "all" => "All mail".into(),
        "junk" => "Spam".into(),
        "trash" => "Bin".into(),
        "drafts" => "Drafts".into(),
        _ => {
            let p = imap::shown_path(&m.folder, &delim);
            if delim.is_empty() { p } else { p.replace(delim.as_str(), " / ") }
        }
    }
}

// ── how a line reads ──────────────────────────────────────────────────────────

pub fn tint_of(s: &str) -> i32 {
    let mut h: u32 = 2166136261;
    for b in s.to_ascii_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    (h % 8) as i32
}

pub fn initial(p: &Person) -> String {
    p.full().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "·".into())
}

pub fn when_short(t: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let now = Local::now();
    let days = (now.date_naive() - d.date_naive()).num_days();
    if days <= 0 {
        d.format("%H:%M").to_string()
    } else if days < 7 {
        d.format("%a").to_string()
    } else if d.year() == now.year() {
        d.format("%-d %b").to_string()
    } else {
        d.format("%-d %b %Y").to_string()
    }
}

pub fn day_heading(t: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return "Undated".into() };
    let now = Local::now();
    let days = (now.date_naive() - d.date_naive()).num_days();
    if days <= 0 {
        "Today".into()
    } else if days == 1 {
        "Yesterday".into()
    } else if days < 7 {
        "This week".into()
    } else if d.year() == now.year() && d.month() == now.month() {
        "Earlier this month".into()
    } else if d.year() == now.year() {
        d.format("%B").to_string()
    } else {
        d.format("%B %Y").to_string()
    }
}

/// Who a conversation is with, and whose face stands for it.
pub fn who_line(c: &Conv, sent_box: bool, is_mine: &dyn Fn(&str) -> bool) -> (String, Person) {
    if sent_box {
        let latest = c.here.first().or(c.all.last());
        let to: Vec<String> = latest.map(|m| m.to.iter().chain(m.cc.iter()).map(|p| p.short()).collect()).unwrap_or_default();
        let first = latest.and_then(|m| m.to.first().cloned()).unwrap_or_default();
        return (if to.is_empty() { "To no one yet".into() } else { format!("To {}", to.join(", ")) }, first);
    }
    let mut names: Vec<String> = Vec::new();
    let mut face = Person::default();
    for m in &c.all {
        let n = if is_mine(&m.from.addr) { "me".to_string() } else { m.from.short() };
        if !is_mine(&m.from.addr) {
            face = m.from.clone();
        }
        names.retain(|x| x != &n);
        names.push(n);
    }
    if face.addr.is_empty() {
        face = c.all.last().map(|m| m.from.clone()).unwrap_or_default();
    }
    // one sender: the whole name, as the reader shows it
    if names.len() == 1 && names[0] != "me" {
        return (face.full(), face);
    }
    // newest last reads oddly: the first sender, then the latest ones
    let shown = if names.len() > 3 { format!("{} … {}", names[0], names[names.len() - 2..].join(", ")) } else { names.join(", ") };
    (shown, face)
}

pub fn people_words(list: &[Person], me_first: bool, is_mine: &dyn Fn(&str) -> bool) -> String {
    let names: Vec<String> = list.iter().map(|p| if is_mine(&p.addr) { "you".to_string() } else { p.short() }).collect();
    let mut names = names;
    if me_first {
        if let Some(i) = names.iter().position(|n| n == "you") {
            let you = names.remove(i);
            names.insert(0, you);
        }
    }
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{} and {}", names[0], names[1]),
        3 => format!("{}, {} and {}", names[0], names[1], names[2]),
        n => format!("{}, {} and {} others", names[0], names[1], n - 2),
    }
}

pub fn header_lines(m: &Msg, l: Option<&parse::Letter>) -> String {
    let list = |v: &[Person]| v.iter().map(|p| p.header()).collect::<Vec<_>>().join(", ");
    let mut out = vec![format!("From: {}", m.from.header())];
    if !m.reply_to.is_empty() && m.reply_to.iter().any(|r| !r.addr.eq_ignore_ascii_case(&m.from.addr)) {
        out.push(format!("Reply to: {}", list(&m.reply_to)));
    }
    if !m.to.is_empty() {
        out.push(format!("To: {}", list(&m.to)));
    }
    if !m.cc.is_empty() {
        out.push(format!("Cc: {}", list(&m.cc)));
    }
    out.push(format!("Date: {}", long_when(m.date)));
    out.push(format!("Subject: {}", m.subject));
    if !m.list_id.is_empty() {
        out.push(format!("List: {}", m.list_id));
    }
    if let Some(l) = l {
        let _ = l;
    }
    let folder = imap::utf7_decode(&m.folder);
    out.push(format!("Kept in: {folder}"));
    out.join("\n")
}

/// A time ahead, by the clock: "today at 13:00", "tomorrow at 08:00",
/// "Monday 21 December at 08:00".
pub fn ahead(t: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let today = Local::now().date_naive();
    let day = d.date_naive();
    let clock = d.format("%H:%M");
    if day == today {
        format!("today at {clock}")
    } else if Some(day) == today.succ_opt() {
        format!("tomorrow at {clock}")
    } else {
        format!("{} at {clock}", d.format("%A %-d %B"))
    }
}

pub fn long_when(t: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let rel = if t > fmt::now() { fmt::until(t) } else { fmt::short_ago(t) };
    format!("{} ({rel})", d.format("%A %-d %B %Y, %H:%M"))
}

// ── files ─────────────────────────────────────────────────────────────────────

/// A picture to look at here. Some programs send a photo as a file of no kind,
/// so its name counts too. A drawing in SVG can run code: it's a file.
pub fn is_photo(mime: &str, name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    match mime {
        "application/octet-stream" => [".jpg", ".jpeg", ".png", ".gif", ".webp", ".heic", ".heif", ".avif"].iter().any(|e| low.ends_with(e)),
        _ => mime.starts_with("image/") && !mime.contains("svg"),
    }
}

pub fn file_kind(mime: &str, name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if mime.starts_with("image/") || is_photo(mime, name) {
        "Picture"
    } else if mime == "application/pdf" {
        "PDF"
    } else if mime == "text/calendar" || low.ends_with(".ics") {
        "Calendar"
    } else if mime.starts_with("audio/") {
        "Sound"
    } else if mime.starts_with("video/") {
        "Video"
    } else if mime == "message/rfc822" {
        "Mail"
    } else if mime.contains("zip") || mime.contains("compressed") || mime.contains("tar") {
        "Archive"
    } else if mime.contains("word") || mime.contains("opendocument.text") || low.ends_with(".doc") || low.ends_with(".docx") || low.ends_with(".odt") {
        "Document"
    } else if mime.contains("sheet") || mime.contains("excel") || low.ends_with(".csv") {
        "Spreadsheet"
    } else if mime.contains("presentation") || mime.contains("powerpoint") {
        "Slides"
    } else {
        "File"
    }
}

pub fn size_words(n: u64) -> String {
    if n < 1000 {
        format!("{n} B")
    } else if n < 1_000_000 {
        format!("{} KB", (n as f64 / 1000.0).round() as u64)
    } else {
        format!("{:.1} MB", n as f64 / 1_000_000.0)
    }
}

pub fn cid_map(id: i64, l: &parse::Letter) -> HashMap<String, String> {
    l.files.iter().filter(|f| !f.cid.is_empty()).map(|f| (f.cid.clone(), format!("mail-part:{id}:{}", f.part))).collect()
}

// ── later ─────────────────────────────────────────────────────────────────────

/// When each snooze choice brings a conversation back, from now.
pub fn snooze_time(when: &str) -> Option<i64> {
    use chrono::{Datelike, Duration as D, Local, TimeZone, Timelike, Weekday};
    let now = Local::now();
    let at = |d: chrono::NaiveDate, h: u32| Local.from_local_datetime(&d.and_hms_opt(h, 0, 0).unwrap()).single().map(|x| x.timestamp()).unwrap_or(0);
    let today = now.date_naive();
    let next = |wd: Weekday| {
        let mut d = today + D::days(1);
        while d.weekday() != wd {
            d += D::days(1);
        }
        d
    };
    Some(match when {
        "later" => (now + D::hours(3)).with_minute(0).and_then(|x| x.with_second(0)).map(|x| x.timestamp()).unwrap_or(0),
        "evening" => {
            if now.hour() >= 17 { at(today + D::days(1), 18) } else { at(today, 18) }
        }
        "tomorrow" => at(today + D::days(1), 8),
        "weekend" => at(next(Weekday::Sat), 9),
        "week" => at(next(Weekday::Mon), 8),
        "off" => 0,
        _ => return None,
    })
}

/// The snooze menu, worded for the time it is: no "this evening" once it's
/// evening, no "later today" when later is tomorrow. (key, words, when)
pub fn snooze_choices() -> Vec<(&'static str, &'static str, String)> {
    use chrono::{Datelike, Local, TimeZone, Timelike, Weekday};
    let now = Local::now();
    let clock = |t: i64| Local.timestamp_opt(t, 0).single().map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
    let day = |t: i64| Local.timestamp_opt(t, 0).single().map(|d| d.format("%a %H:%M").to_string()).unwrap_or_default();
    let mut v = Vec::new();
    if now.hour() < 20 {
        if let Some(t) = snooze_time("later") {
            v.push(("later", "Later today", clock(t)));
        }
    }
    v.push(("evening", if now.hour() < 15 { "This evening" } else { "Tomorrow evening" }, "18:00".into()));
    v.push(("tomorrow", "Tomorrow morning", "08:00".into()));
    let weekend_now = matches!(now.weekday(), Weekday::Sat | Weekday::Sun) || (now.weekday() == Weekday::Fri && now.hour() >= 17);
    if let Some(t) = snooze_time("weekend") {
        v.push(("weekend", if weekend_now { "Next weekend" } else { "At the weekend" }, day(t)));
    }
    if let Some(t) = snooze_time("week") {
        v.push(("week", "Next week", day(t)));
    }
    v
}

// ── leaving a list ────────────────────────────────────────────────────────────

/// The mail that asks a list to let you go (`mailto:` in its header).
pub fn leaving(mailto: &str, a: &Account, msg: &Msg) -> Option<Draft> {
    let u = url::Url::parse(mailto).ok()?;
    let said = |k: &str| u.query_pairs().find(|(x, _)| x.eq_ignore_ascii_case(k)).map(|(_, v)| v.to_string()).unwrap_or_else(|| "unsubscribe".into());
    let mut d = Draft::blank(a);
    d.from = a.identities().into_iter().find(|i| msg.to.iter().any(|t| t.addr.eq_ignore_ascii_case(&i.address))).map(|i| i.address).unwrap_or(a.address.clone());
    d.to = vec![Person { name: String::new(), addr: u.path().to_string() }];
    d.subject = said("subject");
    d.text = said("body");
    d.plain = true;
    d.sign = false;
    Some(d)
}

// ── writing ───────────────────────────────────────────────────────────────────

/// The line the folded mail shows: a reply's "On …, Anna wrote:"; for a
/// forward, who it's from and when, out of its header.
pub fn quote_line(q: &Quoted) -> String {
    if !q.forward {
        return q.intro.lines().next().unwrap_or("").to_string();
    }
    let field = |name: &str| q.intro.lines().find_map(|l| l.strip_prefix(name)).map(str::trim).filter(|v| !v.is_empty());
    match (field("From:"), field("Date:")) {
        (Some(f), Some(d)) => format!("From {f} · {d}"),
        (Some(f), None) => format!("From {f}"),
        _ => q.intro.lines().find(|l| !l.trim().is_empty() && !l.starts_with("----")).unwrap_or("").to_string(),
    }
}

/// Puts a mail in the outbox, to go in `delay` seconds. Returns its place.
pub fn queue(d: &Draft, a: &Account, delay: i64) -> Result<i64, String> {
    let built = store::with(|db| compose::build(d, a, db, false)).ok_or("The mail kept here can't be opened.")??;
    let json = serde_json::to_string(d).unwrap_or_default();
    let reply = if d.answers > 0 { format!("{}\u{1f}{}", d.account, d.answers) } else { String::new() };
    let id = store::with(|db| store::queue(db, &a.id, fmt::now() + delay, &built.raw, &built.from, &built.rcpt, d.subject.trim(), &d.to_line(), &json, &reply)).unwrap_or(0);
    // the people it went to are the people you write to
    store::with(|db| {
        let me = Person { name: a.name.clone(), addr: built.from.clone() };
        let mut all = d.to.clone();
        all.extend(d.cc.iter().cloned());
        all.extend(d.bcc.iter().cloned());
        store::note_people(db, &me, &all, true, fmt::now());
    });
    work::poke_outbox();
    Ok(id)
}

/// Mails to a list's address that have been told about already.
static TOLD: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());

/// Sends the mail that asks a list to let you go.
pub fn leave(d: &Draft, a: &Account) -> Result<(), String> {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    told.push(queue(d, a, 0)?);
    Ok(())
}

/// It has gone, and nothing more needs saying of it.
pub fn told(out: i64) -> bool {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let n = told.len();
    told.retain(|t| *t != out);
    told.len() < n
}

/// A draft another client kept, as one of ours.
pub fn draft_from(a: &Account, raw: &[u8]) -> Draft {
    let l = parse::letter(raw);
    let mut d = Draft::blank(a);
    d.to = l.head.to.clone();
    d.cc = l.head.cc.clone();
    d.subject = l.head.subject.clone();
    d.in_reply = l.head.in_reply.clone();
    d.refs = l.head.refs.clone();
    if a.identities().iter().any(|i| i.address.eq_ignore_ascii_case(&l.head.from.addr)) {
        d.from = l.head.from.addr.clone();
    }
    d.text = l.text.clone().unwrap_or_else(|| l.html.as_deref().map(parse::html_text).unwrap_or_default()).replace("\r\n", "\n").trim_end().to_string();
    d.sign = false;
    d
}

/// A mail that says "attached" with nothing attached.
pub fn misses_a_file(d: &Draft) -> bool {
    let low = d.text.to_lowercase();
    let mentions = ["attached", "attachment", "i've attached", "see the file", "enclosed"].iter().any(|w| low.contains(w));
    mentions && d.files.iter().all(|f| !f.cid.is_empty())
}

pub const ATTACH_WARNING: &str = "It mentions an attachment, but there's none. Send again to send it as it is.";

/// "Send later": when each choice is; a number is a time itself.
pub fn send_time(when: &str) -> i64 {
    use chrono::{Datelike, Duration as D, Local, TimeZone, Weekday};
    let now = Local::now();
    let today = now.date_naive();
    let at = |d: chrono::NaiveDate, h: u32| Local.from_local_datetime(&d.and_hms_opt(h, 0, 0).unwrap()).single().map(|x| x.timestamp()).unwrap_or(0);
    match when {
        "tomorrow" => at(today + D::days(1), 8),
        "afternoon" => {
            let d = if now.time() >= chrono::NaiveTime::from_hms_opt(13, 0, 0).unwrap() { today + D::days(1) } else { today };
            at(d, 13)
        }
        "monday" => {
            let mut d = today + D::days(1);
            while d.weekday() != Weekday::Mon {
                d += D::days(1);
            }
            at(d, 8)
        }
        n => n.parse::<i64>().unwrap_or(0),
    }
}

/// The draft's copy here goes. The rows of its copies on the server come back
/// (the one this draft wrote, and the server draft it was opened from), to be
/// deleted there.
pub fn drop_copies(d: &Draft, server_row: Option<i64>) -> Vec<i64> {
    let mut rows: Vec<i64> = store::with(|db| {
        let uid = store::draft(db, &d.id).map(|x| x.2).unwrap_or(0);
        store::drop_draft(db, &d.id);
        let folder = (uid > 0).then(|| store::folder_by_role(db, &d.account, "drafts")).flatten()?;
        store::known(db, &d.account, &folder.path).get(&(uid as u32)).map(|(id, _)| *id)
    })
    .flatten()
    .into_iter()
    .collect();
    rows.extend(server_row);
    rows
}

/// A draft's copy for the server's Drafts, in place of the last one.
pub fn copy_for_server(d: &Draft, a: &Account) -> Option<Job> {
    store::with(|db| {
        let path = store::folder_by_role(db, &a.id, "drafts").map(|f| f.path)?;
        let replace = store::draft(db, &d.id).map(|x| x.2).filter(|u| *u > 0).map(|u| u as u32);
        let raw = compose::build(d, a, db, true).ok()?.raw;
        Some(Job::Append { path, raw, draft: Some(d.id.clone()), replace })
    })
    .flatten()
}

/// How it will look to who gets it.
pub fn preview(d: &Draft, sig: &str, cids: HashMap<String, String>) -> Vec<Block> {
    if d.plain {
        let w = parse::plain_words(&compose::plain_document(d, sig), false);
        let mut b = w.blocks;
        if !w.signature.is_empty() {
            b.push(Block::Text { md: blocks::esc(&format!("-- \n{}", w.signature)), plain: w.signature.clone() });
        }
        b.extend(w.earlier);
        b
    } else {
        let (mut b, earlier) = blocks::from_mail(&compose::html_document(d, sig), MailOpts { cids });
        b.extend(earlier);
        b
    }
}

// ── an account ────────────────────────────────────────────────────────────────

/// What to know before adding an account of a kind.
pub fn note_of(kind: Kind, address: &str) -> String {
    match kind {
        Kind::Gmail => "Gmail wants an app password: in your Google account, Security, then 2-Step Verification, then App passwords. Your usual password won't work here.".into(),
        Kind::Outlook => "Outlook and Hotmail sign in through Microsoft in your browser. Microsoft asks for an app registration of your own first (free, once): see the steps below.".into(),
        Kind::Proton => if cfg!(phone) {
            "Proton Mail reaches other apps through Proton Mail Bridge, which runs on your computer. The phone gets to it through the computer you've linked, while that's on. Use the password Bridge shows for this address, not your Proton password.".into()
        } else {
            "Proton Mail reaches other apps through Proton Mail Bridge, which runs on this computer. Use the password Bridge shows for this address, not your Proton password.".into()
        },
        Kind::Imap => account::preset(address).note.to_string(),
    }
}

/// The servers of the kinds that have their own, and whether a sent copy is ours to keep.
pub fn fixed_servers(kind: Kind) -> Option<(Server, Server, bool)> {
    match kind {
        Kind::Gmail => Some((Server::new("imap.gmail.com", 993, Security::Tls), Server::new("smtp.gmail.com", 465, Security::Tls), false)),
        Kind::Outlook => Some((Server::new("outlook.office365.com", 993, Security::Tls), Server::new("smtp-mail.outlook.com", 587, Security::Starttls), false)),
        Kind::Proton => Some((Server::new("127.0.0.1", 1143, Security::Starttls), Server::new("127.0.0.1", 1025, Security::Starttls), false)),
        Kind::Imap => None,
    }
}

/// Signs in to both servers, as a check. What went wrong comes with which one it was.
pub fn steps(a: &Account) -> Result<String, (String, MailError)> {
    let mut s = imap::connect(a).map_err(|e| ("imap".to_string(), e))?;
    let folders = s.folders().map_err(|e| ("imap".to_string(), e))?;
    s.logout();
    smtp::check(a).map_err(|e| ("smtp".to_string(), e))?;
    let n = folders.iter().filter(|f| f.selectable).count();
    Ok(format!("Signed in. {n} folders, and sending works."))
}

/// An account's form, as it's filled in.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct Form {
    pub kind: String,
    pub address: String,
    pub name: String,
    pub label: String,
    pub login: String,
    pub imap_host: String,
    pub imap_port: String,
    pub imap_sec: String,
    pub smtp_host: String,
    pub smtp_port: String,
    pub smtp_sec: String,
    pub save_sent: bool,
    pub signature: String,
    pub aliases: String,
    pub client_id: String,
}

/// The account a form describes (not saved). `pinned`: certificates trusted while
/// it was filled in, by the server they were met on.
pub fn from_form(k: &Form, existing: Option<&Account>, pinned: &[(String, u16, String)]) -> Result<Account, String> {
    let kind = Kind::from_key(&k.kind);
    let address = k.address.trim().to_string();
    if !account::plausible(&address) {
        return Err("That doesn't look like a mail address.".into());
    }
    let port = |s: &str, d: u16| s.trim().parse::<u16>().ok().filter(|p| *p > 0).unwrap_or(d);
    let (imap, smtp) = match fixed_servers(kind) {
        Some((i, s, _)) if kind != Kind::Proton => (i, s),
        _ => {
            let imap = Server::new(k.imap_host.trim(), port(&k.imap_port, 993), Security::from_key(&k.imap_sec));
            let smtp = Server::new(k.smtp_host.trim(), port(&k.smtp_port, 465), Security::from_key(&k.smtp_sec));
            (imap, smtp)
        }
    };
    if imap.host.is_empty() || smtp.host.is_empty() {
        return Err("Which servers? Open \"Servers\" and fill in both.".into());
    }
    for s in [&imap, &smtp] {
        if s.security == Security::None && !s.local() {
            return Err(format!("{} is elsewhere on the network: Tubcal sends a password there only over TLS.", s.host));
        }
    }
    let aliases: Vec<Identity> = compose::people_in(&k.aliases)
        .into_iter()
        .filter(|p| !p.addr.eq_ignore_ascii_case(&address))
        .map(|p| Identity { address: p.addr, name: p.name })
        .collect();
    let all = account::load();
    let mut a = existing.cloned().unwrap_or_default();
    if a.id.is_empty() {
        a.id = account::new_id(&address, &all);
        a.tint = all.len() % 5;
        a.on = true;
    }
    // a new server: a certificate trusted for the old one isn't kept
    if a.imap.host != imap.host || a.imap.port != imap.port {
        a.pin_imap.clear();
    }
    if a.smtp.host != smtp.host || a.smtp.port != smtp.port {
        a.pin_smtp.clear();
    }
    // …and one trusted here goes with the server it was met on
    for (host, port, fp) in pinned.iter().cloned() {
        if host == imap.host && port == imap.port {
            a.pin_imap = fp.clone();
        }
        if host == smtp.host && port == smtp.port {
            a.pin_smtp = fp;
        }
    }
    a.kind = kind;
    a.address = address;
    a.name = k.name.trim().to_string();
    a.label = k.label.trim().to_string();
    a.login = k.login.trim().to_string();
    a.imap = imap;
    a.smtp = smtp;
    a.save_sent = k.save_sent;
    a.signature = k.signature.trim_end().to_string();
    a.aliases = aliases;
    a.client_id = k.client_id.trim().to_string();
    if kind == Kind::Outlook && a.client_id.is_empty() {
        return Err("Outlook needs the application (client) ID of your app registration: see the steps.".into());
    }
    Ok(a)
}

/// Its other addresses, as they're typed.
pub fn aliases_line(a: &Account) -> String {
    a.aliases.iter().map(|i| if i.name.is_empty() { i.address.clone() } else { format!("{} <{}>", i.name, i.address) }).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::{Quoted, quote_line};

    #[test]
    fn the_folded_line_says_who_and_when() {
        let reply = Quoted { intro: "On Monday, 14 December, Anna wrote:".into(), text: String::new(), forward: false };
        assert_eq!(quote_line(&reply), "On Monday, 14 December, Anna wrote:");
        let fwd = Quoted {
            intro: "---------- Forwarded message ----------\nFrom: Ken <ken@example.com>\nDate: Thursday, 17 December 2026 at 13:40\nSubject: Photos\nTo: me".into(),
            text: String::new(),
            forward: true,
        };
        assert_eq!(quote_line(&fwd), "From Ken <ken@example.com> · Thursday, 17 December 2026 at 13:40");
        let bare = Quoted { intro: "---------- Forwarded message ----------\nSubject: Photos".into(), text: String::new(), forward: true };
        assert_eq!(quote_line(&bare), "Subject: Photos");
    }
}

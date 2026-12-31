//! An event or a task as Tubcal thinks of it, taken out of iCalendar's tree and
//! put back in. One `Item` is what a server keeps as one thing: the event, and for
//! a repeating one the days that go differently.

use super::ics::{self, Comp, Prop};
use super::rule::{Freq, Rule};
use super::time::{self, When, Zone};
use chrono::{Duration, NaiveDateTime, NaiveTime};
use chrono_tz::Tz;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Answer {
    #[default]
    Waiting,
    Yes,
    Maybe,
    No,
}

impl Answer {
    pub fn code(self) -> &'static str {
        match self {
            Answer::Waiting => "NEEDS-ACTION",
            Answer::Yes => "ACCEPTED",
            Answer::Maybe => "TENTATIVE",
            Answer::No => "DECLINED",
        }
    }
    pub fn of(code: &str) -> Answer {
        match code.to_ascii_uppercase().as_str() {
            "ACCEPTED" => Answer::Yes,
            "TENTATIVE" => Answer::Maybe,
            "DECLINED" => Answer::No,
            _ => Answer::Waiting,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Guest {
    pub name: String,
    pub email: String,
    pub answer: Answer,
    pub optional: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    #[default]
    Sure,
    Maybe,
    Off,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Event {
    pub uid: String,
    pub task: bool,
    /// Which of a repeating event's days this one stands for.
    pub rid: Option<When>,
    /// When it begins; a task's is the day it's due, and it may have none.
    pub start: Option<When>,
    /// When it's over; for whole days the day after the last.
    pub end: Option<When>,
    pub title: String,
    pub place: String,
    pub notes: String,
    pub link: String,
    pub rule: Option<Rule>,
    pub more: Vec<When>,
    pub except: Vec<When>,
    /// Minutes before the start.
    pub alarms: Vec<i64>,
    /// The time stays free for others.
    pub free: bool,
    pub private: bool,
    pub state: State,
    pub host: Option<Guest>,
    pub guests: Vec<Guest>,
    /// A colour of its own, from the palette (1 the first), 0 the calendar's.
    pub tint: u8,
    /// When a task was done, 0 when it isn't.
    pub done: i64,
    /// 1 to 4 high, 6 to 9 low, 0 or 5 neither.
    pub weight: u8,
}

/// The longest texts that are kept from a file or a server.
const TITLE: usize = 1000;
const NOTES: usize = 60_000;

fn cut(s: String, most: usize) -> String {
    if s.chars().count() <= most { s } else { s.chars().take(most).collect() }
}

fn guest(p: &Prop) -> Guest {
    let v = p.value.trim();
    let email = v.get(..7).filter(|m| m.eq_ignore_ascii_case("mailto:")).map(|_| &v[7..]).or_else(|| p.param("EMAIL")).unwrap_or(if v.contains('@') && !v.contains(':') { v } else { "" });
    Guest {
        name: p.param("CN").unwrap_or("").trim_matches('"').trim().to_string(),
        email: email.trim().to_string(),
        answer: Answer::of(p.param("PARTSTAT").unwrap_or("")),
        optional: p.param("ROLE").is_some_and(|r| r.eq_ignore_ascii_case("OPT-PARTICIPANT")),
    }
}

impl Guest {
    pub fn shown(&self) -> String {
        if self.name.is_empty() { self.email.clone() } else { self.name.clone() }
    }
    pub fn is(&self, email: &str) -> bool {
        !email.is_empty() && self.email.eq_ignore_ascii_case(email)
    }
}

impl Event {
    /// Out of a VEVENT or VTODO. None when it has no time and isn't a task.
    pub fn read(c: &Comp) -> Option<Event> {
        let task = c.name == "VTODO";
        if !task && c.name != "VEVENT" {
            return None;
        }
        let when = |n: &str| c.prop(n).and_then(Prop::when);
        let (start, end) = if task {
            // the day it's due; one with only a start is meant for that day
            (when("DUE").or_else(|| when("DTSTART")), None)
        } else {
            let s = when("DTSTART")?;
            let e = when("DTEND").or_else(|| {
                let len = c.prop("DURATION").and_then(|p| ics::read_length(&p.value)).filter(|n| *n > 0);
                Some(match (s, len) {
                    (When::Day(d), n) => When::Day(d + Duration::days(n.map_or(1, |n| (n / 86_400).max(1)))),
                    (s, n) => s.at_moment(s.at() + n.unwrap_or(0)),
                })
            });
            // an end before the start, or a day that ends in an hour, isn't one
            let e = match (s, e) {
                (When::Day(a), Some(When::Day(b))) if b > a => When::Day(b),
                (When::Day(a), _) => When::Day(a + Duration::days(1)),
                (s, Some(e)) if !e.is_day() && e.at() >= s.at() => e,
                (s, _) => s,
            };
            (Some(s), Some(e))
        };
        let rule = c.prop("RRULE").and_then(|p| Rule::parse(&p.value)).map(|r| on_clock(r, start));
        let status = c.text("STATUS").to_ascii_uppercase();
        let whole = |n: &str| c.all(n).flat_map(Prop::whens).take(5000).collect::<Vec<_>>();
        let done = if task && (status == "COMPLETED" || c.prop("COMPLETED").is_some()) { when("COMPLETED").map_or(1, |w| w.at()) } else { 0 };
        let mut alarms: Vec<i64> = c.comps.iter().filter(|a| a.name == "VALARM" && !a.text("ACTION").eq_ignore_ascii_case("EMAIL") && !a.text("ACTION").eq_ignore_ascii_case("NONE")).filter_map(|a| alarm(a, start, end)).collect();
        alarms.sort_unstable();
        alarms.dedup();
        alarms.truncate(10);
        Some(Event {
            uid: cut(c.text("UID"), 500),
            task,
            rid: when("RECURRENCE-ID"),
            start,
            end,
            title: cut(c.text("SUMMARY").trim().to_string(), TITLE),
            place: cut(c.text("LOCATION").trim().to_string(), TITLE),
            notes: cut(plain(c.text("DESCRIPTION").trim()), NOTES),
            link: web_link(&c.text("URL")),
            rule: if start.is_some() { rule } else { None },
            more: whole("RDATE"),
            except: whole("EXDATE"),
            alarms,
            free: c.text("TRANSP").eq_ignore_ascii_case("TRANSPARENT"),
            private: matches!(c.text("CLASS").to_ascii_uppercase().as_str(), "PRIVATE" | "CONFIDENTIAL"),
            state: match status.as_str() {
                "TENTATIVE" => State::Maybe,
                "CANCELLED" => State::Off,
                _ => State::Sure,
            },
            host: c.prop("ORGANIZER").map(guest),
            guests: c.all("ATTENDEE").map(guest).take(500).collect(),
            tint: c.text("X-TUBCAL-COLOR").parse().ok().filter(|n| *n <= super::tint::COUNT).unwrap_or(0),
            done,
            weight: c.text("PRIORITY").parse().ok().filter(|n| *n <= 9).unwrap_or(0),
        })
    }

    /// Into the tree: only what's different from what was read (`was`) is written,
    /// so what others put there in their own way stays.
    pub fn write(&self, c: &mut Comp, was: Option<&Event>) {
        let new = Event::default();
        let w = was.unwrap_or(&new);
        c.name = if self.task { "VTODO" } else { "VEVENT" }.into();
        if self.uid != w.uid || was.is_none() {
            c.set(Prop::new("UID", ics::escape(&self.uid)));
        }
        let stamp = NaiveDateTime::default() + Duration::seconds(time::now());
        let stamp = stamp.format("%Y%m%dT%H%M%SZ").to_string();
        if was.is_none() {
            c.set(Prop::new("CREATED", stamp.clone()));
        }
        c.set(Prop::new("DTSTAMP", stamp.clone()));
        c.set(Prop::new("LAST-MODIFIED", stamp.clone()));
        let of = |c: &mut Comp, name: &str, w: Option<When>| match w {
            Some(w) => c.set(Prop::of_when(name, &w)),
            None => c.drop(name),
        };
        if self.rid != w.rid {
            of(c, "RECURRENCE-ID", self.rid);
        }
        if self.start != w.start || self.end != w.end || was.is_none() {
            if self.task {
                // the start it had moves along, or it would begin after it's due
                if c.prop("DTSTART").is_some() || self.rule.is_some() {
                    of(c, "DTSTART", self.start);
                }
                of(c, "DUE", self.start);
            } else {
                of(c, "DTSTART", self.start);
                of(c, "DTEND", self.end);
            }
            c.drop("DURATION");
        }
        let words = |c: &mut Comp, name: &str, now: &str, was: &str| {
            if now != was {
                c.set(Prop::words(name, now));
            }
        };
        words(c, "SUMMARY", &self.title, &w.title);
        words(c, "LOCATION", &self.place, &w.place);
        words(c, "DESCRIPTION", &self.notes, &w.notes);
        if self.notes != w.notes {
            // the same words in HTML, as Outlook has them, are now old
            c.drop("X-ALT-DESC");
        }
        if self.link != w.link {
            c.set(Prop::new("URL", self.link.clone()));
        }
        if self.rule != w.rule {
            match &self.rule {
                Some(r) => c.set(Prop::new("RRULE", off_clock(r, self.start).text())),
                None => c.drop("RRULE"),
            }
            if self.task && self.rule.is_some() && c.prop("DTSTART").is_none() {
                of(c, "DTSTART", self.start);
            }
        }
        for (name, now, was) in [("RDATE", &self.more, &w.more), ("EXDATE", &self.except, &w.except)] {
            if now != was {
                c.drop(name);
                c.props.extend(now.iter().map(|x| Prop::of_when(name, x)));
            }
        }
        if self.free != w.free {
            c.set(Prop::new("TRANSP", if self.free { "TRANSPARENT" } else { "OPAQUE" }));
        }
        if self.private != w.private {
            c.set(Prop::new("CLASS", if self.private { "PRIVATE" } else { "PUBLIC" }));
        }
        if self.task {
            if (self.done > 0) != (w.done > 0) {
                if self.done > 0 {
                    c.set(Prop::new("STATUS", "COMPLETED"));
                    c.set(Prop::new("PERCENT-COMPLETE", "100"));
                    let t = NaiveDateTime::default() + Duration::seconds(self.done);
                    c.set(Prop::new("COMPLETED", t.format("%Y%m%dT%H%M%SZ").to_string()));
                } else {
                    c.set(Prop::new("STATUS", "NEEDS-ACTION"));
                    c.drop("PERCENT-COMPLETE");
                    c.drop("COMPLETED");
                }
            }
        } else if self.state != w.state {
            c.set(Prop::new(
                "STATUS",
                match self.state {
                    State::Sure => "CONFIRMED",
                    State::Maybe => "TENTATIVE",
                    State::Off => "CANCELLED",
                },
            ));
        }
        if self.weight != w.weight {
            c.set(Prop::new("PRIORITY", if self.weight == 0 { String::new() } else { self.weight.to_string() }));
        }
        if self.tint != w.tint {
            c.set(Prop::new("X-TUBCAL-COLOR", if self.tint == 0 { String::new() } else { self.tint.to_string() }));
            c.set(Prop::new("COLOR", if self.tint == 0 { "" } else { super::tint::css(self.tint) }));
        }
        if self.host != w.host {
            match &self.host {
                Some(h) if !h.email.is_empty() => c.set(person("ORGANIZER", h)),
                _ => c.drop("ORGANIZER"),
            }
        }
        if self.guests != w.guests {
            let old: Vec<Prop> = c.all("ATTENDEE").cloned().collect();
            c.drop("ATTENDEE");
            for g in self.guests.iter().filter(|g| !g.email.is_empty()) {
                // somebody who was there keeps what their line says besides
                match old.iter().find(|p| guest(p).is(&g.email)) {
                    Some(p) => {
                        let mut p = p.clone();
                        if guest(&p).answer != g.answer {
                            p.params.retain(|(k, _)| k != "PARTSTAT" && k != "RSVP");
                            p.params.push(("PARTSTAT".into(), vec![g.answer.code().into()]));
                        }
                        c.props.push(p);
                    }
                    None => {
                        let mut p = person("ATTENDEE", g).with("PARTSTAT", g.answer.code()).with("ROLE", if g.optional { "OPT-PARTICIPANT" } else { "REQ-PARTICIPANT" });
                        if g.answer == Answer::Waiting {
                            p = p.with("RSVP", "TRUE");
                        }
                        c.props.push(p);
                    }
                }
            }
        }
        if self.alarms != w.alarms {
            c.comps.retain(|a| a.name != "VALARM" || a.text("ACTION").eq_ignore_ascii_case("EMAIL"));
            for m in &self.alarms {
                let mut a = Comp::new("VALARM");
                a.props.push(Prop::new("ACTION", "DISPLAY"));
                a.props.push(Prop::words("DESCRIPTION", if self.title.is_empty() { "Reminder" } else { &self.title }));
                let p = Prop::new("TRIGGER", ics::write_length(-m * 60));
                // a task's is counted from the day it's due
                a.props.push(if self.task { p.with("RELATED", "END") } else { p });
                c.comps.push(a);
            }
        }
        // whoever is asked is told that it isn't the same any more
        if let Some(w) = was
            && !self.guests.is_empty()
            && (self.start != w.start || self.end != w.end || self.rule != w.rule || self.place != w.place || self.state != w.state)
        {
            let n: u32 = c.text("SEQUENCE").parse().unwrap_or(0);
            c.set(Prop::new("SEQUENCE", (n + 1).to_string()));
        }
    }

    pub fn is_day(&self) -> bool {
        self.start.is_some_and(|s| s.is_day())
    }

    /// Seconds it lasts; whole days by the day.
    pub fn length(&self) -> i64 {
        match (self.start, self.end) {
            (Some(When::Day(a)), Some(When::Day(b))) => (b - a).num_days() * 86_400,
            (Some(a), Some(b)) => (b.at() - a.at()).max(0),
            _ => 0,
        }
    }

    pub fn repeats(&self) -> bool {
        self.rule.is_some() || !self.more.is_empty()
    }

    /// Where to join, when it's a call.
    pub fn call(&self, c: Option<&Comp>) -> String {
        const OF: [&str; 4] = ["X-GOOGLE-CONFERENCE", "X-MICROSOFT-SKYPETEAMSMEETINGURL", "X-MICROSOFT-ONLINEMEETINGINFORMATION", "CONFERENCE"];
        let own = c.into_iter().flat_map(|c| OF.iter().map(|n| c.text(n))).map(|l| web_link(&l)).find(|l| !l.is_empty());
        own.or_else(|| [&self.link, &self.place, &self.notes].iter().find_map(|t| call_in(t))).unwrap_or_default()
    }
}

fn person(name: &str, g: &Guest) -> Prop {
    let mut p = Prop::new(name, format!("mailto:{}", g.email.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect::<String>()));
    if !g.name.is_empty() {
        p = p.with("CN", &g.name);
    }
    p
}

/// Minutes before the start that an alarm goes.
fn alarm(a: &Comp, start: Option<When>, end: Option<When>) -> Option<i64> {
    let t = a.prop("TRIGGER")?;
    let start = start?;
    if let Some(w) = t.when().filter(|w| !w.is_day()) {
        return Some((start.at() - w.at()) / 60);
    }
    let mut n = ics::read_length(&t.value)?;
    if t.param("RELATED").is_some_and(|r| r.eq_ignore_ascii_case("END"))
        && let Some(e) = end
    {
        n += e.at() - start.at();
    }
    Some(-n / 60).filter(|m| m.abs() < 60 * 24 * 400)
}

/// A rule's end is kept on the start's clock while it's worked with.
fn on_clock(mut r: Rule, start: Option<When>) -> Rule {
    if r.until_utc
        && let (Some(u), Some(When::At(_, z))) = (r.until, start)
    {
        let at = u.and_utc().timestamp();
        r.until = Some(match z {
            Zone::Named(z) => time::clock(at, z),
            Zone::Floating => time::local(at),
            Zone::Utc => u,
        });
        r.until_utc = false;
    } else if let (Some(u), Some(When::Day(_)), false) = (r.until, start, r.until_day) {
        // a whole day's rule with an hour at its end
        r.until = u.date().and_hms_opt(23, 59, 59);
        r.until_day = true;
        r.until_utc = false;
    }
    r
}

/// And in UTC when it's written, which is what the format wants beside a zone.
fn off_clock(r: &Rule, start: Option<When>) -> Rule {
    let mut r = r.clone();
    if let (Some(u), Some(When::At(_, z)), false) = (r.until, start, r.until_utc) {
        match z {
            Zone::Named(z) => {
                r.until = Some(NaiveDateTime::default() + Duration::seconds(time::moment(u, z)));
                r.until_utc = true;
                r.until_day = false;
            }
            Zone::Utc => {
                r.until_utc = true;
                r.until_day = false;
            }
            Zone::Floating => r.until_day = false,
        }
    } else if let Some(When::Day(_)) = start
        && r.until.is_some()
    {
        r.until_day = true;
        r.until_utc = false;
    }
    r
}

/// Only an address on the web is a link.
pub fn web_link(s: &str) -> String {
    let s = s.trim();
    match url::Url::parse(s) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none() && u.host_str().is_some() => s.to_string(),
        _ => String::new(),
    }
}

/// The first link in some words that leads to a call.
fn call_in(text: &str) -> Option<String> {
    links_in(text).into_iter().find(|l| {
        let Ok(u) = url::Url::parse(l) else { return false };
        let h = u.host_str().unwrap_or("").to_ascii_lowercase();
        let under = |d: &str| h == d || h.ends_with(&format!(".{d}"));
        let path = u.path();
        (h == "meet.google.com" && path.len() > 5)
            || (under("zoom.us") && (path.starts_with("/j/") || path.starts_with("/my/") || path.starts_with("/s/") || path.starts_with("/w/")))
            || (under("teams.microsoft.com") && (path.contains("meetup-join") || path.starts_with("/meet")))
            || (under("teams.live.com") && path.starts_with("/meet"))
            || (h == "meet.jit.si" && path.len() > 1)
            || (under("webex.com") && path.len() > 5)
            || (under("whereby.com") && path.len() > 1)
            || (h == "facetime.apple.com" && path.starts_with("/join"))
            || (h == "meet.proton.me" && path.len() > 1)
            || (h == "call.element.io" && path.len() > 1)
            || (under("gotomeeting.com") || h == "gotomeet.me")
            || (h == "app.slack.com" && path.starts_with("/huddle"))
    })
}

pub fn links_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = [rest.find("https://"), rest.find("http://")].into_iter().flatten().min() {
        let r = &rest[at..];
        let end = r.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\\' | '|')).unwrap_or(r.len());
        let l = r[..end].trim_end_matches(['.', ',', ';', ')', ']', '\'', '!', '?']);
        if !web_link(l).is_empty() && out.len() < 50 {
            out.push(l.to_string());
        }
        rest = &r[end.max(7)..];
    }
    out
}

/// Notes as words: Google and Outlook send them as a web page now and then.
pub fn plain(s: &str) -> String {
    let low = s.to_ascii_lowercase();
    if !["<br", "<p>", "<p ", "<a ", "<b>", "<i>", "<u>", "<ul", "<ol", "<li", "<div", "<span", "<html", "<table", "<strong", "<em>"].iter().any(|t| low.contains(t)) {
        return s.replace("\r\n", "\n");
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let mut link: Option<(String, usize)> = None;
    while let Some(at) = rest.find('<') {
        out.push_str(&entities(&rest[..at]));
        let Some(end) = rest[at..].find('>') else {
            rest = "";
            break;
        };
        let tag = &rest[at + 1..at + end];
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let closing = tag.starts_with('/');
        rest = &rest[at + end + 1..];
        match name.as_str() {
            "br" => out.push('\n'),
            "p" | "div" | "tr" | "h1" | "h2" | "h3" | "ul" | "ol" | "table" if !out.is_empty() && !out.ends_with('\n') => out.push('\n'),
            "li" if !closing => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("• ");
            }
            "style" | "script" | "head" | "title" if !closing => {
                let close = format!("</{name}");
                rest = rest.to_ascii_lowercase().find(&close).and_then(|i| rest.get(i..)).unwrap_or("");
            }
            "a" if !closing => {
                let href = tag.find("href=").map(|i| tag[i + 5..].trim_start_matches(['"', '\'']));
                let href = href.map(|h| h.split(['"', '\'', ' ']).next().unwrap_or("").to_string()).unwrap_or_default();
                link = Some((entities(&href), out.len()));
            }
            // a link whose words aren't the address shows where it goes
            "a" => {
                if let Some((href, from)) = link.take()
                    && !web_link(&href).is_empty()
                    && !out.get(from..).unwrap_or("").contains(href.trim_end_matches('/'))
                {
                    out.push_str(&format!(" ({href})"));
                }
            }
            _ => {}
        }
    }
    out.push_str(&entities(rest));
    let mut lines: Vec<&str> = out.lines().map(str::trim_end).collect();
    lines.dedup_by(|a, b| a.trim().is_empty() && b.trim().is_empty());
    lines.join("\n").trim().to_string()
}

fn entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let c = end.and_then(|e| {
            Some(match &rest[1..e] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                n => {
                    let n = n.strip_prefix('#')?;
                    let v = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(v).filter(|c| !c.is_control() || *c == '\n')?
                }
            })
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ── one thing on a server ───────────────────────────────────────────────────

/// An event with its exceptions, and the tree they came out of. `events[i]` is
/// `tree.comps[at[i]]`.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub tree: Comp,
    pub events: Vec<Event>,
    at: Vec<usize>,
}

/// One time that something is.
#[derive(Clone, PartialEq, Debug)]
pub struct Occ {
    /// Which of the item's events says how it goes.
    pub which: usize,
    /// Which of a repeating event's days it is.
    pub rid: Option<When>,
    pub start: When,
    pub end: When,
}

impl Occ {
    pub fn key(&self) -> String {
        self.rid.as_ref().map(key).unwrap_or_default()
    }
}

/// A day of a repeating event, to be found again by: "20260301", "20260301T090000Z".
pub fn key(w: &When) -> String {
    match w {
        When::Day(d) => d.format("%Y%m%d").to_string(),
        When::At(t, Zone::Floating) => t.format("%Y%m%dT%H%M%S").to_string(),
        w => (NaiveDateTime::default() + Duration::seconds(w.at())).format("%Y%m%dT%H%M%SZ").to_string(),
    }
}

/// What marks a copy (`Item::copied`). Like the rest of `X-TUBCAL-ID` it never leaves.
const COPY: &str = "X-TUBCAL-ID-COPY";

/// Which days a change is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    This,
    Following,
    All,
}

impl Item {
    /// Everything in a file by its UID, each with its zones.
    pub fn read_all(text: &str) -> Vec<Item> {
        let mut out: Vec<(String, Item)> = Vec::new();
        // a year of events is quick to look through; ten years by their UID aren't
        let mut by: std::collections::HashMap<(bool, String), usize> = std::collections::HashMap::new();
        for cal in ics::parse(text) {
            let (zones, inside): (Vec<Comp>, Vec<Comp>) = match cal.name.as_str() {
                "VCALENDAR" => cal.comps.into_iter().partition(|c| c.name == "VTIMEZONE"),
                "VEVENT" | "VTODO" => (vec![], vec![cal]),
                _ => continue,
            };
            for c in inside {
                let Some(mut e) = Event::read(&c) else { continue };
                let mut c = c;
                // what Tubcal notes beside an event is its own, never a file's
                c.props.retain(|p| !p.name.starts_with("X-TUBCAL-ID"));
                if e.uid.is_empty() {
                    e.uid = made_up(&c);
                    c.set(Prop::new("UID", e.uid.clone()));
                }
                let k = (e.task, e.uid.clone());
                let i = *by.entry(k).or_insert_with(|| {
                    let mut tree = Comp::calendar();
                    tree.comps = vec![];
                    out.push((e.uid.clone(), Item { tree, events: vec![], at: vec![] }));
                    out.len() - 1
                });
                let it = &mut out[i].1;
                for p in &c.props {
                    if let Some(id) = p.param("TZID")
                        && !it.tree.comps.iter().any(|z| z.name == "VTIMEZONE" && z.text("TZID") == id)
                        && let Some(z) = zones.iter().find(|z| z.text("TZID") == id)
                    {
                        it.tree.comps.push(z.clone());
                    }
                }
                it.tree.comps.push(c);
            }
        }
        out.into_iter().filter_map(|(_, i)| Item::of(i.tree)).collect()
    }

    /// From a tree that holds one thing.
    pub fn of(mut tree: Comp) -> Option<Item> {
        tree.comps.retain(|c| c.name == "VTIMEZONE" || Event::read(c).is_some());
        // the event itself first, then its exceptions; the same one twice is the newer one
        tree.comps.sort_by_key(|c| (c.name != "VTIMEZONE", c.prop("RECURRENCE-ID").is_some()));
        let mut events: Vec<Event> = Vec::new();
        let mut at: Vec<usize> = Vec::new();
        for (i, c) in tree.comps.iter().enumerate() {
            let Some(e) = Event::read(c) else { continue };
            match events.iter().position(|x| x.rid.as_ref().map(key) == e.rid.as_ref().map(key)) {
                Some(n) => {
                    if seq(c) >= seq(&tree.comps[at[n]]) {
                        events[n] = e;
                        at[n] = i;
                    }
                }
                None => {
                    events.push(e);
                    at.push(i);
                }
            }
        }
        (!events.is_empty()).then_some(Item { tree, events, at })
    }

    pub fn read(text: &str) -> Option<Item> {
        let mut all = ics::parse(text);
        let i = all.iter().position(|c| c.name == "VCALENDAR")?;
        Item::of(all.swap_remove(i))
    }

    /// Something new.
    pub fn make(e: &Event) -> Item {
        let mut c = Comp::new("VEVENT");
        e.write(&mut c, None);
        let mut tree = Comp::calendar();
        tree.comps.push(c);
        Item { at: vec![0], tree, events: vec![e.clone()] }.tidy()
    }

    fn tidy(self) -> Item {
        let mut tree = self.tree;
        // zones that nothing names any more go, and new ones come in
        let used: Vec<String> = tree.comps.iter().filter(|c| c.name != "VTIMEZONE").flat_map(|c| c.props.iter().filter_map(|p| p.param("TZID").map(str::to_string))).collect();
        tree.comps.retain(|c| c.name != "VTIMEZONE" || used.contains(&c.text("TZID")));
        Item::of(tree.with_zones()).expect("an item stays one")
    }

    pub fn text(&self) -> String {
        self.tree.write()
    }

    pub fn uid(&self) -> &str {
        &self.events[0].uid
    }

    pub fn task(&self) -> bool {
        self.events[0].task
    }

    pub fn comp(&self, which: usize) -> &Comp {
        &self.tree.comps[self.at[which]]
    }

    pub fn comp_mut(&mut self, which: usize) -> &mut Comp {
        &mut self.tree.comps[self.at[which]]
    }

    /// The event the others are exceptions of, if it's here.
    pub fn main(&self) -> Option<&Event> {
        self.events.first().filter(|e| e.rid.is_none())
    }

    pub fn repeats(&self) -> bool {
        self.main().is_some_and(Event::repeats)
    }

    /// When it's first and when it's last over: what's outside can be passed by.
    pub fn span(&self) -> (i64, i64) {
        let (mut first, mut last) = (i64::MAX, i64::MIN);
        for e in &self.events {
            let Some(s) = e.start else { continue };
            // a whole day is wherever you are, so a day's room on both sides
            let room = if s.is_day() || s.zone() == Zone::Floating { 86_400 } else { 0 };
            let len = e.length().max(1);
            first = first.min(s.at() - room);
            let mut end = s.at();
            if let Some(r) = &e.rule {
                end = r.last(s.naive()).map_or(i64::MAX, |l| s.with(l).at().max(s.at()));
            }
            for m in &e.more {
                first = first.min(m.at() - room);
                end = end.max(m.at());
            }
            last = last.max(end.saturating_add(len + room));
        }
        if first == i64::MAX { (0, 0) } else { (first, last) }
    }

    /// Every time it's between two moments.
    pub fn occs(&self, from: i64, to: i64) -> Vec<Occ> {
        let mut out = Vec::new();
        let here = time::here();
        for (which, e) in self.events.iter().enumerate() {
            let Some(s) = e.start else { continue };
            let len = e.length();
            let end_of = |w: When| match w {
                When::Day(d) => When::Day(d + Duration::days((len / 86_400).max(1))),
                w => w.at_moment(w.at() + len),
            };
            let in_view = |a: When, b: When| a.at() < to && (b.at() > from || a.at() >= from);
            if which > 0 || e.rid.is_some() || !e.repeats() {
                let end = e.end.unwrap_or_else(|| end_of(s));
                if in_view(s, end) {
                    out.push(Occ { which, rid: e.rid, start: s, end });
                }
                continue;
            }
            let zone = match s {
                When::At(_, Zone::Named(z)) => z,
                When::At(_, Zone::Utc) => Tz::UTC,
                _ => here,
            };
            let mut times: Vec<When> = match &e.rule {
                Some(r) => {
                    let (a, b) = (time::clock(from - len - 86_400, zone), time::clock(to + 86_400, zone));
                    let mut t: Vec<When> = r.times(s.naive(), a, b).into_iter().map(|t| s.with(t)).collect();
                    // the start counts even when the rule doesn't have it
                    if s.naive() >= a && !t.contains(&s) {
                        t.insert(0, s);
                    }
                    t
                }
                None => vec![s],
            };
            for m in &e.more {
                if !times.iter().any(|t| t.at() == m.at()) {
                    times.push(*m);
                }
            }
            for t in times {
                let end = end_of(t);
                if !in_view(t, end) || e.except.iter().any(|x| same(x, &t)) || self.events[1..].iter().any(|o| o.rid.as_ref().is_some_and(|r| same(r, &t))) {
                    continue;
                }
                out.push(Occ { which: 0, rid: Some(t), start: t, end });
            }
        }
        out.sort_by_key(|o| o.start.at());
        out
    }

    /// The time a key names, as far as it's there.
    pub fn occ(&self, k: &str) -> Option<Occ> {
        if k.is_empty() {
            let e = &self.events[0];
            let s = e.start?;
            return Some(Occ { which: 0, rid: if e.repeats() { Some(s) } else { e.rid }, start: s, end: e.end.unwrap_or(s) });
        }
        if let Some((which, e)) = self.events.iter().enumerate().find(|(_, e)| e.rid.as_ref().is_some_and(|r| key(r) == k)) {
            let s = e.start?;
            return Some(Occ { which, rid: e.rid, start: s, end: e.end.unwrap_or(s) });
        }
        let w = Prop::new("X", k).when()?;
        self.occs(w.at() - 1, w.at() + 1).into_iter().find(|o| o.key() == k)
    }

    /// The first time that isn't over yet, or the last there was.
    pub fn next(&self, now: i64) -> Option<Occ> {
        let (_, last) = self.span();
        let mut reach = 40 * 86_400;
        let mut from = now;
        for _ in 0..8 {
            if let Some(o) = self.occs(from, from + reach).into_iter().find(|o| o.end.at() > now) {
                return Some(o);
            }
            from += reach;
            reach *= 3;
            if from > last {
                break;
            }
        }
        // over: the last one
        let end = last.min(now + 86_400);
        self.occs(end - 800 * 86_400, end).pop().or_else(|| self.occ(""))
    }

    // ── changes ───────────────────────────────────────────────────────────

    /// The event that a time goes by, as something to change: its own start and end.
    pub fn as_shown(&self, o: &Occ) -> Event {
        let mut e = self.events[o.which].clone();
        e.start = Some(o.start);
        if !e.task {
            e.end = Some(o.end);
        }
        e
    }

    /// Writes a change: `new` is what `as_shown(o)` became. What's left of a series
    /// that was cut in two comes second.
    pub fn change(&self, o: &Occ, new: &Event, reach: Reach) -> (Item, Option<Item>) {
        let reach = if !self.repeats() { Reach::All } else { reach };
        let mut it = self.clone();
        match reach {
            Reach::This => {
                let rid = o.rid.unwrap_or(o.start);
                let i = match self.events.iter().position(|e| e.rid.as_ref().is_some_and(|r| same(r, &rid))) {
                    Some(i) => i,
                    None => {
                        let mut c = self.comp(0).clone();
                        for n in ["RRULE", "RDATE", "EXDATE", "RECURRENCE-ID", "DURATION", "X-TUBCAL-ID", "X-TUBCAL-ID-TAG"] {
                            c.drop(n);
                        }
                        let mut e = self.events[0].clone();
                        (e.rule, e.more, e.except, e.rid) = (None, vec![], vec![], Some(rid));
                        (e.start, e.end) = (Some(o.start), (!e.task).then_some(o.end));
                        c.set(Prop::of_when("RECURRENCE-ID", &rid));
                        c.set(Prop::of_when("DTSTART", &o.start));
                        if !e.task {
                            c.set(Prop::of_when("DTEND", &o.end));
                        }
                        it.tree.comps.push(c);
                        it.events.push(e);
                        it.at.push(it.tree.comps.len() - 1);
                        it.events.len() - 1
                    }
                };
                let mut e = new.clone();
                (e.rule, e.more, e.except, e.rid) = (None, vec![], vec![], Some(rid));
                e.uid = self.uid().into();
                let was = it.events[i].clone();
                e.write(it.comp_mut(i), Some(&was));
                it.events[i] = e;
                (it.tidy(), None)
            }
            Reach::All => {
                let i = if self.main().is_some() { 0 } else { o.which };
                let was = self.events[i].clone();
                let mut e = new.clone();
                e.uid = was.uid.clone();
                e.rid = was.rid;
                if was.repeats() {
                    // what was moved is this day; the first moves by as much
                    let (Some(a), Some(b), Some(first)) = (self.as_shown(o).start, new.start, was.start) else { return (it, None) };
                    e.start = Some(moved(first, a, b));
                    e.end = e.start.map(|s| ending(s, new));
                    (e.more, e.except) = (was.more.clone(), was.except.clone());
                    if new.rule == self.events[o.which].rule || o.which > 0 && new.rule.is_none() {
                        e.rule = was.rule.clone();
                    }
                    if e.rule.is_none() {
                        // it no longer comes back: the day that was changed is the one that's left
                        (e.start, e.end, e.more, e.except) = (new.start, new.end, vec![], vec![]);
                        it.keep_only(0);
                    } else {
                        if let (Some(r), Some(s)) = (&mut e.rule, e.start) {
                            follow(r, &first, &s, was.rule.as_ref() == new.rule.as_ref() || o.which > 0);
                        }
                        it.shift(&mut e, a, b);
                    }
                }
                e.write(it.comp_mut(i), Some(&was));
                it.events[i] = e;
                (it.tidy(), None)
            }
            Reach::Following => {
                let first = self.events[0].start;
                // from the first on is all of it
                if o.rid.is_some_and(|r| Some(r) == first) {
                    return self.change(o, new, Reach::All);
                }
                let (before, rest) = self.cut(o);
                let Some(rest) = rest else { return (before, None) };
                let at = rest.occ("").map(|x| Occ { which: 0, ..x });
                let made = match at {
                    Some(x) => {
                        let mut n = new.clone();
                        if n.rule == self.events[o.which].rule || o.which > 0 && n.rule.is_none() {
                            n.rule = rest.events[0].rule.clone();
                        } else if let (Some(r), Some(old)) = (&mut n.rule, &rest.events[0].rule)
                            && r.count.is_some()
                            && r.count == self.events[0].rule.as_ref().and_then(|x| x.count)
                        {
                            r.count = old.count;
                        }
                        rest.change(&x, &n, Reach::All).0
                    }
                    None => rest,
                };
                (before, Some(made))
            }
        }
    }

    /// Cuts a series at a day: what comes before, and from that day on as one of its own.
    fn cut(&self, o: &Occ) -> (Item, Option<Item>) {
        let rid = o.rid.unwrap_or(o.start);
        let was = &self.events[0];
        let Some(first) = was.start else { return (self.clone(), None) };
        let earlier = |w: &When| w.at() < rid.at();
        let end = match rid {
            When::Day(d) => (d - Duration::days(1)).and_hms_opt(23, 59, 59),
            w => Some(w.naive() - Duration::seconds(1)),
        };
        // before
        let mut a = self.clone();
        let mut e = was.clone();
        let mut left = None;
        if let Some(r) = &mut e.rule {
            if let Some(n) = r.count {
                let gone = r.times(first.naive(), first.naive(), rid.naive() - Duration::seconds(1)).len() as u32;
                left = Some(n.saturating_sub(gone).max(1));
            }
            r.count = None;
            r.until = end;
            r.until_utc = false;
            r.until_day = first.is_day();
        }
        e.more.retain(earlier);
        e.except.retain(earlier);
        e.write(a.comp_mut(0), Some(was));
        a.events[0] = e;
        a.drop_events(|x| x.rid.as_ref().is_some_and(|r| !earlier(r)));
        // from there on
        let mut b = self.clone();
        let mut e = was.clone();
        e.uid = new_uid();
        e.start = Some(match rid {
            // the same clock as the series, whatever the day's own key was
            When::At(..) => first.at_moment(rid.at()),
            d => d,
        });
        e.end = e.start.map(|s| ending(s, was));
        if let Some(r) = &mut e.rule {
            r.count = left;
        }
        e.more.retain(|w| !earlier(w));
        e.except.retain(|w| !earlier(w));
        for (i, x) in b.events.iter_mut().enumerate() {
            x.uid = e.uid.clone();
            let c = &mut b.tree.comps[b.at[i]];
            c.set(Prop::new("UID", e.uid.clone()));
            c.drop("X-TUBCAL-ID");
            c.drop("X-TUBCAL-ID-TAG");
        }
        let start_uid = b.events[0].clone();
        e.write(b.comp_mut(0), Some(&Event { uid: e.uid.clone(), start: was.start, ..start_uid }));
        b.events[0] = e;
        b.drop_events(|x| x.rid.as_ref().is_some_and(earlier));
        (a.tidy(), Some(b.tidy()))
    }

    /// Takes a time out. None when nothing is left.
    pub fn without(&self, o: &Occ, reach: Reach) -> Option<Item> {
        if !self.repeats() {
            // an exception on its own, among others
            if self.events.len() > 1 && reach == Reach::This {
                let mut it = self.clone();
                let k = o.key();
                it.drop_events(|e| e.rid.as_ref().map(key).unwrap_or_default() == k);
                return (!it.events.is_empty()).then(|| it.tidy());
            }
            return None;
        }
        match reach {
            Reach::All => None,
            Reach::This => {
                let rid = o.rid.unwrap_or(o.start);
                let mut it = self.clone();
                it.drop_events(|e| e.rid.as_ref().is_some_and(|r| same(r, &rid)));
                let was = it.events[0].clone();
                let mut e = was.clone();
                if let Some(first) = e.start {
                    e.except.push(if rid.is_day() { rid } else { first.at_moment(rid.at()) });
                }
                e.write(it.comp_mut(0), Some(&was));
                it.events[0] = e;
                let it = it.tidy();
                // the last one that was left
                let (a, b) = it.span();
                let any = b == i64::MAX || !it.occs(a - 1, b + 1).is_empty();
                any.then_some(it)
            }
            Reach::Following => {
                if o.rid.is_some_and(|r| Some(r) == self.events[0].start) {
                    return None;
                }
                let it = self.cut(o).0;
                let (a, b) = it.span();
                (!it.occs(a - 1, b + 1).is_empty()).then_some(it)
            }
        }
    }

    /// A repeating task that's done moves on to its next day; the last one stays, done.
    pub fn ticked(&self, done: bool) -> Item {
        let mut it = self.clone();
        let was = self.events[0].clone();
        let mut e = was.clone();
        if done
            && let (Some(r), Some(s)) = (&was.rule, was.start)
        {
            let next = r.times(s.naive(), s.naive() + Duration::seconds(1), s.naive() + Duration::days(366 * 12)).into_iter().find(|t| !was.except.iter().any(|x| same(x, &s.with(*t))));
            if let Some(t) = next {
                e.start = Some(s.with(t));
                if let Some(n) = e.rule.as_mut().and_then(|r| r.count.as_mut()) {
                    *n = n.saturating_sub(1).max(1);
                }
                e.write(it.comp_mut(0), Some(&was));
                it.events[0] = e;
                return it.tidy();
            }
        }
        e.done = if done { time::now() } else { 0 };
        e.write(it.comp_mut(0), Some(&was));
        it.events[0] = e;
        it.tidy()
    }

    /// Your answer, on one day or on all of them.
    pub fn answered(&self, me: &[String], answer: Answer, o: Option<&Occ>) -> Item {
        let put = |e: &mut Event| {
            for g in &mut e.guests {
                if me.iter().any(|m| g.is(m)) {
                    g.answer = answer;
                }
            }
        };
        if let Some(o) = o.filter(|_| self.repeats()) {
            let mut e = self.as_shown(o);
            put(&mut e);
            return self.change(o, &e, Reach::This).0;
        }
        let mut it = self.clone();
        for i in 0..it.events.len() {
            let was = it.events[i].clone();
            let mut e = was.clone();
            put(&mut e);
            e.write(it.comp_mut(i), Some(&was));
            it.events[i] = e;
        }
        it.tidy()
    }

    fn drop_events(&mut self, gone: impl Fn(&Event) -> bool) {
        let out: Vec<usize> = (0..self.events.len()).filter(|i| gone(&self.events[*i])).map(|i| self.at[i]).collect();
        let mut n = 0;
        self.tree.comps.retain(|_| {
            n += 1;
            !out.contains(&(n - 1))
        });
        if let Some(it) = Item::of(self.tree.clone()) {
            *self = it;
        } else {
            (self.events, self.at) = (vec![], vec![]);
        }
    }

    fn keep_only(&mut self, which: usize) {
        let at = self.at[which];
        let mut n = 0;
        self.tree.comps.retain(|c| {
            n += 1;
            c.name == "VTIMEZONE" || n - 1 == at
        });
        if let Some(it) = Item::of(self.tree.clone()) {
            *self = it;
        }
    }

    /// After a series moved from `a` to `b`: its exceptions move along, and those that
    /// stand for days it no longer has are dropped.
    fn shift(&mut self, e: &mut Event, a: When, b: When) {
        let Some(first) = e.start else { return };
        if a == b && self.events[0].rule == e.rule {
            return;
        }
        let m = |w: &When| if a == b { *w } else { moved(*w, a, b) };
        let day = a.is_day() != b.is_day();
        for w in e.except.iter_mut().chain(e.more.iter_mut()) {
            *w = m(w);
        }
        let has = |w: &When| match &e.rule {
            Some(r) => same(w, &first) || r.times(first.naive(), w.naive(), w.naive()).contains(&w.naive()),
            None => false,
        } || e.more.iter().any(|x| same(x, w));
        let mut gone = Vec::new();
        for i in 1..self.events.len() {
            let Some(r) = self.events[i].rid else { continue };
            let to = m(&r);
            if day || !has(&to) {
                gone.push(r);
                continue;
            }
            // one that was only different in its words goes with the others
            let was = self.events[i].clone();
            let mut x = was.clone();
            x.rid = Some(to);
            if was.start == Some(r) {
                x.start = Some(to);
                x.end = Some(ending(to, &was));
            }
            x.write(self.comp_mut(i), Some(&was));
            self.events[i] = x;
        }
        let except: Vec<When> = e.except.iter().filter(|w| has(w)).copied().collect();
        e.except = except;
        self.drop_events(|x| x.rid.is_some_and(|r| gone.contains(&r)));
    }
}

/// The same day of a series: by the moment, or by the day when one is only that.
pub fn same(a: &When, b: &When) -> bool {
    if a.is_day() || b.is_day() { a.naive().date() == b.naive().date() } else { a.at() == b.at() }
}

/// `w`, moved as `a` was to `b`. Between days and hours, it takes b's hour.
fn moved(w: When, a: When, b: When) -> When {
    match (a, b) {
        (When::Day(x), When::Day(y)) => When::Day(w.naive().date() + (y - x)),
        (a, When::Day(y)) => When::Day(w.naive().date() + (y - a.naive().date())),
        (When::Day(x), b) => b.with((w.naive().date() + (b.naive().date() - x)).and_time(b.naive().time())),
        // the difference on the clock, not in hours, or a change of the clocks would move it
        (a, b) if a.zone() == b.zone() => w.with(w.naive() + (b.naive() - a.naive())),
        (a, b) => {
            let days = b.naive().date() - b.at_moment(a.at()).naive().date();
            let t = b.at_moment(w.at()).naive().date() + days;
            b.with(t.and_time(b.naive().time()))
        }
    }
}

/// The end of something that begins at `s` and lasts as long as `like`.
pub fn ending(s: When, like: &Event) -> When {
    match s {
        When::Day(d) => When::Day(d + Duration::days(if like.is_day() { (like.length() / 86_400).max(1) } else { 1 })),
        s => s.at_moment(s.at() + if like.is_day() { 3600 } else { like.length() }),
    }
}

/// "Every Monday" becomes "every Tuesday" when it's moved by a day.
fn follow(r: &mut Rule, from: &When, to: &When, untouched: bool) {
    let days = (to.naive().date() - from.naive().date()).num_days();
    if !untouched {
        return;
    }
    if let (Some(u), true) = (&mut r.until, !r.until_day) {
        // still the same number of times
        *u += to.naive() - from.naive();
    } else if let Some(u) = &mut r.until {
        *u += Duration::days(days);
    }
    if days == 0 {
        return;
    }
    match r.freq {
        Freq::Weekly if r.days.iter().all(|d| d.n == 0) => {
            let n = days.rem_euclid(7) as usize;
            for d in &mut r.days {
                for _ in 0..n {
                    d.day = d.day.succ();
                }
            }
        }
        Freq::Monthly | Freq::Yearly => {
            use chrono::Datelike;
            if r.month_days.len() == 1 && r.days.is_empty() {
                r.month_days = vec![to.naive().day() as i32];
            }
            if r.months.len() == 1 {
                r.months = vec![to.naive().month()];
            }
            if let ([d], true) = (r.days.as_mut_slice(), r.picks.is_empty())
                && d.n != 0
            {
                d.day = to.naive().weekday();
                let day = to.naive().day();
                let last = time::month_end(to.naive().date()).day();
                d.n = if d.n < 0 && day + 7 > last { -1 } else { ((day - 1) / 7 + 1) as i32 };
            }
        }
        _ => {}
    }
}

impl Item {
    /// The name an event goes by among the others, where its server only has a copy of it:
    /// without the people, who would be written to from there. Who's asked is kept here.
    pub fn copied(&self) -> Option<String> {
        self.at.first().map(|_| self.comp(0).text(COPY)).filter(|n| !n.is_empty())
    }

    pub fn as_copy(&self, name: &str) -> Item {
        let mut it = self.clone();
        (0..it.events.len()).for_each(|i| it.comp_mut(i).set(Prop::new(COPY, name)));
        it
    }

    /// Something new that nobody may hear of from its server: it's somebody else's, or it
    /// came out of a file. Gives the name it goes by.
    pub fn quiet(&self, mine: &[String]) -> Option<String> {
        let theirs = |e: &Event| e.host.as_ref().is_some_and(|h| !h.email.is_empty() && !mine.iter().any(|m| h.is(m)));
        self.copied().or_else(|| self.events.iter().any(theirs).then(|| self.uid().to_string()))
    }

    /// How often it was sent out changed. `day`: that of one of its days alone.
    pub fn sequence(&self, day: Option<&When>) -> u32 {
        let n = |e: &Event| self.events.iter().position(|x| std::ptr::eq(x, e)).map_or(0, |i| seq(&self.tree.comps[self.at[i]]).0);
        let one = day.and_then(|d| self.events.iter().find(|e| e.rid.as_ref().map(key) == Some(key(d))));
        one.or(self.main()).or(self.events.first()).map_or(0, n)
    }
}

fn seq(c: &Comp) -> (u32, String) {
    (c.text("SEQUENCE").parse().unwrap_or(0), c.text("LAST-MODIFIED"))
}

/// A UID for something that came without one, the same each time it's read.
fn made_up(c: &Comp) -> String {
    use sha2::{Digest, Sha256};
    let mut c = c.clone();
    c.drop("DTSTAMP");
    c.drop("LAST-MODIFIED");
    let h = Sha256::digest(c.write().as_bytes());
    format!("{}@tubcal", h.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>())
}

pub fn new_uid() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// Something on whole days, or an hour from a time on.
pub fn blank(start: When) -> Event {
    let mut e = Event { uid: new_uid(), start: Some(start), ..Default::default() };
    e.end = Some(match start {
        When::Day(d) => When::Day(d + Duration::days(1)),
        s => s.at_moment(s.at() + 3600),
    });
    e
}

/// The last day something is on, for whole days and for what ends at midnight.
pub fn last_day(start: NaiveDateTime, end: NaiveDateTime) -> chrono::NaiveDate {
    if end > start && end.time() == NaiveTime::MIN { end.date() - Duration::days(1) } else { end.date() }
}

#[cfg(test)]
#[path = "event_tests.rs"]
mod tests;

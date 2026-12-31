//! The iCalendar format (RFC 5545), read into a tree and written back. What
//! Tubcal doesn't know stays in the tree, so an event that comes back to a server
//! has everything it came with.

use super::time::{When, Zone, zone_named};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use chrono_tz::Tz;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Prop {
    pub name: String,
    pub params: Vec<(String, Vec<String>)>,
    /// As it's written: text still has its backslashes.
    pub value: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Comp {
    pub name: String,
    pub props: Vec<Prop>,
    pub comps: Vec<Comp>,
}

/// Deeper or longer than any calendar is.
const DEEPEST: usize = 8;
const LONGEST: usize = 400_000;

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            }
        } else if !c.is_control() || matches!(c, '\n' | '\t') {
            out.push(c);
        }
    }
    out
}

impl Prop {
    pub fn new(name: &str, value: impl Into<String>) -> Prop {
        Prop { name: name.into(), params: vec![], value: value.into() }
    }

    pub fn words(name: &str, text: &str) -> Prop {
        Prop::new(name, escape(text))
    }

    pub fn with(mut self, k: &str, v: &str) -> Prop {
        self.params.push((k.into(), vec![v.into()]));
        self
    }

    pub fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).and_then(|(_, v)| v.first()).map(String::as_str)
    }

    pub fn text(&self) -> String {
        unescape(&self.value)
    }

    /// A date or a time, with the zone it's in.
    pub fn when(&self) -> Option<When> {
        self.whens().into_iter().next()
    }

    /// Every date in it (RDATE and EXDATE can hold several, and periods).
    pub fn whens(&self) -> Vec<When> {
        let zone = self.param("TZID").and_then(zone_named);
        self.value.split(',').filter_map(|v| read_when(v.split('/').next().unwrap_or(v), zone, self.param("TZID").is_some())).take(2000).collect()
    }

    pub fn of_when(name: &str, w: &When) -> Prop {
        match w {
            When::Day(d) => Prop::new(name, d.format("%Y%m%d").to_string()).with("VALUE", "DATE"),
            When::At(t, Zone::Utc) => Prop::new(name, t.format("%Y%m%dT%H%M%SZ").to_string()),
            When::At(t, Zone::Floating) => Prop::new(name, t.format("%Y%m%dT%H%M%S").to_string()),
            When::At(t, Zone::Named(z)) if *z == Tz::UTC => Prop::new(name, t.format("%Y%m%dT%H%M%SZ").to_string()),
            When::At(t, Zone::Named(z)) => Prop::new(name, t.format("%Y%m%dT%H%M%S").to_string()).with("TZID", z.name()),
        }
    }

    fn write(&self, out: &mut String) {
        let mut line = self.name.clone();
        for (k, v) in &self.params {
            line.push(';');
            line.push_str(k);
            line.push('=');
            for (i, x) in v.iter().enumerate() {
                if i > 0 {
                    line.push(',');
                }
                // a quote can't be in a parameter at all (RFC 6868 has ways to write one)
                let x: String = x.replace('^', "^^").replace('\n', "^n").replace('"', "^'").chars().filter(|c| !c.is_control()).collect();
                if x.contains([':', ';', ',']) {
                    line.push('"');
                    line.push_str(&x);
                    line.push('"');
                } else {
                    line.push_str(&x);
                }
            }
        }
        line.push(':');
        line.extend(self.value.chars().filter(|c| !matches!(c, '\r' | '\n')));
        // no more than 75 bytes a line
        let mut width = 0;
        for c in line.chars() {
            let n = c.len_utf8();
            if width + n > 74 {
                out.push_str("\r\n ");
                width = 1;
            }
            out.push(c);
            width += n;
        }
        out.push_str("\r\n");
    }
}

fn read_when(v: &str, zone: Option<Tz>, named: bool) -> Option<When> {
    let v = v.trim();
    let utc = v.ends_with(['Z', 'z']);
    let v = v.trim_end_matches(['Z', 'z']);
    // some write 2026-01-31T09:00:00
    let v: String = v.chars().filter(|c| !matches!(c, '-' | ':')).collect();
    let ok = |y: i32| (1000..=9000).contains(&y);
    // midnight at the end of a day, as some write it
    if let Some(d) = v.strip_suffix("T240000").or_else(|| v.strip_suffix("T2400")) {
        let next = NaiveDate::parse_from_str(d, "%Y%m%d").ok()?.succ_opt()?;
        return read_when(&format!("{}T000000{}", next.format("%Y%m%d"), if utc { "Z" } else { "" }), zone, named);
    }
    if let Ok(t) = NaiveDateTime::parse_from_str(&v, "%Y%m%dT%H%M%S").or_else(|_| NaiveDateTime::parse_from_str(&format!("{v}00"), "%Y%m%dT%H%M%S")) {
        if !ok(t.year()) {
            return None;
        }
        let zone = if utc {
            Zone::Utc
        } else if let Some(z) = zone {
            Zone::Named(z)
        } else {
            // a zone nobody knows: the hour as written is the best guess there is
            let _ = named;
            Zone::Floating
        };
        return Some(When::At(t.with_nanosecond(0)?, zone));
    }
    NaiveDate::parse_from_str(&v, "%Y%m%d").ok().filter(|d| ok(d.year())).map(When::Day)
}

/// "P1DT2H", "-PT15M", "P2W" in seconds.
pub fn read_length(s: &str) -> Option<i64> {
    let s = s.trim().to_ascii_uppercase();
    let (sign, s) = match s.strip_prefix('-') {
        Some(r) => (-1, r.to_string()),
        None => (1, s.trim_start_matches('+').to_string()),
    };
    let mut total = 0i64;
    let mut num = String::new();
    let mut any = false;
    for c in s.strip_prefix('P')?.chars() {
        match c {
            '0'..='9' => num.push(c),
            'T' => {}
            'W' | 'D' | 'H' | 'M' | 'S' => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                any = true;
                total = total.checked_add(n.checked_mul(match c {
                    'W' => 604_800,
                    'D' => 86_400,
                    'H' => 3600,
                    'M' => 60,
                    _ => 1,
                })?)?;
            }
            _ => return None,
        }
    }
    (any && total < 400 * 366 * 86_400).then_some(sign * total)
}

pub fn write_length(secs: i64) -> String {
    let (sign, s) = if secs < 0 { ("-", -secs) } else { ("", secs) };
    if s == 0 {
        return "PT0S".into();
    }
    if s % 604_800 == 0 {
        return format!("{sign}P{}W", s / 604_800);
    }
    let (d, h, m, x) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60, s % 60);
    let mut out = format!("{sign}P");
    if d > 0 {
        out += &format!("{d}D");
    }
    if h + m + x > 0 {
        out.push('T');
        for (n, u) in [(h, 'H'), (m, 'M'), (x, 'S')] {
            if n > 0 {
                out += &format!("{n}{u}");
            }
        }
    }
    out
}

fn read_line(line: &str) -> Option<Prop> {
    let end = line.find([';', ':'])?;
    let name = line[..end].trim().to_ascii_uppercase();
    // "item1.X-ABC": a group before the name
    let name = name.rsplit('.').next().unwrap_or("").to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let mut p = Prop { name, params: vec![], value: String::new() };
    let mut rest = &line[end..];
    while let Some(r) = rest.strip_prefix(';') {
        let mut quoted = false;
        // the parameter ends at the first ; or : that isn't between quotes
        let stop = r.char_indices().find(|(_, c)| {
            if *c == '"' {
                quoted = !quoted;
            }
            !quoted && matches!(c, ';' | ':')
        });
        let (part, after) = match stop {
            Some((i, _)) => (&r[..i], &r[i..]),
            // a quote that never closes: the first colon will do
            None => {
                let i = r.find(':')?;
                (&r[..i], &r[i..])
            }
        };
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        let mut vals = vec![String::new()];
        let mut q = false;
        for c in v.chars() {
            match c {
                '"' => q = !q,
                ',' if !q => vals.push(String::new()),
                c => vals.last_mut().unwrap().push(c),
            }
        }
        let vals = vals.into_iter().map(|v| v.replace("^n", "\n").replace("^'", "\"").replace("^^", "^")).collect();
        if p.params.len() < 40 {
            p.params.push((k.trim().to_ascii_uppercase(), vals));
        }
        rest = after;
    }
    p.value = rest.strip_prefix(':')?.to_string();
    Some(p)
}

/// Everything in a file, whatever is around it. Lines that say nothing are skipped.
pub fn parse(text: &str) -> Vec<Comp> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match raw.strip_prefix([' ', '\t']) {
            Some(more) if !lines.is_empty() => {
                let last = lines.last_mut().unwrap();
                if last.len() < LONGEST {
                    last.push_str(more);
                }
            }
            _ if raw.is_empty() => {}
            _ => lines.push(raw.to_string()),
        }
    }
    let mut done: Vec<Comp> = Vec::new();
    let mut open: Vec<Comp> = Vec::new();
    let mut skipped = 0;
    for line in &lines {
        let up = line.get(..6).unwrap_or("").to_ascii_uppercase();
        if up == "BEGIN:" {
            if open.len() >= DEEPEST {
                skipped += 1;
                continue;
            }
            open.push(Comp { name: line[6..].trim().to_ascii_uppercase(), ..Default::default() });
        } else if up.starts_with("END:") {
            if skipped > 0 {
                skipped -= 1;
                continue;
            }
            // an END nobody began is nothing; one that skips some closes them too
            let name = line[4..].trim().to_ascii_uppercase();
            if !open.iter().any(|c| c.name == name) {
                continue;
            }
            while let Some(c) = open.pop() {
                let this = c.name == name;
                match open.last_mut() {
                    Some(over) => over.comps.push(c),
                    None => done.push(c),
                }
                if this {
                    break;
                }
            }
        } else if skipped == 0
            && let Some(c) = open.last_mut()
            && let Some(p) = read_line(line)
        {
            c.props.push(p);
        }
    }
    // a file cut short still has what came before
    while let Some(c) = open.pop() {
        match open.last_mut() {
            Some(over) => over.comps.push(c),
            None => done.push(c),
        }
    }
    done
}

impl Comp {
    pub fn new(name: &str) -> Comp {
        Comp { name: name.into(), ..Default::default() }
    }

    pub fn prop(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> {
        self.props.iter().filter(move |p| p.name == name)
    }

    pub fn text(&self, name: &str) -> String {
        self.prop(name).map(Prop::text).unwrap_or_default()
    }

    /// Puts it in the place of the one that's there. An empty value takes it out.
    pub fn set(&mut self, p: Prop) {
        if p.value.is_empty() {
            return self.drop(&p.name.clone());
        }
        match self.props.iter().position(|x| x.name == p.name) {
            Some(i) => {
                self.props[i] = p;
                let name = self.props[i].name.clone();
                let mut n = 0;
                self.props.retain(|x| {
                    n += usize::from(x.name == name);
                    x.name != name || n == 1
                });
            }
            None => self.props.push(p),
        }
    }

    pub fn drop(&mut self, name: &str) {
        self.props.retain(|p| p.name != name);
    }

    pub fn write_to(&self, out: &mut String) {
        out.push_str("BEGIN:");
        out.push_str(&self.name);
        out.push_str("\r\n");
        for p in &self.props {
            p.write(out);
        }
        for c in &self.comps {
            c.write_to(out);
        }
        out.push_str("END:");
        out.push_str(&self.name);
        out.push_str("\r\n");
    }

    pub fn write(&self) -> String {
        let mut s = String::new();
        self.write_to(&mut s);
        s
    }

    /// An empty calendar file.
    pub fn calendar() -> Comp {
        Comp {
            name: "VCALENDAR".into(),
            props: vec![Prop::new("VERSION", "2.0"), Prop::new("PRODID", concat!("-//Tubcal//Tubcal ", env!("CARGO_PKG_VERSION"), "//EN")), Prop::new("CALSCALE", "GREGORIAN")],
            comps: vec![],
        }
    }

    /// The zones its times name, each with its rules, as servers want them.
    pub fn with_zones(mut self) -> Comp {
        let have: Vec<String> = self.comps.iter().filter(|c| c.name == "VTIMEZONE").map(|c| c.text("TZID")).collect();
        let mut want: Vec<(Tz, i32)> = Vec::new();
        for c in self.comps.iter().filter(|c| c.name != "VTIMEZONE") {
            for p in &c.props {
                let Some(id) = p.param("TZID") else { continue };
                if have.iter().any(|h| h == id) {
                    continue;
                }
                if let (Ok(z), Some(w)) = (id.parse::<Tz>(), p.when()) {
                    let y = w.naive().year();
                    match want.iter_mut().find(|(x, _)| *x == z) {
                        Some((_, first)) => *first = y.min(*first),
                        None => want.push((z, y)),
                    }
                }
            }
        }
        for (z, y) in want.into_iter().rev() {
            // from the year before: in January the clocks go by the autumn's change
            self.comps.insert(0, zone(z, y - 1));
        }
        self
    }
}

/// A zone's rules from a year on, as a VTIMEZONE: when its clocks change this year
/// and every one after, or that they don't.
pub fn zone(tz: Tz, year: i32) -> Comp {
    let mut out = Comp::new("VTIMEZONE");
    out.props.push(Prop::new("TZID", tz.name()));
    let off = |s: i32| {
        let (sign, a) = if s < 0 { ('-', -s) } else { ('+', s) };
        if a % 60 == 0 { format!("{sign}{:02}{:02}", a / 3600, a % 3600 / 60) } else { format!("{sign}{:02}{:02}{:02}", a / 3600, a % 3600 / 60, a % 60) }
    };
    let day = |y: i32, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default().and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
    let changes = |y: i32| {
        let mut found: Vec<(i64, i32, i32)> = Vec::new();
        let (mut t, end) = (day(y, 1, 1), day(y + 1, 1, 1));
        while t < end {
            let next = t + 86_400;
            let (a, b) = (super::time::offset(tz, t), super::time::offset(tz, next));
            if a != b {
                let (mut lo, mut hi) = (t, next);
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    if super::time::offset(tz, mid) == a { lo = mid } else { hi = mid }
                }
                found.push((hi, a, b));
            }
            t = next;
        }
        found
    };
    // the rules as they are now: old years' changes are as good as gone
    let years: Vec<i32> = vec![year.clamp(1971, 2037)];
    let found = changes(years[0]);
    let standard = found.iter().map(|(_, a, b)| *a.min(b)).min();
    if found.len() == 2 {
        for (at, a, b) in found {
            let t = NaiveDateTime::default() + Duration::seconds(at + i64::from(a));
            let mut c = Comp::new(if Some(b) == standard { "STANDARD" } else { "DAYLIGHT" });
            c.props.push(Prop::new("DTSTART", t.format("%Y%m%dT%H%M%S").to_string()));
            let last = super::time::month_end(t.date()).day();
            let n = if t.day() + 7 > last { -1 } else { ((t.day() - 1) / 7 + 1) as i32 };
            let code = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][t.weekday().num_days_from_monday() as usize];
            c.props.push(Prop::new("RRULE", format!("FREQ=YEARLY;BYMONTH={};BYDAY={n}{code}", t.month())));
            c.props.push(Prop::new("TZOFFSETFROM", off(a)));
            c.props.push(Prop::new("TZOFFSETTO", off(b)));
            out.comps.push(c);
        }
    } else {
        let now = super::time::offset(tz, day(years[0], 7, 1));
        let mut c = Comp::new("STANDARD");
        c.props.push(Prop::new("DTSTART", "19700101T000000"));
        c.props.push(Prop::new("TZOFFSETFROM", off(now)));
        c.props.push(Prop::new("TZOFFSETTO", off(now)));
        out.comps.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a@b\r\nDTSTART;TZID=Europe/Lisbon:20261231T090000\r\nSUMMARY:Tea\\, cake\\; and\\nrest\r\nATTENDEE;CN=\"Doe, Ann\";PARTSTAT=ACCEPTED:mailto:ann@tubcal.test\r\nX-ODD;P=1:left alo\r\n ne\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn midnight_can_be_the_end_of_a_day() {
        let at = |v: &str| Prop::new("DTEND", v).when().map(|w| w.naive().format("%Y-%m-%d %H:%M").to_string());
        assert_eq!(at("20261231T240000Z").as_deref(), Some("2027-01-01 00:00"));
        assert_eq!((at("2026-12-31T24:00"), at("20261399T240000")), (Some("2027-01-01 00:00".into()), None));
    }

    #[test]
    fn read_and_written_back_the_same() {
        let c = parse(ONE);
        let e = &c[0].comps[0];
        assert_eq!(e.text("SUMMARY"), "Tea, cake; and\nrest");
        assert_eq!(e.prop("ATTENDEE").unwrap().param("cn"), Some("Doe, Ann"));
        assert_eq!(e.text("X-ODD"), "left alone");
        assert_eq!(c[0].write(), ONE.replace("left alo\r\n ne", "left alone"));
    }

    #[test]
    fn long_lines_are_folded_between_letters() {
        let mut c = Comp::new("VEVENT");
        let words = "日本の夏は暑い。".repeat(30);
        c.set(Prop::words("SUMMARY", &words));
        let s = c.write();
        assert!(s.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(parse(&s)[0].text("SUMMARY"), words);
    }

    #[test]
    fn strange_files_are_survived() {
        assert!(parse("").is_empty());
        assert!(parse("hello\nEND:VEVENT\n:::").is_empty());
        let cut = parse("BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:half");
        assert_eq!(cut[0].comps[0].text("SUMMARY"), "half");
        let deep = "BEGIN:X\n".repeat(5000) + &"END:X\n".repeat(5000);
        assert_eq!(parse(&deep).len(), 1);
        assert!(parse("BEGIN:VEVENT\nATTENDEE;CN=\"never closed:mailto:a@b\nSUMMARY:x\nEND:VEVENT")[0].text("SUMMARY") == "x");
    }

    #[test]
    fn times() {
        let w = |l: &str| read_line(l).unwrap().when();
        let t = |s| NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S").unwrap();
        assert_eq!(w("DTSTART;VALUE=DATE:20260301"), NaiveDate::from_ymd_opt(2026, 3, 1).map(When::Day));
        assert_eq!(w("DTSTART:20260301T100000Z"), Some(When::At(t("20260301T100000"), Zone::Utc)));
        assert_eq!(w("DTSTART:20260301T100000"), Some(When::At(t("20260301T100000"), Zone::Floating)));
        assert_eq!(w("DTSTART;TZID=GMT Standard Time:20260301T100000"), Some(When::At(t("20260301T100000"), Zone::Named(Tz::Europe__London))));
        assert_eq!(w("DTSTART:rubbish"), None);
        assert_eq!(read_line("EXDATE;TZID=Europe/Paris:20260301T100000,20260308T100000").unwrap().whens().len(), 2);
    }

    #[test]
    fn lengths() {
        for (s, n) in [("PT15M", 900), ("-PT15M", -900), ("P1DT2H", 93_600), ("P2W", 1_209_600), ("PT0S", 0)] {
            assert_eq!(read_length(s), Some(n));
            assert_eq!(write_length(n), s);
        }
        assert_eq!(read_length("15M"), None);
        assert_eq!(read_length("P"), None);
        assert_eq!(read_length("P99999999999999D"), None);
    }

    #[test]
    fn a_zone_is_written_with_its_rules() {
        let z = zone(Tz::Europe__Lisbon, 2026).write();
        assert!(z.contains("RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU") && z.contains("DTSTART:20260329T010000") && z.contains("TZOFFSETTO:+0100"), "{z}");
        assert!(z.contains("RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU"));
        let ny = zone(Tz::America__New_York, 2026).write();
        assert!(ny.contains("BYMONTH=3;BYDAY=2SU") && ny.contains("BYMONTH=11;BYDAY=1SU") && ny.contains("TZOFFSETFROM:-0500"), "{ny}");
        let tokyo = zone(Tz::Asia__Tokyo, 2026).write();
        assert!(!tokyo.contains("RRULE") && tokyo.contains("TZOFFSETTO:+0900"));
    }
}

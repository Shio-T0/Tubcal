//! What a line you type means: "dentist tuesday 3pm at Rua Nova", "trip fri to sun",
//! "choir every monday 19:30-21:00 #home", "todo pay rent on the 1st".
//!
//! The line is taken word by word; what's understood is taken out of it, and what's
//! left is the title. What it understood is shown while you type, so a wrong guess is
//! seen before it's kept.

use super::event::{Event, Guest, blank};
use super::rule::{Freq, Nth, Rule};
use super::time::{self, When, Zone, add_months, month_end, zone_named};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};

#[derive(Debug, Clone, PartialEq)]
pub struct Quick {
    pub event: Event,
    /// "#work": which calendar, by the start of its name.
    pub calendar: String,
    /// It said when.
    pub dated: bool,
    /// A day was said; an hour; and how long, or until when.
    pub day: bool,
    pub hour: bool,
    pub long: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Word {
    /// As typed, and small without the comma after it.
    raw: String,
    low: String,
    used: bool,
}

const DAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Mon),
    ("tuesday", Weekday::Tue),
    ("wednesday", Weekday::Wed),
    ("thursday", Weekday::Thu),
    ("friday", Weekday::Fri),
    ("saturday", Weekday::Sat),
    ("sunday", Weekday::Sun),
];
const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

pub(super) fn weekday(w: &str) -> Option<Weekday> {
    let w = w.strip_suffix('.').unwrap_or(w);
    let one = |w: &str| DAYS.iter().find(|(n, _)| *n == w || (w.len() >= 3 && w.len() <= 5 && n.starts_with(w) && w != "sund" && w != "mond" && w != "frid")).map(|(_, d)| *d);
    one(w).or_else(|| w.strip_suffix('s').filter(|w| w.len() >= 6).and_then(one))
}

pub(super) fn month(w: &str) -> Option<u32> {
    let w = w.strip_suffix('.').unwrap_or(w);
    if w == "sept" {
        return Some(9);
    }
    MONTHS.iter().position(|m| *m == w || w.len() == 3 && m.starts_with(w)).map(|i| i as u32 + 1)
}

pub(super) fn number(w: &str) -> Option<i64> {
    const N: [&str; 13] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    match w {
        "a" | "an" => Some(1),
        "other" => Some(2),
        "couple" => Some(2),
        "fifteen" => Some(15),
        "twenty" => Some(20),
        "thirty" => Some(30),
        "forty-five" => Some(45),
        "sixty" => Some(60),
        "ninety" => Some(90),
        _ => N.iter().position(|n| *n == w).map(|n| n as i64).or_else(|| (w.len() <= 4).then(|| w.parse().ok()).flatten()),
    }
}

/// "3", "3rd", "31st": a day of the month. The second says it was an ordinal.
fn day_number(w: &str) -> Option<(u32, bool)> {
    let (n, ord) = match ["st", "nd", "rd", "th"].iter().find_map(|s| w.strip_suffix(s)) {
        Some(n) => (n, true),
        None => (w, false),
    };
    let n: u32 = (n.len() <= 2).then(|| n.parse().ok()).flatten()?;
    (1..=31).contains(&n).then_some((n, ord))
}

/// How long a unit is: minutes, or months for the long ones.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Unit {
    Minutes(i64),
    Days(i64),
    Months(i32),
}

pub(super) fn unit(w: &str) -> Option<Unit> {
    Some(match w {
        "m" | "min" | "mins" | "minute" | "minutes" => Unit::Minutes(1),
        "h" | "hr" | "hrs" | "hour" | "hours" => Unit::Minutes(60),
        "d" | "day" | "days" | "night" | "nights" => Unit::Days(1),
        "w" | "week" | "weeks" | "wk" | "wks" => Unit::Days(7),
        "month" | "months" => Unit::Months(1),
        "y" | "year" | "years" => Unit::Months(12),
        _ => return None,
    })
}

/// "45min", "1h30", "2h", "1.5h", "90m": a length in one word.
fn stuck(w: &str) -> Option<(i64, Unit)> {
    let at = w.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')?;
    let (n, u) = w.split_at(at);
    if n.is_empty() {
        return None;
    }
    if let Some(m) = u.strip_prefix('h').filter(|m| !m.is_empty()).and_then(|m| m.trim_end_matches('m').parse::<i64>().ok()) {
        return Some((n.parse::<i64>().ok()? * 60 + m, Unit::Minutes(1)));
    }
    let u = unit(u)?;
    match n.parse::<i64>() {
        Ok(n) => Some((n, u)),
        Err(_) => match u {
            Unit::Minutes(m) => Some(((n.replace(',', ".").parse::<f64>().ok()? * m as f64).round() as i64, Unit::Minutes(1))),
            _ => None,
        },
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Clock {
    pub(super) t: NaiveTime,
    /// "3" alone could be either; "15", "3pm" and "3:00" (nearly) can't.
    pub(super) vague: bool,
}

/// "3pm", "3:30", "15h30", "9", "noon".
pub(super) fn clock(w: &str) -> Option<Clock> {
    let exact = |h: u32, m: u32| NaiveTime::from_hms_opt(h, m, 0).map(|t| Clock { t, vague: false });
    match w {
        "noon" | "midday" => return exact(12, 0),
        "midnight" => return exact(0, 0),
        _ => {}
    }
    let (body, half) = match w.strip_suffix("pm").or_else(|| w.strip_suffix("p.m.")).or_else(|| w.strip_suffix("p.m")) {
        Some(b) => (b, Some(true)),
        None => match w.strip_suffix("am").or_else(|| w.strip_suffix("a.m.")).or_else(|| w.strip_suffix("a.m")) {
            Some(b) => (b, Some(false)),
            None => (w, None),
        },
    };
    let body = body.trim_end_matches('.');
    let (h, m, whole) = if let Some((h, m)) = body.split_once(':').or_else(|| body.split_once('h').filter(|(_, m)| m.is_empty() || m.len() == 2)).or_else(|| if half.is_some() { body.split_once('.') } else { None }) {
        if m.len() != 2 && !m.is_empty() {
            return None;
        }
        (h.parse::<u32>().ok()?, if m.is_empty() { 0 } else { m.parse::<u32>().ok()? }, true)
    } else {
        if body.is_empty() || body.len() > 2 || !body.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (body.parse::<u32>().ok()?, 0, false)
    };
    match half {
        Some(pm) => {
            if h == 0 || h > 12 {
                return None;
            }
            exact(h % 12 + if pm { 12 } else { 0 }, m)
        }
        None => {
            let t = NaiveTime::from_hms_opt(if h == 24 && m == 0 { 0 } else { h }, m, 0)?;
            // "03:00" and "15" are clear; "3:30" is most likely the afternoon's
            let vague = (1..=12).contains(&h) && !body.starts_with('0') && !body.contains('h') || h <= 12 && !whole && !body.starts_with('0');
            Some(Clock { t, vague })
        }
    }
}

/// A vague hour is meant for when people do things: 7 to 11 in the morning, 12 to 6 later.
fn likely(c: Clock, late: Option<bool>) -> NaiveTime {
    use chrono::Timelike;
    let h = c.t.hour();
    let up = |t: NaiveTime| if t.hour() < 12 { t + Duration::hours(12) } else { t };
    if !c.vague {
        return c.t;
    }
    match late {
        Some(true) => up(c.t),
        Some(false) => {
            if h == 12 {
                c.t - Duration::hours(12)
            } else {
                c.t
            }
        }
        None if (1..=6).contains(&h) => up(c.t),
        None => c.t,
    }
}

/// The word in a title that says whether it's of the evening (true) or of the morning:
/// "dinner at 8" isn't at breakfast time.
pub(super) fn usual(title: &str) -> Option<(&'static str, bool)> {
    const WHEN: [(&str, bool); 16] = [("dinner", true), ("supper", true), ("drinks", true), ("party", true), ("concert", true), ("gig", true), ("cinema", true), ("movie", true), ("film", true), ("theatre", true), ("theater", true), ("opera", true), ("ballet", true), ("nightcap", true), ("breakfast", false), ("sunrise", false)];
    let t = title.to_lowercase();
    let w: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).collect();
    WHEN.into_iter().find(|(x, _)| w.contains(x))
}

/// People in the United States write the month first.
fn month_first() -> bool {
    let z = time::here().name();
    z.starts_with("US/")
        || matches!(z, "America/New_York" | "America/Chicago" | "America/Denver" | "America/Los_Angeles" | "America/Phoenix" | "America/Detroit" | "America/Anchorage" | "America/Boise" | "Pacific/Honolulu")
        || z.starts_with("America/Indiana") || z.starts_with("America/Kentucky") || z.starts_with("America/North_Dakota")
}

/// "2027-01-05", "5/1", "5/1/27", "5.1.2027".
fn written(w: &str, today: NaiveDate) -> Option<NaiveDate> {
    if let Ok(d) = NaiveDate::parse_from_str(w, "%Y-%m-%d") {
        return Some(d);
    }
    let sep = if w.contains('/') { '/' } else { '.' };
    let p: Vec<&str> = w.split(sep).filter(|p| !p.is_empty()).collect();
    if p.len() < 2 || p.len() > 3 || sep == '.' && p.len() == 2 && !w.ends_with('.') {
        return None;
    }
    let n: Vec<u32> = p.iter().map(|p| if p.len() <= 4 { p.parse().ok() } else { None }).collect::<Option<_>>()?;
    let (d, m) = if (month_first() && sep == '/' || n[1] > 12) && n[0] <= 12 { (n[1], n[0]) } else { (n[0], n[1]) };
    match n.get(2) {
        Some(y) => NaiveDate::from_ymd_opt(if *y < 100 { 2000 + *y as i32 } else { *y as i32 }, m, d),
        None => ahead(today, m, d),
    }
}

/// The next time a day of the year comes; one that's just gone is this year's.
fn ahead(today: NaiveDate, m: u32, d: u32) -> Option<NaiveDate> {
    let this = NaiveDate::from_ymd_opt(today.year(), m, d);
    match this {
        Some(t) if t >= today - Duration::days(14) => Some(t),
        _ => (1..=8).find_map(|n| NaiveDate::from_ymd_opt(today.year() + n, m, d)),
    }
}

pub(super) struct Line {
    pub(super) w: Vec<Word>,
    today: NaiveDate,
}

impl Line {
    pub(super) fn new(text: &str, today: NaiveDate) -> Line {
        // "3-4pm" and "fri–sun" are a range of two; "stand-up" and "2027-01-05" aren't
        let mut w = Vec::new();
        for raw in super::said::digits(&text.replace(['–', '—'], "-")).split_whitespace() {
            let low = raw.to_lowercase().replace('’', "'");
            let bare = low.trim_matches(|c| matches!(c, ',' | ';' | '(' | ')' | '!' | '?')).to_string();
            if let Some((a, b)) = bare.split_once('-')
                && !b.contains('-')
                && !a.is_empty()
                && !b.is_empty()
                && ((clock(a).is_some() && clock(b).is_some()) || (weekday(a).is_some() && weekday(b).is_some()) || (day_number(a).is_some() && day_number(b).is_some()))
            {
                for p in [a, "-", b] {
                    w.push(Word { raw: p.into(), low: p.into(), used: false });
                }
                continue;
            }
            w.push(Word { raw: raw.into(), low: bare, used: false });
        }
        Line { w, today }
    }

    pub(super) fn at(&self, i: usize) -> &str {
        self.w.get(i).filter(|w| !w.used).map_or("", |w| &w.low)
    }

    fn take(&mut self, from: usize, n: usize) {
        for w in self.w.iter_mut().skip(from).take(n) {
            w.used = true;
        }
    }

    /// The words that lead up to something go with it: "on", "at", "this".
    fn lead(&mut self, mut i: usize, words: &[&str]) {
        while i > 0 && !self.w[i - 1].used && words.contains(&self.w[i - 1].low.as_str()) {
            i -= 1;
            self.w[i].used = true;
        }
    }

    /// A day at `i`, and how many words it took.
    fn day(&self, i: usize) -> Option<(NaiveDate, usize)> {
        let t = self.today;
        let w = self.at(i);
        if w.is_empty() {
            return None;
        }
        let after = |d: Weekday, from: NaiveDate| from + Duration::days(i64::from((7 + d.num_days_from_monday() - from.weekday().num_days_from_monday()) % 7));
        match w {
            "today" | "tonight" => return Some((t, 1)),
            "tomorrow" | "tmr" | "tmrw" | "tomorow" | "tommorow" | "tommorrow" => return Some((t + Duration::days(1), 1)),
            "yesterday" => return Some((t - Duration::days(1), 1)),
            "the" if self.at(i + 1) == "day" && self.at(i + 2) == "after" && self.at(i + 3).starts_with("tom") => return Some((t + Duration::days(2), 4)),
            "day" if self.at(i + 1) == "after" && self.at(i + 2).starts_with("tom") => return Some((t + Duration::days(2), 3)),
            "next" | "this" | "coming" => {
                let next = w == "next";
                let u = self.at(i + 1);
                if let Some(d) = weekday(u) {
                    let first = after(d, t);
                    // "next friday" said on a monday is the one after this week's
                    let week = t - Duration::days(i64::from(t.weekday().num_days_from_monday()));
                    let same = first < week + Duration::days(7);
                    return Some((if next && same { first + Duration::days(7) } else { first }, 2));
                }
                return match u {
                    "week" if next => {
                        // "next week tuesday"
                        let mon = t + Duration::days(7 - i64::from(t.weekday().num_days_from_monday()));
                        match weekday(self.at(i + 2)) {
                            Some(d) => Some((mon + Duration::days(i64::from(d.num_days_from_monday())), 3)),
                            None => Some((mon, 2)),
                        }
                    }
                    "weekend" => Some((after(Weekday::Sat, t) + Duration::days(if next { 7 } else { 0 }), 2)),
                    "month" if next => Some((time::month_start(add_months(t, 1)), 2)),
                    "year" if next => NaiveDate::from_ymd_opt(t.year() + 1, 1, 1).map(|d| (d, 2)),
                    _ => None,
                };
            }
            "in" => {
                let (n, u, took) = self.length(i + 1)?;
                return match u {
                    Unit::Days(d) => Some((t + Duration::days(n * d), took + 1)),
                    Unit::Months(m) => Some((add_months(t, n as i32 * m), took + 1)),
                    Unit::Minutes(_) => None,
                };
            }
            _ => {}
        }
        if let Some(d) = weekday(w) {
            let on = after(d, t);
            // "friday 3 march", "tuesday the 5th": the date is the surer one
            let skip = usize::from(self.at(i + 1) == "the");
            if let Some((x, n)) = self.date(i + 1 + skip).filter(|(x, n)| *n > 1 || x.weekday() == d) {
                return Some((x, n + 1 + skip));
            }
            if self.at(i + 1) == "week" {
                return Some((on + Duration::days(7), 2));
            }
            // "tuesday next week", "tuesday of this week"
            let of = i + 1 + usize::from(matches!(self.at(i + 1), "of" | "in"));
            if matches!(self.at(of), "next" | "this") && self.at(of + 1) == "week" {
                let mon = t - Duration::days(i64::from(t.weekday().num_days_from_monday()));
                let by = if self.at(of) == "next" { 7 } else { 0 };
                return Some((mon + Duration::days(by + i64::from(d.num_days_from_monday())), of + 2 - i));
            }
            return Some((on, 1));
        }
        if w == "the"
            && let Some((n, true)) = day_number(self.at(i + 1))
        {
            let (d, took) = self.date(i + 1).filter(|(_, n)| *n > 1).or_else(|| self.nearest(n).map(|d| (d, 1)))?;
            return Some((d, took + 1));
        }
        self.date(i)
    }

    /// The next 15th.
    fn nearest(&self, n: u32) -> Option<NaiveDate> {
        (0..12).find_map(|m| add_months(time::month_start(self.today), m).with_day(n).filter(|d| *d >= self.today))
    }

    /// "3 march 2027", "march 3rd", "5/1", "15th".
    fn date(&self, i: usize) -> Option<(NaiveDate, usize)> {
        let w = self.at(i);
        if let Some(d) = written(w, self.today) {
            return Some((d, 1));
        }
        let year = |k: usize| self.at(k).parse::<i32>().ok().filter(|y| (1900..=2200).contains(y) && self.at(k).len() == 4);
        let fit = |m: u32, d: u32, k: usize| match year(k) {
            Some(y) => NaiveDate::from_ymd_opt(y, m, d).map(|x| (x, 1)),
            None => ahead(self.today, m, d).map(|x| (x, 0)),
        };
        if let Some((n, ord)) = day_number(w) {
            let of = usize::from(self.at(i + 1) == "of");
            if let Some(m) = month(self.at(i + 1 + of)) {
                return fit(m, n, i + 2 + of).map(|(d, y)| (d, 2 + of + y));
            }
            return if ord { self.nearest(n).map(|d| (d, 1)) } else { None };
        }
        if let Some(m) = month(w)
            && let Some((n, _)) = day_number(self.at(i + 1))
        {
            // "march 3" but not "march 3pm"
            return fit(m, n, i + 2).map(|(d, y)| (d, 2 + y));
        }
        None
    }

    /// "2 hours", "45min", "half an hour", "an hour and a half".
    pub(super) fn length(&self, i: usize) -> Option<(i64, Unit, usize)> {
        let w = self.at(i);
        if w == "half" && matches!(self.at(i + 1), "an" | "a") && self.at(i + 2) == "hour" {
            return Some((30, Unit::Minutes(1), 3));
        }
        if let Some((n, u)) = stuck(w) {
            // "1h 30m"
            if let (Unit::Minutes(60), Some((m, Unit::Minutes(1)))) = (u, stuck(self.at(i + 1))) {
                return Some((n * 60 + m, Unit::Minutes(1), 2));
            }
            return Some((n, u, 1));
        }
        let couple = usize::from(w == "a" && self.at(i + 1) == "couple") * (1 + usize::from(self.at(i + 2) == "of"));
        let n = if couple > 0 { 2 } else { number(w)? };
        let i2 = i + 1 + couple;
        let u = unit(self.at(i2))?;
        if self.at(i2).len() == 1 {
            return None;
        }
        let half = self.at(i2 + 1) == "and" && self.at(i2 + 2) == "a" && self.at(i2 + 3) == "half";
        match u {
            Unit::Minutes(60) if half => Some((n * 60 + 30, Unit::Minutes(1), 5 + couple)),
            u => Some((n, u, 2 + couple)),
        }
    }

    /// An hour at `i`: "3pm", "3 pm", "half past 3", and "3" where one is expected.
    fn hour(&self, i: usize, expected: bool) -> Option<(Clock, usize)> {
        let w = self.at(i);
        let more: &[(&str, i64)] = &[("half", 30), ("quarter", 15)];
        if let Some((_, m)) = more.iter().find(|(n, _)| *n == w) {
            let past = match self.at(i + 1) {
                "past" => 1,
                "to" => -1,
                _ => return None,
            };
            let c = clock(self.at(i + 2))?;
            return Some((Clock { t: c.t + Duration::minutes(m * past), ..c }, 3));
        }
        if matches!(self.at(i + 1), "am" | "pm" | "a.m" | "p.m" | "a.m." | "p.m.")
            && let Some(c) = clock(&format!("{w}{}", &self.at(i + 1).replace('.', "")))
        {
            return Some((c, 2));
        }
        let c = clock(w)?;
        let plain = w.bytes().all(|b| b.is_ascii_digit());
        // "3" is an hour only after "at" or in a range; "3 people" isn't one
        if plain && !expected && !matches!(self.at(i + 1), "o'clock" | "oclock") {
            return None;
        }
        let oclock = usize::from(matches!(self.at(i + 1), "o'clock" | "oclock" | "h"));
        Some((c, 1 + oclock))
    }
}

/// Reads the line. `hours` is how long something lasts when it doesn't say.
pub fn read(text: &str, now: NaiveDateTime, hours: i64) -> Quick {
    let mut l = Line::new(text, now.date());
    let mut calendar = String::new();
    let mut guests = Vec::new();
    let mut task = false;
    let mut alarm: Option<i64> = None;

    // "todo …", "task: …", "[ ] …"
    if matches!(l.at(0).trim_end_matches(':'), "todo" | "task" | "to-do") || l.at(0) == "[]" {
        (task, _) = (true, l.take(0, 1));
    } else if l.at(0) == "[" && l.at(1) == "]" || l.at(0) == "to" && l.at(1).trim_end_matches(':') == "do" && l.at(1).ends_with(':') {
        (task, _) = (true, l.take(0, 2));
    }
    for i in 0..l.w.len() {
        let w = l.w[i].low.clone();
        if let Some(c) = w.strip_prefix('#').filter(|c| c.len() > 1 && c.parse::<u32>().is_err()) {
            calendar = c.to_string();
            l.take(i, 1);
        } else if w.contains('@') && w.split('@').count() == 2 && w.rsplit('@').next().is_some_and(|d| d.contains('.')) && !w.starts_with('@') {
            guests.push(Guest { email: w.trim_end_matches('.').into(), ..Default::default() });
            l.take(i, 1);
            l.lead(i, &["with", "and", "invite", "inviting"]);
        }
    }

    // "remind me 30 minutes before", "alert 10 min"
    for i in 0..l.w.len() {
        let k = match l.at(i) {
            "remind" if l.at(i + 1) == "me" => 2,
            "reminder" | "alert" | "alarm" => 1,
            _ => continue,
        };
        if let Some((n, u, took)) = l.length(i + k) {
            let m = match u {
                Unit::Minutes(m) => n * m,
                Unit::Days(d) => n * d * 1440,
                Unit::Months(_) => continue,
            };
            let tail = usize::from(matches!(l.at(i + k + took), "before" | "earlier" | "ahead"));
            alarm = Some(m);
            l.take(i, k + took + tail);
            l.lead(i, &["with", "and"]);
        }
    }

    let mut first: Option<NaiveDate> = None;
    let mut last: Option<NaiveDate> = None;
    let mut from: Option<Clock> = None;
    let mut to: Option<Clock> = None;
    let mut long: Option<(i64, Unit)> = None;
    let mut late: Option<bool> = None;
    let mut part: Option<NaiveTime> = None;
    let mut soon: Option<i64> = None;

    let rule = repeats(&mut l, &mut first);
    if rule.is_some() && first.is_none() {
        first = None;
    }

    let mut i = 0;
    while i < l.w.len() {
        if l.w[i].used {
            i += 1;
            continue;
        }
        let w = l.at(i).to_string();
        let expected = matches!(w.as_str(), "at" | "from" | "@" | "between" | "around" | "by");
        let k = i + usize::from(expected);
        let to_word = |s: &str| matches!(s, "to" | "-" | "until" | "till" | "til" | "and");
        // "in 2 hours"
        if w == "in"
            && let Some((n, Unit::Minutes(m), took)) = l.length(i + 1)
            && soon.is_none()
        {
            soon = Some(n * m);
            l.take(i, took + 1);
            i += took + 1;
            continue;
        }
        // "for 2 hours"
        if w == "for"
            && let Some((n, u, took)) = l.length(i + 1)
            && long.is_none()
        {
            long = Some((n, u));
            l.take(i, took + 1);
            i += took + 1;
            continue;
        }
        // "at 16:30, half an hour"
        if i > 0
            && l.w[i - 1].used
            && long.is_none()
            && let Some((n, u @ Unit::Minutes(_), took)) = l.length(i)
            && l.w.get(i + took).is_none_or(|w| w.used)
        {
            long = Some((n, u));
            l.take(i, took);
            i += took;
            continue;
        }
        // "3-5 march", "march 3-5"
        // "from the 3rd to the 5th of march"
        let the = |i: usize| i + usize::from(l.at(i) == "the");
        let (k1, k2) = (the(k), the(the(k) + 2));
        if first.is_none()
            && let Some((a, _)) = day_number(l.at(k1))
            && matches!(l.at(k1 + 1), "-" | "to" | "until" | "till")
            && let Some((d, took)) = l.date(k2).filter(|(_, n)| *n > 1)
            && let Some(s) = d.with_day(a).filter(|s| *s < d)
        {
            (first, last) = (Some(s), Some(d));
            l.take(i, k2 - i + took);
            l.lead(i, &["on"]);
            i = k2 + took;
            continue;
        }
        if first.is_none()
            && let Some(m) = month(l.at(k))
            && let Some((a, _)) = day_number(l.at(k + 1))
            && l.at(k + 2) == "-"
            && let Some((b, _)) = day_number(l.at(k + 3))
            && b > a
            && let Some(s) = ahead(l.today, m, a)
            && let Some(d) = s.with_day(b)
        {
            (first, last) = (Some(s), Some(d));
            l.take(i, k - i + 4);
            l.lead(i, &["on"]);
            i = k + 4;
            continue;
        }
        // hours come before days: "at 5" isn't the 5th
        if from.is_none()
            && let Some((c, n)) = l.hour(k, expected)
        {
            let end = to_word(l.at(k + n)).then(|| l.hour(k + n + 1, true)).flatten();
            from = Some(c);
            let mut took = n;
            if let Some((e, m)) = end {
                to = Some(e);
                took += 1 + m;
            }
            l.take(i, k - i + took);
            if w == "by" {
                // "by 5pm": due then
                task = true;
            }
            i = k + took;
            continue;
        }
        // "9-5", "3 to 4pm": a range says that both are hours
        if from.is_none()
            && let Some((a, n)) = l.hour(k, true)
            && to_word(l.at(k + n))
            && let Some((b, m)) = l.hour(k + n + 1, l.at(k + n) == "-" || expected || l.at(k + n + 2).is_empty() || l.at(k + n + 2) == "on" || l.day(k + n + 2).is_some())
            && l.date(k + n + 1).is_none_or(|(_, n)| n < 2)
        {
            (from, to) = (Some(a), Some(b));
            l.take(i, k - i + n + 1 + m);
            i = k + n + 1 + m;
            continue;
        }
        let lead = matches!(w.as_str(), "on" | "from" | "by" | "due" | "starting");
        let k = i + usize::from(lead);
        if first.is_none()
            && let Some((d, n)) = l.day(k)
        {
            first = Some(d);
            let mut took = n;
            if l.at(k) == "tonight" {
                late = Some(true);
                part = NaiveTime::from_hms_opt(20, 0, 0);
            }
            if l.at(k + 1) == "weekend" && k + 1 < k + n {
                last = Some(d + Duration::days(1));
            }
            if to_word(l.at(k + n)) && l.at(k + n) != "and" {
                let on = Line { w: l.w[k + n + 1..].to_vec(), today: d };
                // "3 march to 5"
                let end = on.day(0).or_else(|| day_number(on.at(0)).filter(|_| on.hour(0, false).is_none()).and_then(|(x, _)| d.with_day(x)).map(|x| (x, 1)));
                if let Some((e, m)) = end.filter(|(e, _)| *e > d) {
                    last = Some(e);
                    took += 1 + m;
                }
            }
            if matches!(w.as_str(), "by" | "due") {
                task = true;
            }
            l.take(i, k - i + took);
            i = k + took;
            continue;
        }
        // "until friday"
        if matches!(w.as_str(), "until" | "till" | "til")
            && rule.is_none()
            && let Some((d, n)) = l.day(i + 1)
        {
            last = Some(d);
            l.take(i, n + 1);
            i += n + 1;
            continue;
        }
        // "in the evening", "this evening"
        let the = usize::from(w == "in" && l.at(i + 1) == "the") * 2 + usize::from(w == "this");
        let k = i + the;
        let p = match l.at(k) {
            "morning" => Some((9, false)),
            "afternoon" => Some((15, true)),
            "evening" => Some((19, true)),
            "night" => Some((21, true)),
            "lunchtime" => Some((13, true)),
            _ => None,
        };
        // "tomorrow morning", "in the evening", "at night"; "morning walk" is a title
        if let Some((h, l8)) = p
            && (the > 0 || i > 0 && l.w[i - 1].used)
        {
            late = Some(l8);
            part = NaiveTime::from_hms_opt(h, 0, 0);
            if w == "this" && first.is_none() {
                first = Some(l.today);
            }
            l.take(i, k - i + 1);
            i = k + 1;
            continue;
        }
        i += 1;
    }

    // "… 3pm Tokyo time": somebody else's clock
    let mut zone = None;
    if from.is_some() {
        for i in 0..l.w.len() {
            if l.at(i) == "time" && i > 0 && !l.w[i - 1].used {
                let two = if i > 1 && !l.w[i - 2].used { format!("{}_{}", l.w[i - 2].raw, l.w[i - 1].raw) } else { String::new() };
                if let Some(z) = town(&two) {
                    zone = Some(z);
                    l.take(i - 2, 3);
                } else if let Some(z) = town(&l.w[i - 1].raw) {
                    zone = Some(z);
                    l.take(i - 1, 2);
                }
            } else if matches!(l.at(i), "utc" | "gmt") {
                zone = Some(chrono_tz::Tz::UTC);
                l.take(i, 1);
            }
        }
    }

    let (title, place) = words(&l, task);
    let dated = first.is_some() || from.is_some() || soon.is_some() || part.is_some() || rule.is_some();
    let (day, hour, lasts) = (first.is_some() || soon.is_some() || rule.is_some(), from.is_some() || soon.is_some(), long.is_some() || to.is_some() || last.is_some());
    let mut e = blank(When::Day(first.unwrap_or(now.date())));
    e.title = capital(title);
    e.place = place;
    e.guests = guests;
    e.task = task;
    let start_hour = from.map(|c| {
        use chrono::Timelike;
        let late = late.or_else(|| usual(&e.title).map(|x| x.1).filter(|_| (1..=11).contains(&c.t.hour())));
        // "9 to 5" ends in the afternoon; "3 to 4pm" begins there
        let end_late = to.map(|t| !t.vague && t.t >= NaiveTime::from_hms_opt(12, 0, 0).unwrap());
        match (c.vague, late, end_late) {
            (true, None, Some(true)) => {
                let up = likely(c, Some(true));
                if up < to.map(|t| t.t).unwrap_or(up) { up } else { c.t }
            }
            _ => {
                let t = likely(c, late);
                // "at 8", said in the afternoon of that day
                let up = likely(c, Some(true));
                if late.is_none() && to.is_none() && first == Some(now.date()) && now.time() > t && up > now.time() { up } else { t }
            }
        }
    });
    let start = match (soon, start_hour.or(part)) {
        (Some(m), _) => {
            let t = now + Duration::minutes(m);
            Some(t.date().and_hms_opt(chrono::Timelike::hour(&t), chrono::Timelike::minute(&t), 0).unwrap_or(t))
        }
        (None, Some(h)) => {
            let d = first.unwrap_or_else(|| {
                // an hour that's gone today is tomorrow's; a series begins on its first day
                if rule.is_none() && !task && now.date().and_time(h) < now - Duration::minutes(30) { now.date() + Duration::days(1) } else { now.date() }
            });
            Some(d.and_time(h))
        }
        _ => None,
    };
    if let Some(s) = start {
        let at = match zone {
            Some(z) => When::At(s, Zone::Named(z)),
            None => When::here(s),
        };
        e.start = Some(at);
        let mut end = match to {
            Some(c) => {
                // the first one after the start
                let mut t = s.date().and_time(c.t);
                if c.vague && t <= s && t + Duration::hours(12) > s {
                    t += Duration::hours(12);
                }
                if t <= s { t + Duration::days(1) } else { t }
            }
            None => match long {
                Some((n, Unit::Minutes(m))) => s + Duration::minutes((n * m).clamp(1, 60 * 24 * 31)),
                Some((n, Unit::Days(d))) => s + Duration::days((n * d).clamp(1, 366)),
                Some((n, Unit::Months(m))) => add_months(s.date(), n as i32 * m).and_time(s.time()),
                None => s + Duration::minutes(hours),
            },
        };
        if let Some(d) = last.filter(|d| *d > s.date()) {
            end = d.and_time(end.time());
        }
        e.end = Some(at.with(end));
    } else {
        let s = first.unwrap_or(now.date());
        let end = match (last, long) {
            (Some(l), _) if l >= s => l,
            (_, Some((n, Unit::Days(d)))) => s + Duration::days((n * d - 1).clamp(0, 366)),
            (_, Some((n, Unit::Months(m)))) => add_months(s, n as i32 * m) - Duration::days(1),
            _ => s,
        };
        e.start = Some(When::Day(s));
        e.end = Some(When::Day(end + Duration::days(1)));
        if let Some((n, Unit::Minutes(m))) = long {
            // "study for 2 hours" with no hour: from the next one on
            let h = now + Duration::minutes(60 - i64::from(chrono::Timelike::minute(&now)));
            let at = if s == now.date() { h } else { s.and_hms_opt(9, 0, 0).unwrap_or(h) };
            let at = at.date().and_hms_opt(chrono::Timelike::hour(&at), 0, 0).unwrap_or(at);
            e.start = Some(When::here(at));
            e.end = Some(When::here(at + Duration::minutes(n * m)));
        }
    }
    if let Some(m) = alarm {
        e.alarms = vec![m];
    }
    if let Some(mut r) = rule {
        // a series begins on the first of its days
        let s = e.start.unwrap_or(When::Day(now.date()));
        if let Some(u) = &mut r.until {
            *u = u.date().and_hms_opt(23, 59, 59).unwrap_or(*u);
            r.until_day = s.is_day();
        }
        let begin = if first.is_none() && !s.is_day() && s.naive() < now { s.naive() + Duration::days(1) } else { s.naive() };
        let probe = Rule { every: 1, count: None, until: None, ..r.clone() };
        // the rule fills what it doesn't say from the start: "every month" from this day on
        if let Some(t) = probe.times(begin, begin, begin + Duration::days(366 * 5)).into_iter().find(|t| fits(&probe, *t)) {
            let len = e.length();
            e.start = Some(s.with(t));
            e.end = Some(match e.start {
                Some(When::Day(d)) => When::Day(d + Duration::days((len / 86_400).max(1))),
                Some(x) => x.at_moment(x.at() + len),
                None => s,
            });
        }
        e.rule = Some(r);
    }
    if task {
        e.end = None;
        if !dated {
            e.start = None;
        }
    }
    Quick { event: e, calendar, dated, day, hour, long: lasts }
}

/// The start itself always counts as a time; here it has to be one of the rule's.
fn fits(r: &Rule, t: NaiveDateTime) -> bool {
    let day = t.date();
    (r.days.is_empty()
        || r.days.iter().any(|d| {
            d.day == day.weekday()
                && match d.n {
                    0 => true,
                    n if n > 0 => (day.day() as i32 - 1) / 7 + 1 == n,
                    n => (month_end(day).day() as i32 - day.day() as i32) / 7 + 1 == -n,
                }
        }))
        && (r.month_days.is_empty() || r.month_days.iter().any(|d| if *d > 0 { day.day() as i32 == *d } else { month_end(day).day() as i32 + 1 + d == day.day() as i32 }))
        && (r.months.is_empty() || r.months.contains(&day.month()))
}

/// "every monday and thursday", "every 2 weeks", "daily", "every last friday", with
/// "until june" or "10 times" after it.
fn repeats(l: &mut Line, first: &mut Option<NaiveDate>) -> Option<Rule> {
    let mut rule = None;
    let mut end = 0;
    for i in 0..l.w.len() {
        let one = match l.at(i) {
            "daily" => Some(Rule::new(Freq::Daily)),
            "weekly" => Some(Rule::new(Freq::Weekly)),
            "fortnightly" | "biweekly" => Some(Rule { every: 2, ..Rule::new(Freq::Weekly) }),
            "monthly" => Some(Rule::new(Freq::Monthly)),
            "yearly" | "annually" => Some(Rule::new(Freq::Yearly)),
            "weekdays" => Some(workdays()),
            _ => None,
        };
        if let Some(r) = one {
            l.take(i, 1);
            l.lead(i, &["on"]);
            (rule, end) = (Some(r), i + 1);
            break;
        }
        if !matches!(l.at(i), "every" | "each") {
            // "mondays at 9"
            if l.at(i).ends_with('s') && l.at(i).ends_with("days") && let Some(d) = weekday(l.at(i)) {
                rule = Some(Rule { days: vec![Nth { n: 0, day: d }], ..Rule::new(Freq::Weekly) });
                end = i + 1;
                l.take(i, 1);
                l.lead(i, &["on"]);
                break;
            }
            continue;
        }
        let mut k = i + 1;
        let mut every = 1;
        if let Some(n) = number(l.at(k)).filter(|n| (1..=99).contains(n) && l.at(k) != "a" && (l.at(k) == "other" || unit(l.at(k + 1)).is_some())) {
            every = n as u32;
            k += 1;
        }
        let nth = match l.at(k) {
            "first" | "1st" => Some(1),
            "second" | "2nd" => Some(2),
            "third" | "3rd" => Some(3),
            "fourth" | "4th" => Some(4),
            "last" => Some(-1),
            _ => None,
        };
        let r = match l.at(k) {
            "weekday" | "workday" => {
                k += 1;
                Some(workdays())
            }
            "weekend" => {
                k += 1;
                Some(Rule { days: vec![Nth { n: 0, day: Weekday::Sat }, Nth { n: 0, day: Weekday::Sun }], ..Rule::new(Freq::Weekly) })
            }
            "morning" | "evening" | "afternoon" | "night" => Some(Rule::new(Freq::Daily)),
            w if unit(w).is_some() && w.len() > 1 => {
                k += 1;
                match unit(w) {
                    Some(Unit::Days(1)) => Some(Rule::new(Freq::Daily)),
                    Some(Unit::Days(_)) => Some(Rule::new(Freq::Weekly)),
                    Some(Unit::Months(1)) => Some(Rule::new(Freq::Monthly)),
                    Some(Unit::Months(_)) => Some(Rule::new(Freq::Yearly)),
                    _ => None,
                }
            }
            _ if nth.is_some() && weekday(l.at(k + 1)).is_some() => {
                let d = weekday(l.at(k + 1))?;
                k += 2;
                k += month_tail(l, k);
                Some(Rule { days: vec![Nth { n: nth.unwrap_or(1), day: d }], ..Rule::new(Freq::Monthly) })
            }
            _ if nth == Some(-1) && l.at(k + 1) == "day" => {
                k += 2;
                k += month_tail(l, k);
                Some(Rule { month_days: vec![-1], ..Rule::new(Freq::Monthly) })
            }
            // "every 3 march"
            _ if l.date(k).is_some_and(|(_, n)| n > 1) => {
                let (d, n) = l.date(k)?;
                *first = Some(d);
                k += n;
                Some(Rule::new(Freq::Yearly))
            }
            w if day_number(w).is_some_and(|(_, o)| o) => {
                let (n, _) = day_number(w)?;
                k += 1;
                k += month_tail(l, k);
                Some(Rule { month_days: vec![n as i32], ..Rule::new(Freq::Monthly) })
            }
            w if weekday(w).is_some() => {
                let mut days = Vec::new();
                while let Some(d) = weekday(l.at(k)) {
                    if !days.iter().any(|x: &Nth| x.day == d) {
                        days.push(Nth { n: 0, day: d });
                    }
                    k += 1;
                    if matches!(l.at(k), "and" | "&" | "+") && weekday(l.at(k + 1)).is_some() {
                        k += 1;
                    }
                }
                days.sort_by_key(|d| d.day.num_days_from_monday());
                Some(Rule { days, ..Rule::new(Freq::Weekly) })
            }
            _ => None,
        };
        if let Some(mut r) = r {
            r.every = every;
            // "every week on friday", "every 2 weeks on mon and wed"
            if r.freq == Freq::Weekly && r.days.is_empty() && l.at(k) == "on" {
                let mut j = k + 1;
                while let Some(d) = weekday(l.at(j)) {
                    r.days.push(Nth { n: 0, day: d });
                    j += 1;
                    if matches!(l.at(j), "and" | "&") && weekday(l.at(j + 1)).is_some() {
                        j += 1;
                    }
                }
                if !r.days.is_empty() {
                    k = j;
                }
            }
            // "every month on the 5th"
            if r.freq == Freq::Monthly && r.month_days.is_empty() && r.days.is_empty() && l.at(k) == "on" {
                let j = k + 1 + usize::from(l.at(k + 1) == "the");
                if let Some((n, _)) = day_number(l.at(j)) {
                    r.month_days = vec![n as i32];
                    k = j + 1;
                }
            }
            l.take(i, k - i);
            (rule, end) = (Some(r), k);
            break;
        }
    }
    let mut r = rule?;
    for i in end..l.w.len() {
        if matches!(l.at(i), "until" | "till" | "til") {
            if let Some((d, n)) = l.day(i + 1).or_else(|| month(l.at(i + 1)).and_then(|m| ahead(l.today, m, 1)).map(|d| (month_end(d), 1))) {
                r.until = d.and_hms_opt(23, 59, 59);
                l.take(i, n + 1);
                break;
            }
        } else if let Some(n) = number(l.at(i)).filter(|n| (1..=999).contains(n) && l.at(i + 1) == "times") {
            r.count = Some(n as u32);
            l.take(i, 2);
            l.lead(i, &["for"]);
            break;
        }
    }
    // "for 6 weeks" after a rule is how long it goes on, not how long each lasts
    for i in end..l.w.len() {
        if l.at(i) == "for"
            && r.until.is_none()
            && let Some((n, u, took)) = l.length(i + 1)
            && !matches!(u, Unit::Minutes(_))
        {
            let to = match u {
                Unit::Days(d) => l.today + Duration::days(n * d),
                Unit::Months(m) => add_months(l.today, n as i32 * m),
                Unit::Minutes(_) => l.today,
            };
            r.until = to.pred_opt().and_then(|d| d.and_hms_opt(23, 59, 59));
            l.take(i, took + 1);
            break;
        }
    }
    Some(r)
}

fn month_tail(l: &Line, k: usize) -> usize {
    match (l.at(k), l.at(k + 1), l.at(k + 2)) {
        ("of", "the" | "each" | "every", "month") => 3,
        ("of", "month", _) => 2,
        _ => 0,
    }
}

fn workdays() -> Rule {
    Rule { days: DAYS[..5].iter().map(|(_, d)| Nth { n: 0, day: *d }).collect(), ..Rule::new(Freq::Weekly) }
}

fn town(name: &str) -> Option<chrono_tz::Tz> {
    if name.len() < 3 {
        return None;
    }
    let name = name.trim_matches(',').replace(' ', "_");
    chrono_tz::TZ_VARIANTS.iter().find(|z| z.name().rsplit('/').next().is_some_and(|t| t.eq_ignore_ascii_case(&name))).copied().or_else(|| if name.contains('/') { zone_named(&name) } else { None })
}

/// "dentist" is written quickly; "iPhone repair" is meant so.
pub(super) fn capital(t: String) -> String {
    let first = t.split(' ').next().unwrap_or_default();
    if first.chars().any(char::is_uppercase) || !first.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-' | ',' | ':' | '.')) {
        return t;
    }
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The title out of what's left, and the place after "at" or "in". What's to be done has
/// none apart: "look at the oven".
fn words(l: &Line, task: bool) -> (String, String) {
    let mut title: Vec<&str> = Vec::new();
    let mut place: Vec<&str> = Vec::new();
    let mut in_place = false;
    for (i, w) in l.w.iter().enumerate() {
        if w.used {
            // a place ends where a time begins
            if in_place && !place.is_empty() {
                in_place = false;
            }
            continue;
        }
        let next = l.w.get(i + 1).filter(|n| !n.used);
        let big = next.is_some_and(|n| n.raw.chars().next().is_some_and(|c| c.is_uppercase() || c.is_ascii_digit()));
        // a sentence of capitals says nothing about names
        if !task && place.is_empty() && !in_place && next.is_some() && !title.is_empty() && (matches!(w.low.as_str(), "at" | "@") || w.low == "in" && big) {
            in_place = true;
            continue;
        }
        if let Some(p) = w.raw.strip_prefix('@').filter(|p| !p.is_empty() && place.is_empty()) {
            in_place = true;
            place.push(p);
            continue;
        }
        if in_place { place.push(&w.raw) } else { title.push(&w.raw) }
    }
    const LOOSE: [&str; 13] = ["at", "on", "from", "by", "to", "in", "the", "until", "-", "due", "and", "for", "@"];
    let neat = |mut v: Vec<&str>| {
        while v.last().is_some_and(|w| LOOSE.contains(&w.to_lowercase().as_str())) {
            v.pop();
        }
        while v.first().is_some_and(|w| matches!(*w, "-" | "on" | "at" | ":" | ",")) {
            v.remove(0);
        }
        v.join(" ").trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '-') || c.is_whitespace()).to_string()
    };
    (neat(title), neat(place))
}

#[cfg(test)]
#[path = "quick_tests.rs"]
mod tests;

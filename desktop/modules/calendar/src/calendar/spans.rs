//! Time as people ask for it: "next week", "friday evening", "in January", and for
//! something that's there already, where it's to go: "an hour later", "to friday".
//! Pure, like the line you type (quick.rs), whose words it shares.

use super::event::Event;
use super::quick::{self, Line, Unit};
use super::time::{When, add_months, month_end, month_start, week_start};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Weekday};

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub first: NaiveDate,
    pub days: i64,
    /// An hour, or a part of the day, that was asked about.
    pub part: Option<(NaiveDateTime, NaiveDateTime)>,
}

impl Span {
    fn of(first: NaiveDate, last: NaiveDate) -> Span {
        Span { first, days: (last - first).num_days() + 1, part: None }
    }
}

/// A computer's way to write a time, in the words a person has for it.
pub fn tidy(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for w in text.split_whitespace() {
        // "2027-01-05T15:00:00Z", "2027-01-05T15:00/16:00"
        let iso = w.len() > 11 && w.is_ascii() && w.as_bytes()[10] == b'T' && NaiveDate::parse_from_str(&w[..10], "%Y-%m-%d").is_ok();
        let parts = if iso { vec![&w[..10], &w[11..]] } else { vec![w] };
        for p in parts {
            // the day once: "2027-01-05 15:00 to 2027-01-05 16:00"
            if NaiveDate::parse_from_str(p, "%Y-%m-%d").is_ok() && out.iter().any(|o| o == p) {
                continue;
            }
            let hour = p.trim_end_matches('Z');
            let hour = hour.split_once('+').map_or(hour, |(h, _)| h);
            let secs = hour.split(':').count() == 3 && hour.split(':').all(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()));
            out.push(if secs { hour[..5].to_string() } else { p.trim_end_matches(['.', '?', '!']).to_string() });
        }
    }
    // "between the 3rd and the 5th"
    let low: Vec<String> = out.iter().map(|w| w.to_lowercase()).collect();
    if let Some(i) = low.iter().position(|w| w == "between")
        && let Some(j) = low[i..].iter().position(|w| w == "and").map(|j| i + j)
    {
        (out[i], out[j]) = ("from".into(), "to".into());
    }
    // "p.m." lost its last dot, which nothing minds
    out.join(" ")
}

/// The days some words are about. The words around them don't matter; None when there's
/// no time in them.
pub fn span(text: &str, now: NaiveDateTime, week_from: u32) -> Option<Span> {
    let today = now.date();
    let text = tidy(text);
    let l = Line::new(&text, today);
    let at = |i: usize| l.at(i);
    let week = week_start(today, week_from);
    for i in 0..l.w.len() {
        let w = at(i);
        let last = matches!(w, "last" | "past" | "previous");
        let next = matches!(w, "next" | "coming" | "following" | "upcoming");
        if w == "rest" && at(i + 1) == "of" {
            let k = i + 2 + usize::from(matches!(at(i + 2), "the" | "this"));
            match at(k) {
                "week" => return Some(Span::of(today, week + Duration::days(6))),
                "month" => return Some(Span::of(today, month_end(today))),
                "day" => return Some(Span::of(today, today)),
                _ => {}
            }
        }
        if last && let Some(d) = quick::weekday(at(i + 1)) {
            let back = (6 + today.weekday().num_days_from_monday() - d.num_days_from_monday()) % 7 + 1;
            let d = today - Duration::days(i64::from(back));
            return Some(Span::of(d, d));
        }
        if last || next || w == "this" {
            let by = if last { -1 } else { i64::from(next) };
            // "tuesday next week" is a day
            let a_day = i > 0 && (quick::weekday(at(i - 1)).is_some() || at(i - 1) == "of") || quick::weekday(at(i + 2)).is_some();
            match at(i + 1) {
                "week" if !a_day => {
                    let a = week + Duration::days(7 * by);
                    return Some(Span::of(a, a + Duration::days(6)));
                }
                "weekend" if last => {
                    let sat = week_start(today, 0) - Duration::days(2);
                    return Some(Span::of(sat, sat + Duration::days(1)));
                }
                "month" => {
                    let a = month_start(add_months(today, by as i32));
                    return Some(Span::of(a, month_end(a)));
                }
                "year" => {
                    let y = today.year() + by as i32;
                    return Some(Span::of(NaiveDate::from_ymd_opt(y, 1, 1)?, NaiveDate::from_ymd_opt(y, 12, 31)?));
                }
                "days" | "few" if w != "this" => {
                    return Some(if last { Span::of(today - Duration::days(7), today) } else { Span::of(today, today + Duration::days(6)) });
                }
                _ => {}
            }
            // "the next 10 days", "the last two weeks"
            if w != "this"
                && let Some((n, u, _)) = l.length(i + 1)
            {
                let end = match u {
                    Unit::Days(d) => today + Duration::days(by * (n * d - i64::from(!last)).clamp(0, 800)),
                    Unit::Months(m) => add_months(today, (by * n) as i32 * m),
                    Unit::Minutes(_) => continue,
                };
                return Some(Span::of(end.min(today), end.max(today)));
            }
        }
        if matches!(w, "weekend" | "week-end") && !matches!(at(i.wrapping_sub(1)), "next" | "this" | "coming") {
            let sat = today + Duration::days(i64::from((5 + 7 - today.weekday().num_days_from_monday()) % 7));
            let first = if today.weekday() == Weekday::Sun { today } else { sat };
            return Some(Span::of(first, first + Duration::days(i64::from(first.weekday() == Weekday::Sat))));
        }
        // "january", "in may 2027"; "3 january" and "may I" aren't a month
        if let Some(m) = quick::month(w) {
            let before = if i > 0 { at(i - 1) } else { "" };
            let led = matches!(before, "in" | "for" | "of" | "during" | "next" | "this" | "last" | "all" | "whole");
            let ordinal = |s: &str| s.trim_end_matches(|c: char| c.is_alphabetic()).parse::<u32>().is_ok_and(|n| n <= 31);
            let year = at(i + 1).parse::<i32>().ok().filter(|y| (1900..=2200).contains(y));
            let a_day = ordinal(before) || before == "of" && i > 1 && ordinal(at(i - 2)) || ordinal(at(i + 1)) && year.is_none();
            if !a_day && (led || w.len() > 3 && !matches!(w, "march") || l.w.len() == 1 || year.is_some()) {
                let y = year.unwrap_or(if before == "last" { today.year() - i32::from(m >= today.month()) } else { today.year() + i32::from(m < today.month()) });
                let a = NaiveDate::from_ymd_opt(y, m, 1)?;
                return Some(Span::of(a, month_end(a)));
            }
        }
        if w.len() == 4
            && let Some(y) = w.parse::<i32>().ok().filter(|y| (1900..=2200).contains(y))
            && (l.w.len() == 1 || i > 0 && matches!(at(i - 1), "in" | "for" | "of" | "during" | "year"))
        {
            return Some(Span::of(NaiveDate::from_ymd_opt(y, 1, 1)?, NaiveDate::from_ymd_opt(y, 12, 31)?));
        }
    }
    let q = quick::read(&text, now, 60);
    if !q.dated {
        return None;
    }
    let (mut a, whole) = q.event.start.map(|s| (s.local(), s.is_day()))?;
    let mut b = q.event.end.map_or(a, |e| e.local());
    // "what did I do on tuesday" is about the one that was
    let words: Vec<&str> = (0..l.w.len()).map(|i| l.at(i)).collect();
    if words.iter().any(|w| matches!(*w, "did" | "was" | "were" | "had" | "went" | "happened"))
        && words.iter().any(|w| quick::weekday(w).is_some())
        && (1..7).contains(&(a.date() - today).num_days())
    {
        (a, b) = (a - Duration::days(7), b - Duration::days(7));
    }
    if whole {
        return Some(Span::of(a.date(), (b.date() - Duration::days(1)).max(a.date())));
    }
    let d = a.date();
    let at = |h: i64| d.and_time(chrono::NaiveTime::MIN) + Duration::hours(h);
    // "friday evening" is more than the hour something then would begin at
    let part = match (q.hour, a.hour()) {
        (true, _) => (a, if b > a { b } else { a + Duration::hours(1) }),
        (_, 9) => (at(6), at(12)),
        (_, 13) => (at(12), at(14)),
        (_, 15) => (at(12), at(18)),
        _ => (at(17), at(24)),
    };
    Some(Span { first: d, days: 1, part: Some(part) })
}

/// "To thursday" is in the week something is in, when that day is still to come. None when
/// another week is named, or a date.
pub fn by_weekday(text: &str, on: NaiveDate, today: NaiveDate) -> Option<NaiveDate> {
    let text = tidy(text);
    let l = Line::new(&text, today);
    let w: Vec<&str> = (0..l.w.len()).map(|i| l.at(i)).collect();
    let i = w.iter().rposition(|w| quick::weekday(w).is_some())?;
    if w.iter().any(|w| matches!(*w, "next" | "this" | "coming" | "last" | "week" | "every" | "each" | "today" | "tomorrow") || quick::month(w).is_some() || w.contains('/') || w.starts_with(|c: char| c.is_ascii_digit()) && w.ends_with(['t', 'd', 'h']) && !w.ends_with("oclock")) {
        return None;
    }
    let d = week_start(on, 0) + Duration::days(i64::from(quick::weekday(w[i])?.num_days_from_monday()));
    (d >= today).then_some(d)
}

/// Where something goes that's to be moved: "an hour later", "to friday", "to 4pm",
/// "until 5", "for two hours", "tomorrow morning". What isn't said stays. `long` is how
/// long something of a whole day lasts once it has an hour.
pub fn moved(text: &str, e: &Event, now: NaiveDateTime, long: i64) -> Option<Event> {
    let text = tidy(text);
    let s = e.start?;
    let (from, day) = (s.naive(), s.is_day());
    let keep = |start: When| super::deeds::moved(e, start);
    let l = Line::new(&text, now.date());
    let words: Vec<&str> = (0..l.w.len()).map(|i| l.at(i)).collect();
    let has = |all: &[&str]| words.iter().any(|w| all.contains(w));
    let length = (0..l.w.len()).find_map(|i| l.length(i));
    // its end alone: "half an hour longer"
    if let Some((n, u, _)) = length
        && has(&["longer", "shorter"])
    {
        let n = if has(&["shorter"]) { -n } else { n };
        let by = match u {
            Unit::Minutes(m) if !day => Duration::minutes(n * m),
            Unit::Days(d) => Duration::days(n * d),
            _ => return None,
        };
        let end = from + Duration::seconds(e.length()) + by;
        return (!e.task && end > from).then(|| Event { end: Some(s.with(end)), ..e.clone() });
    }
    // by some time: forward, or back ("bring it forward" is earlier)
    if let Some((n, u, _)) = length
        && has(&["later", "earlier", "sooner", "forward", "ahead", "back", "by"])
    {
        let back = has(&["earlier", "sooner"]) || has(&["bring"]) && has(&["ahead", "forward"]);
        let n = if back { -n } else { n };
        return match u {
            Unit::Minutes(m) if !day => Some(keep(s.with(from + Duration::minutes(n * m)))),
            Unit::Minutes(_) => None,
            Unit::Days(d) => Some(keep(s.with(from + Duration::days(n * d)))),
            Unit::Months(m) => Some(keep(s.with(add_months(from.date(), n as i32 * m).and_time(from.time())))),
        };
    }
    // "to next week": the same day of it
    if let Some(i) = words.iter().position(|w| *w == "next")
        && !words.iter().any(|w| quick::weekday(w).is_some())
    {
        let from_day = from.date();
        let base = from_day.max(now.date());
        let to = match l.at(i + 1) {
            "week" => Some(week_start(base, 0) + Duration::days(7 + i64::from(from_day.weekday().num_days_from_monday()))),
            "month" => Some(add_months(base, 1)).map(|d| d.with_day(from_day.day()).unwrap_or(month_end(d))),
            _ => None,
        };
        if let Some(d) = to {
            return Some(keep(s.with(d.and_time(from.time()))));
        }
    }
    // "until 5", "end at 17:00"
    if !day
        && !e.task
        && let Some(i) = words.iter().position(|w| matches!(*w, "until" | "till" | "til" | "end" | "ends" | "ending"))
        && !words[..i].iter().any(|w| quick::clock(w).is_some())
    {
        let k = i + 1 + usize::from(matches!(l.at(i + 1), "at" | "by"));
        if let Some(c) = quick::clock(&format!("{}{}", l.at(k), if matches!(l.at(k + 1), "am" | "pm") { l.at(k + 1) } else { "" })) {
            let mut end = from.date().and_time(c.t);
            if c.vague && end <= from {
                end += Duration::hours(12);
            }
            if end <= from {
                end += Duration::days(1);
            }
            return Some(Event { end: Some(s.with(end)), ..e.clone() });
        }
    }
    // "to 4" and "to friday" say where to
    let line = words.iter().skip_while(|w| matches!(**w, "to" | "it" | "move")).copied().collect::<Vec<_>>().join(" ");
    let q = quick::read(&format!("x at {line}"), now, long);
    let q = if q.day || q.hour { q } else { quick::read(&format!("x {line}"), now, long) };
    let told = q.event.start?;
    if !q.dated {
        // only how long: "for two hours"
        let Some((n, Unit::Minutes(m), _)) = length else { return None };
        return (!day && !e.task).then(|| Event { end: Some(s.with(from + Duration::minutes(n * m))), ..e.clone() });
    }
    let d = match q.day {
        true if q.long => told.local().date(),
        true => by_weekday(&line, from.date(), now.date()).unwrap_or(told.local().date()),
        false => from.date(),
    };
    if told.is_day() {
        let mut n = keep(s.with(d.and_time(from.time())));
        if q.long && day {
            n.end = q.event.end;
        }
        return Some(n);
    }
    // an hour here, on its own clock elsewhere
    let start = When::here(d.and_time(told.local().time()));
    let lasts = if q.long || day { q.event.end.map_or(long, |x| (x.naive() - told.naive()).num_minutes()) } else { e.length() / 60 };
    let mut n = e.clone();
    n.start = Some(start);
    if !e.task {
        n.end = Some(start.at_moment(start.at() + lasts.max(0) * 60));
    }
    Some(n)
}

#[cfg(test)]
#[path = "spans_tests.rs"]
mod tests;

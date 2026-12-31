//! How often something comes back: iCalendar's RRULE (RFC 5545), read, worked
//! out and said in words. Everything is on the clock where it was written; the
//! moment comes after (time.rs), so an hour stays that hour when clocks change.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Freq {
    Secondly,
    Minutely,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// A weekday, and which of them in the month or year: 0 every one, 2 the second, -1 the last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Nth {
    pub n: i32,
    pub day: Weekday,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rule {
    pub freq: Freq,
    pub every: u32,
    pub count: Option<u32>,
    /// On the same clock as the start. A UTC one is turned into it by whoever reads the rule.
    pub until: Option<NaiveDateTime>,
    pub until_utc: bool,
    pub until_day: bool,
    pub week_from: Weekday,
    pub months: Vec<u32>,
    pub month_days: Vec<i32>,
    pub year_days: Vec<i32>,
    pub weeks: Vec<i32>,
    pub days: Vec<Nth>,
    pub hours: Vec<u32>,
    pub minutes: Vec<u32>,
    pub seconds: Vec<u32>,
    pub picks: Vec<i32>,
}

/// How many times are worked out at most, and how many empty stretches are gone
/// through before a rule that never comes ("30 February") is given up.
const MOST: usize = 20_000;
const EMPTY: usize = 3_000;

const DAYS: [(&str, Weekday); 7] =
    [("MO", Weekday::Mon), ("TU", Weekday::Tue), ("WE", Weekday::Wed), ("TH", Weekday::Thu), ("FR", Weekday::Fri), ("SA", Weekday::Sat), ("SU", Weekday::Sun)];

fn day_code(d: Weekday) -> &'static str {
    DAYS[d.num_days_from_monday() as usize].0
}

impl Rule {
    pub fn new(freq: Freq) -> Rule {
        Rule {
            freq,
            every: 1,
            count: None,
            until: None,
            until_utc: false,
            until_day: false,
            week_from: Weekday::Mon,
            months: vec![],
            month_days: vec![],
            year_days: vec![],
            weeks: vec![],
            days: vec![],
            hours: vec![],
            minutes: vec![],
            seconds: vec![],
            picks: vec![],
        }
    }

    pub fn parse(text: &str) -> Option<Rule> {
        let text = text.trim();
        let text = text.strip_prefix("RRULE:").or_else(|| text.strip_prefix("rrule:")).unwrap_or(text);
        let mut r: Option<Rule> = None;
        let up = text.to_ascii_uppercase();
        for part in up.split(';') {
            if let Some(f) = part.trim().strip_prefix("FREQ=") {
                r = Some(Rule::new(match f.trim() {
                    "SECONDLY" => Freq::Secondly,
                    "MINUTELY" => Freq::Minutely,
                    "HOURLY" => Freq::Hourly,
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                }));
            }
        }
        let mut r = r?;
        fn list<T: std::str::FromStr>(v: &str, ok: impl Fn(&T) -> bool) -> Vec<T> {
            v.split(',').filter_map(|x| x.trim().trim_start_matches('+').parse().ok()).filter(|x| ok(x)).take(400).collect()
        }
        for part in up.split(';') {
            let Some((k, v)) = part.split_once('=') else { continue };
            match k.trim() {
                "INTERVAL" => r.every = v.trim().parse().unwrap_or(1).clamp(1, 10_000),
                "COUNT" => r.count = v.trim().parse().ok().filter(|n| *n > 0),
                "UNTIL" => {
                    let v = v.trim();
                    r.until_utc = v.ends_with('Z');
                    let v = v.trim_end_matches('Z');
                    if let Ok(t) = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S") {
                        r.until = Some(t);
                    } else if let Ok(d) = NaiveDate::parse_from_str(v.get(..8).unwrap_or(v), "%Y%m%d") {
                        r.until = d.and_hms_opt(23, 59, 59);
                        r.until_day = true;
                        r.until_utc = false;
                    }
                }
                "WKST" => r.week_from = DAYS.iter().find(|(c, _)| *c == v.trim()).map_or(Weekday::Mon, |(_, d)| *d),
                "BYMONTH" => r.months = list(v, |m| (1..=12).contains(m)),
                "BYMONTHDAY" => r.month_days = list(v, |d: &i32| *d != 0 && d.abs() <= 31),
                "BYYEARDAY" => r.year_days = list(v, |d: &i32| *d != 0 && d.abs() <= 366),
                "BYWEEKNO" => r.weeks = list(v, |w: &i32| *w != 0 && w.abs() <= 53),
                "BYSETPOS" => r.picks = list(v, |p: &i32| *p != 0 && p.abs() <= 366),
                "BYHOUR" => r.hours = list(v, |h| *h < 24),
                "BYMINUTE" => r.minutes = list(v, |m| *m < 60),
                "BYSECOND" => r.seconds = list(v, |s| *s < 60),
                "BYDAY" => {
                    r.days = v
                        .split(',')
                        .filter_map(|x| {
                            let x = x.trim();
                            let at = x.len().checked_sub(2)?;
                            let day = DAYS.iter().find(|(c, _)| x.get(at..) == Some(c))?.1;
                            let n = x.get(..at)?.trim_start_matches('+');
                            Some(Nth { n: if n.is_empty() { 0 } else { n.parse().ok()? }, day })
                        })
                        .take(60)
                        .collect();
                }
                _ => {}
            }
        }
        Some(r)
    }

    pub fn text(&self) -> String {
        let mut out = vec![format!(
            "FREQ={}",
            match self.freq {
                Freq::Secondly => "SECONDLY",
                Freq::Minutely => "MINUTELY",
                Freq::Hourly => "HOURLY",
                Freq::Daily => "DAILY",
                Freq::Weekly => "WEEKLY",
                Freq::Monthly => "MONTHLY",
                Freq::Yearly => "YEARLY",
            }
        )];
        if self.every > 1 {
            out.push(format!("INTERVAL={}", self.every));
        }
        if self.week_from != Weekday::Mon {
            out.push(format!("WKST={}", day_code(self.week_from)));
        }
        let mut list = |k: &str, v: Vec<String>| {
            if !v.is_empty() {
                out.push(format!("{k}={}", v.join(",")));
            }
        };
        list("BYMONTH", self.months.iter().map(u32::to_string).collect());
        list("BYWEEKNO", self.weeks.iter().map(i32::to_string).collect());
        list("BYYEARDAY", self.year_days.iter().map(i32::to_string).collect());
        list("BYMONTHDAY", self.month_days.iter().map(i32::to_string).collect());
        list("BYDAY", self.days.iter().map(|d| if d.n == 0 { day_code(d.day).to_string() } else { format!("{}{}", d.n, day_code(d.day)) }).collect());
        list("BYHOUR", self.hours.iter().map(u32::to_string).collect());
        list("BYMINUTE", self.minutes.iter().map(u32::to_string).collect());
        list("BYSECOND", self.seconds.iter().map(u32::to_string).collect());
        list("BYSETPOS", self.picks.iter().map(i32::to_string).collect());
        if let Some(n) = self.count {
            out.push(format!("COUNT={n}"));
        } else if let Some(u) = self.until {
            out.push(if self.until_day {
                format!("UNTIL={}", u.format("%Y%m%d"))
            } else {
                format!("UNTIL={}{}", u.format("%Y%m%dT%H%M%S"), if self.until_utc { "Z" } else { "" })
            });
        }
        out.join(";")
    }

    /// The times it comes, from the start on: those up to `to` and not over before
    /// `from`. `until` has to be on the start's clock.
    pub fn times(&self, start: NaiveDateTime, from: NaiveDateTime, to: NaiveDateTime) -> Vec<NaiveDateTime> {
        let mut out = Vec::new();
        self.each(start, from, to, |t| out.push(t));
        out
    }

    /// The last time it comes, or None when it never ends.
    pub fn last(&self, start: NaiveDateTime) -> Option<NaiveDateTime> {
        if self.count.is_none() && self.until.is_none() {
            return None;
        }
        let far = self.until.unwrap_or_else(|| start + Duration::days(365 * 200));
        let mut last = start;
        // with an end by date only the last stretch matters
        let from = if self.count.is_some() { start } else { far - Duration::days(366 * 5 * i64::from(self.every.min(20))) };
        self.each(start, from.max(start), far, |t| last = t);
        Some(last)
    }

    fn each(&self, start: NaiveDateTime, from: NaiveDateTime, to: NaiveDateTime, mut f: impl FnMut(NaiveDateTime)) {
        let end = self.until.map_or(to, |u| u.min(to));
        let mut left = self.count.unwrap_or(u32::MAX);
        let mut given = 0;
        let mut empty = 0;
        // nothing has to be counted: straight to the stretch that's asked for
        let mut n = if self.count.is_none() && from > start { self.stretches(start, from) } else { 0 };
        loop {
            let Some((first, set)) = self.stretch(start, n) else { break };
            n = if set.is_empty() { self.past(start, n) } else { n + 1 };
            if first > end {
                break;
            }
            let mut any = false;
            for t in set {
                if t < start {
                    continue;
                }
                if t > end || left == 0 {
                    return;
                }
                any = true;
                left -= 1;
                if t >= from {
                    f(t);
                    given += 1;
                    if given >= MOST {
                        return;
                    }
                }
            }
            empty = if any { 0 } else { empty + 1 };
            if empty > EMPTY || left == 0 {
                break;
            }
        }
    }

    /// The stretch after an empty one. Hours and minutes go by whole days where the day
    /// doesn't fit, or "every five minutes on the 29th" would be a long count.
    fn past(&self, start: NaiveDateTime, n: i64) -> i64 {
        let secs = i64::from(self.every)
            * match self.freq {
                Freq::Hourly => 3600,
                Freq::Minutely => 60,
                Freq::Secondly => 1,
                _ => return n + 1,
            };
        let Some(t) = Duration::try_seconds(n.saturating_mul(secs)).and_then(|d| start.checked_add_signed(d)) else { return n + 1 };
        let to = if !self.day_fits(t.date()) {
            t.date().succ_opt().map(|d| d.and_time(NaiveTime::MIN))
        } else if !self.hours.is_empty() && !self.hours.contains(&t.hour()) {
            t.date().and_hms_opt(t.hour(), 0, 0).map(|h| h + Duration::hours(1))
        } else {
            None
        };
        // the first step at or after it
        to.map_or(n + 1, |to| ((to - start).num_seconds() + secs - 1).div_euclid(secs).max(n + 1))
    }

    /// Which stretch (day, week, month…) a moment is in, a little before it.
    fn stretches(&self, start: NaiveDateTime, at: NaiveDateTime) -> i64 {
        let secs = (at - start).num_seconds();
        let every = i64::from(self.every);
        let n = match self.freq {
            Freq::Secondly => secs,
            Freq::Minutely => secs / 60,
            Freq::Hourly => secs / 3600,
            Freq::Daily => secs / 86_400,
            Freq::Weekly => secs / (7 * 86_400),
            Freq::Monthly => i64::from((at.year() - start.year()) * 12) + i64::from(at.month()) - i64::from(start.month()),
            Freq::Yearly => i64::from(at.year() - start.year()),
        };
        (n / every - 2).max(0)
    }

    /// The nth stretch: when it begins, and the times in it, in order.
    fn stretch(&self, start: NaiveDateTime, n: i64) -> Option<(NaiveDateTime, Vec<NaiveDateTime>)> {
        let step = n.checked_mul(i64::from(self.every))?;
        let day = |d: NaiveDate| d.and_time(NaiveTime::MIN);
        let (first, days): (NaiveDateTime, Vec<NaiveDate>) = match self.freq {
            Freq::Yearly => {
                let y = start.year().checked_add(i32::try_from(step).ok()?)?;
                if y > 9000 {
                    return None;
                }
                (day(NaiveDate::from_ymd_opt(y, 1, 1)?), self.in_year(start, y))
            }
            Freq::Monthly => {
                let m = i64::from(start.year()) * 12 + i64::from(start.month0()) + step;
                let (y, m) = (i32::try_from(m.div_euclid(12)).ok()?, m.rem_euclid(12) as u32 + 1);
                if y > 9000 {
                    return None;
                }
                (day(NaiveDate::from_ymd_opt(y, m, 1)?), self.in_month(start, y, m))
            }
            Freq::Weekly => {
                let back = (7 + start.weekday().num_days_from_monday() - self.week_from.num_days_from_monday()) % 7;
                let w = start.date() - Duration::days(i64::from(back)) + Duration::try_days(step.checked_mul(7)?)?;
                if w.year() > 9000 {
                    return None;
                }
                let days = (0..7)
                    .map(|i| w + Duration::days(i))
                    .filter(|d| if self.days.is_empty() { d.weekday() == start.weekday() } else { self.days.iter().any(|x| x.day == d.weekday()) })
                    .filter(|d| self.months.is_empty() || self.months.contains(&d.month()))
                    .collect();
                (day(w), days)
            }
            Freq::Daily => {
                let d = start.date().checked_add_signed(Duration::try_days(step)?)?;
                if d.year() > 9000 {
                    return None;
                }
                (day(d), if self.day_fits(d) { vec![d] } else { vec![] })
            }
            Freq::Hourly | Freq::Minutely | Freq::Secondly => return self.short(start, step),
        };
        let mut set = Vec::with_capacity(days.len());
        for d in days {
            self.hours_of(start, &mut |t| set.push(d.and_time(t)));
        }
        Some((first, self.picked(set)))
    }

    fn short(&self, start: NaiveDateTime, step: i64) -> Option<(NaiveDateTime, Vec<NaiveDateTime>)> {
        let by = match self.freq {
            Freq::Hourly => Duration::try_hours(step)?,
            Freq::Minutely => Duration::try_minutes(step)?,
            _ => Duration::try_seconds(step)?,
        };
        let t = start.checked_add_signed(by)?;
        let ok = self.day_fits(t.date())
            && (self.hours.is_empty() || self.hours.contains(&t.hour()))
            && (self.freq == Freq::Hourly || self.minutes.is_empty() || self.minutes.contains(&t.minute()))
            && (self.freq != Freq::Secondly || self.seconds.is_empty() || self.seconds.contains(&t.second()));
        let first = match self.freq {
            Freq::Hourly => t.date().and_hms_opt(t.hour(), 0, 0)?,
            Freq::Minutely => t.date().and_hms_opt(t.hour(), t.minute(), 0)?,
            _ => t,
        };
        if !ok {
            return Some((first, vec![]));
        }
        let mins = if self.freq == Freq::Hourly && !self.minutes.is_empty() { sorted(&self.minutes) } else { vec![t.minute()] };
        let secs = if self.freq != Freq::Secondly && !self.seconds.is_empty() { sorted(&self.seconds) } else { vec![t.second()] };
        let set = mins.iter().flat_map(|m| secs.iter().filter_map(move |s| t.date().and_hms_opt(t.hour(), *m, *s))).collect();
        Some((first, self.picked(set)))
    }

    fn hours_of(&self, start: NaiveDateTime, f: &mut dyn FnMut(NaiveTime)) {
        let or = |v: &Vec<u32>, own: u32| if v.is_empty() { vec![own] } else { sorted(v) };
        for h in or(&self.hours, start.hour()) {
            for m in or(&self.minutes, start.minute()) {
                for s in or(&self.seconds, start.second()) {
                    if let Some(t) = NaiveTime::from_hms_opt(h, m, s) {
                        f(t);
                    }
                }
            }
        }
    }

    fn picked(&self, set: Vec<NaiveDateTime>) -> Vec<NaiveDateTime> {
        if self.picks.is_empty() {
            return set;
        }
        let len = set.len() as i32;
        let mut out: Vec<NaiveDateTime> = self.picks.iter().filter_map(|p| set.get(usize::try_from(if *p > 0 { p - 1 } else { len + p }).ok()?).copied()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// A day by itself, for the rules that go through days and hours.
    fn day_fits(&self, d: NaiveDate) -> bool {
        let last = super::time::month_end(d).day() as i32;
        (self.months.is_empty() || self.months.contains(&d.month()))
            && (self.month_days.is_empty() || self.month_days.iter().any(|m| if *m > 0 { *m == d.day() as i32 } else { last + m + 1 == d.day() as i32 }))
            && (self.year_days.is_empty() || self.year_days.iter().any(|y| of_year(d.year(), *y) == Some(d)))
            && (self.days.is_empty() || self.days.iter().any(|x| x.day == d.weekday()))
    }

    fn in_month(&self, start: NaiveDateTime, y: i32, m: u32) -> Vec<NaiveDate> {
        if !self.months.is_empty() && !self.months.contains(&m) {
            return vec![];
        }
        let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else { return vec![] };
        let last = super::time::month_end(first).day() as i32;
        let mut days: Vec<i32> = if !self.month_days.is_empty() {
            self.month_days.iter().map(|d| if *d > 0 { *d } else { last + d + 1 }).filter(|d| (1..=last).contains(d)).collect()
        } else if self.days.is_empty() {
            vec![start.day() as i32].into_iter().filter(|d| *d <= last).collect()
        } else {
            (1..=last).collect()
        };
        if !self.days.is_empty() {
            let first_day = first.weekday().num_days_from_monday() as i32;
            days.retain(|d| {
                let wd = (first_day + d - 1).rem_euclid(7);
                self.days.iter().any(|x| {
                    x.day.num_days_from_monday() as i32 == wd
                        && match x.n {
                            0 => true,
                            n if n > 0 => (d - 1) / 7 + 1 == n,
                            n => (last - d) / 7 + 1 == -n,
                        }
                })
            });
        }
        days.sort_unstable();
        days.dedup();
        days.into_iter().filter_map(|d| NaiveDate::from_ymd_opt(y, m, d as u32)).collect()
    }

    fn in_year(&self, start: NaiveDateTime, y: i32) -> Vec<NaiveDate> {
        let mut out: Vec<NaiveDate> = Vec::new();
        if !self.year_days.is_empty() || !self.weeks.is_empty() {
            let first = NaiveDate::from_ymd_opt(y, 1, 1);
            let mut d = first;
            while let Some(x) = d.filter(|x| x.year() == y) {
                let by_week = self.weeks.is_empty() || self.week_fits(x, y);
                // weeks alone mean the start's own weekday
                let day_ok = if self.days.is_empty() { !self.year_days.is_empty() || !self.month_days.is_empty() || x.weekday() == start.weekday() } else { self.days.iter().any(|n| n.day == x.weekday()) };
                let last = super::time::month_end(x).day() as i32;
                let md = self.month_days.is_empty() || self.month_days.iter().any(|m| if *m > 0 { *m == x.day() as i32 } else { last + m + 1 == x.day() as i32 });
                if by_week && day_ok && md && (self.months.is_empty() || self.months.contains(&x.month())) && (self.year_days.is_empty() || self.year_days.iter().any(|n| of_year(y, *n) == Some(x))) {
                    out.push(x);
                }
                d = x.succ_opt();
            }
            return out;
        }
        let whole_year = self.months.is_empty() && self.month_days.is_empty() && !self.days.is_empty();
        if whole_year {
            // "the 20th Monday of the year"
            let (Some(first), Some(last)) = (NaiveDate::from_ymd_opt(y, 1, 1), NaiveDate::from_ymd_opt(y, 12, 31)) else { return out };
            let len = last.ordinal() as i32;
            for i in 1..=len {
                let d = first + Duration::days(i64::from(i - 1));
                if self.days.iter().any(|x| {
                    x.day == d.weekday()
                        && match x.n {
                            0 => true,
                            n if n > 0 => (i - 1) / 7 + 1 == n,
                            n => (len - i) / 7 + 1 == -n,
                        }
                }) {
                    out.push(d);
                }
            }
            return out;
        }
        let months: Vec<u32> = if !self.months.is_empty() {
            sorted(&self.months)
        } else if !self.month_days.is_empty() {
            (1..=12).collect()
        } else {
            vec![start.month()]
        };
        let inner = Rule { months: vec![], ..self.clone() };
        for m in months {
            out.extend(inner.in_month(start, y, m));
        }
        out
    }

    /// Whether a day is in one of the rule's weeks of year `y`: week one is the first
    /// with four days in the year.
    fn week_fits(&self, d: NaiveDate, y: i32) -> bool {
        let from = self.week_from.num_days_from_monday();
        let one = |y: i32| NaiveDate::from_ymd_opt(y, 1, 4).map(|j| super::time::week_start(j, from));
        let (Some(first), Some(next)) = (one(y), one(y + 1)) else { return false };
        let count = (next - first).num_days() / 7;
        // the days before week one belong to the last week of the year before, and those
        // after the last one to the next year's: they go by that year's numbers
        let n = (d - first).num_days().div_euclid(7) + 1;
        if n < 1 {
            let Some(before) = one(y - 1) else { return false };
            let len = (first - before).num_days() / 7;
            return self.weeks.iter().any(|w| i64::from(*w) == len || *w == -1);
        }
        if n > count {
            return self.weeks.contains(&1);
        }
        self.weeks.iter().any(|w| i64::from(*w) == n || i64::from(*w) + count + 1 == n)
    }

    // ── in words ──────────────────────────────────────────────────────────

    /// "Every week on Monday and Thursday, until 3 March 2027".
    pub fn words(&self, start: NaiveDateTime) -> String {
        let n = self.every;
        let of = |one: &str, unit: &str| if n == 1 { one.to_string() } else if n == 2 { format!("Every other {unit}") } else { format!("Every {n} {unit}s") };
        let plain_days: Vec<Weekday> = self.days.iter().filter(|d| d.n == 0).map(|d| d.day).collect();
        let workdays = plain_days.len() == 5 && self.days.len() == 5 && !plain_days.contains(&Weekday::Sat) && !plain_days.contains(&Weekday::Sun);
        let mut s = match self.freq {
            Freq::Secondly => of("Every second", "second"),
            Freq::Minutely => of("Every minute", "minute"),
            Freq::Hourly => of("Every hour", "hour"),
            Freq::Daily if workdays && n == 1 => "Every weekday".into(),
            Freq::Daily => of("Every day", "day"),
            Freq::Weekly if workdays && n == 1 => "Every weekday".into(),
            Freq::Weekly if plain_days.len() == 7 && n == 1 => "Every day".into(),
            Freq::Weekly => {
                let mut days = if plain_days.is_empty() { vec![start.weekday()] } else { plain_days.clone() };
                days.sort_by_key(|d| (7 + d.num_days_from_monday() - self.week_from.num_days_from_monday()) % 7);
                format!("{} on {}", of("Every week", "week"), and(&days.iter().map(|d| day_name(*d).to_string()).collect::<Vec<_>>()))
            }
            Freq::Monthly => format!("{} {}", of("Every month", "month"), self.which_day(start)),
            Freq::Yearly => {
                let months = if self.months.is_empty() { vec![start.month()] } else { self.months.clone() };
                let names = and(&months.iter().map(|m| month_name(*m).to_string()).collect::<Vec<_>>());
                if self.days.is_empty() && self.month_days.len() < 2 {
                    let d = self.month_days.first().copied().unwrap_or(start.day() as i32);
                    if d > 0 { format!("{} on {d} {names}", of("Every year", "year")) } else { format!("{} on the last day of {names}", of("Every year", "year")) }
                } else {
                    format!("{} {} of {names}", of("Every year", "year"), self.which_day(start))
                }
            }
        };
        if let Some(n) = self.count {
            s += &if n == 1 { ", once".to_string() } else { format!(", {n} times") };
        } else if let Some(u) = self.until {
            s += &format!(", until {}", u.format("%-d %B %Y"));
        }
        s
    }

    fn which_day(&self, start: NaiveDateTime) -> String {
        let nth = |n: i32| match n {
            1 => "first".to_string(),
            2 => "second".into(),
            3 => "third".into(),
            4 => "fourth".into(),
            5 => "fifth".into(),
            -1 => "last".into(),
            -2 => "second to last".into(),
            n if n < 0 => format!("{} to last", ordinal(-n)),
            n => ordinal(n),
        };
        if !self.days.is_empty() {
            let work = self.days.len() == 5 && !self.days.iter().any(|d| matches!(d.day, Weekday::Sat | Weekday::Sun));
            if let ([p], true) = (self.picks.as_slice(), self.days.iter().all(|d| d.n == 0)) {
                let what = if work { "weekday".to_string() } else if self.days.len() == 7 { "day".into() } else { and(&self.days.iter().map(|d| day_name(d.day).to_string()).collect::<Vec<_>>()) };
                return format!("on the {} {what}", nth(*p));
            }
            let days: Vec<String> = self.days.iter().map(|d| if d.n == 0 { format!("every {}", day_name(d.day)) } else { format!("the {} {}", nth(d.n), day_name(d.day)) }).collect();
            return format!("on {}", and(&days));
        }
        let days = if self.month_days.is_empty() { vec![start.day() as i32] } else { self.month_days.clone() };
        if days == [-1] {
            return "on the last day".into();
        }
        format!("on the {}", and(&days.iter().map(|d| if *d > 0 { ordinal(*d) } else { format!("{} day", nth(*d)) }).collect::<Vec<_>>()))
    }
}

fn sorted(v: &[u32]) -> Vec<u32> {
    let mut v = v.to_vec();
    v.sort_unstable();
    v.dedup();
    v
}

/// The nth day of a year, from its end when negative.
fn of_year(y: i32, n: i32) -> Option<NaiveDate> {
    if n > 0 {
        return NaiveDate::from_yo_opt(y, n as u32);
    }
    let len = NaiveDate::from_ymd_opt(y, 12, 31)?.ordinal() as i32;
    NaiveDate::from_yo_opt(y, u32::try_from(len + n + 1).ok()?)
}

pub fn ordinal(n: i32) -> String {
    let end = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

pub fn and(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

pub fn day_name(d: Weekday) -> &'static str {
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][d.num_days_from_monday() as usize]
}

pub fn month_name(m: u32) -> &'static str {
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][(m.clamp(1, 12) - 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn all(rule: &str, start: &str, n: usize) -> Vec<String> {
        let r = Rule::parse(rule).unwrap();
        r.times(t(start), t(start), t("2100-01-01 00:00")).into_iter().take(n).map(|x| x.format("%Y-%m-%d").to_string()).collect()
    }

    #[test]
    fn the_usual_ones() {
        assert_eq!(all("FREQ=WEEKLY;BYDAY=TU,TH;COUNT=4", "2026-09-01 09:00", 9), ["2026-09-01", "2026-09-03", "2026-09-08", "2026-09-10"]);
        assert_eq!(all("FREQ=MONTHLY;BYDAY=-1FR", "2026-09-25 09:00", 3), ["2026-09-25", "2026-10-30", "2026-11-27"]);
        assert_eq!(all("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "2026-10-30 09:00", 3), ["2026-10-30", "2026-11-30", "2026-12-31"]);
        assert_eq!(all("FREQ=YEARLY", "2024-02-29 09:00", 2), ["2024-02-29", "2028-02-29"]);
        assert_eq!(all("FREQ=MONTHLY", "2026-01-31 09:00", 3), ["2026-01-31", "2026-03-31", "2026-05-31"]);
        // a rule that never comes ends
        assert!(all("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", "2026-01-01 09:00", 1).is_empty());
    }

    #[test]
    fn a_window_far_on_is_the_same_as_counting_there() {
        for (rule, start) in [
            ("FREQ=DAILY;INTERVAL=3", "2011-03-07 08:15"),
            ("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,SU;WKST=SU", "2011-03-07 08:15"),
            ("FREQ=MONTHLY;INTERVAL=5;BYMONTHDAY=31,-2", "2011-03-07 08:15"),
            ("FREQ=YEARLY;INTERVAL=3;BYDAY=2MO;BYMONTH=5", "2011-03-07 08:15"),
            ("FREQ=HOURLY;INTERVAL=11", "2011-03-07 08:15"),
        ] {
            let r = Rule::parse(rule).unwrap();
            let (from, to) = (t("2026-04-01 00:00"), t("2027-06-01 00:00"));
            // the same with a count is gone through one by one
            let slow: Vec<_> = Rule { count: Some(19_999), ..r.clone() }.times(t(start), t(start), to).into_iter().filter(|x| *x >= from).collect();
            assert_eq!(r.times(t(start), from, to), slow, "{rule}");
        }
    }

    #[test]
    fn ends() {
        let r = Rule::parse("FREQ=WEEKLY;UNTIL=20261231T235959Z").unwrap();
        assert!(r.until_utc);
        assert_eq!(r.last(t("2020-01-01 10:00")).unwrap(), t("2026-12-30 10:00"));
        assert_eq!(Rule::parse("FREQ=DAILY;COUNT=10").unwrap().last(t("2026-01-01 10:00")).unwrap(), t("2026-01-10 10:00"));
        assert!(Rule::parse("FREQ=DAILY").unwrap().last(t("2026-01-01 10:00")).is_none());
        // an end by day keeps that day
        assert_eq!(all("FREQ=DAILY;UNTIL=20260103", "2026-01-01 10:00", 9).len(), 3);
    }

    #[test]
    fn written_back_as_read() {
        for r in ["FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=MO,-1FR;COUNT=3", "FREQ=YEARLY;BYMONTH=1,2;BYMONTHDAY=-1;BYSETPOS=2;UNTIL=20270101T000000Z", "FREQ=DAILY;UNTIL=20270101"] {
            assert_eq!(Rule::parse(r).unwrap().text(), r);
        }
        assert!(Rule::parse("FREQ=SOMETIMES").is_none());
        assert!(Rule::parse("BYDAY=MO").is_none());
    }

    #[test]
    fn in_words() {
        let w = |r: &str| Rule::parse(r).unwrap().words(t("2026-12-31 09:00"));
        assert_eq!(w("FREQ=DAILY"), "Every day");
        assert_eq!(w("FREQ=WEEKLY"), "Every week on Thursday");
        assert_eq!(w("FREQ=WEEKLY;INTERVAL=2;BYDAY=TH,MO"), "Every other week on Monday and Thursday");
        assert_eq!(w("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"), "Every weekday");
        assert_eq!(w("FREQ=MONTHLY;BYMONTHDAY=-1"), "Every month on the last day");
        assert_eq!(w("FREQ=MONTHLY;BYDAY=2TU;COUNT=5"), "Every month on the second Tuesday, 5 times");
        assert_eq!(w("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1"), "Every month on the last weekday");
        assert_eq!(w("FREQ=YEARLY;UNTIL=20300101"), "Every year on 31 December, until 1 January 2030");
        assert_eq!(w("FREQ=MONTHLY;INTERVAL=3"), "Every 3 months on the 31st");
    }

    /// Against python-dateutil's answers, some hundreds of made-up rules
    /// (rule_cases.py writes the file).
    #[test]
    fn as_dateutil_has_it() {
        let cases = include_str!("rule_cases.txt");
        let mut n = 0;
        for line in cases.lines().filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split('|').collect();
            let r = Rule::parse(f[1]).unwrap();
            let start = NaiveDateTime::parse_from_str(f[0], "%Y%m%dT%H%M%S").unwrap();
            let want: Vec<&str> = f[2].split(',').filter(|x| !x.is_empty()).collect();
            let got: Vec<String> = r.times(start, start, start + Duration::days(365 * 12)).into_iter().take(want.len().max(1)).map(|x| x.format("%Y%m%dT%H%M%S").to_string()).collect();
            assert_eq!(got, want, "{} from {}", f[1], f[0]);
            n += 1;
        }
        assert!(n > 300);
    }
}

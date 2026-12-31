//! When something is: a whole day, or an hour in some place.
//!
//! Times are kept as they were written, the clock's own hour and the place whose
//! clock it is, and only become a moment (seconds since 1970) to be compared or
//! shown. "Every Monday at nine in Lisbon" stays at nine when the clocks change.

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Zone {
    /// Whatever clock the reader has: "breakfast at eight", wherever that is.
    Floating,
    Utc,
    Named(Tz),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum When {
    Day(NaiveDate),
    At(NaiveDateTime, Zone),
}

static HERE: std::sync::Mutex<Option<(std::time::Instant, Tz)>> = std::sync::Mutex::new(None);

/// Android's word for where it is: it has no file that says so.
#[cfg(phone)]
static SAID: std::sync::Mutex<Option<Tz>> = std::sync::Mutex::new(None);

/// The phone is in this zone now. True: that's another than before.
#[cfg(phone)]
pub fn moved_to(name: &str) -> bool {
    let z = zone_named(name);
    let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if z.is_none() || *said == z {
        return false;
    }
    *said = z;
    *HERE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    true
}

/// The clock on this computer. A test sets its own.
pub fn here() -> Tz {
    #[cfg(test)]
    if let Some(z) = TEST_HERE.with(std::cell::Cell::get) {
        return z;
    }
    let mut kept = HERE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // a laptop travels: looked at again every few minutes
    if let Some((at, z)) = *kept
        && at.elapsed().as_secs() < 300
    {
        return z;
    }
    let z = proper(system_zone().unwrap_or(Tz::UTC));
    *kept = Some((std::time::Instant::now(), z));
    z
}

#[cfg(test)]
thread_local! {
    pub static TEST_HERE: std::cell::Cell<Option<Tz>> = const { std::cell::Cell::new(None) };
}

/// Some systems still go by an old name for a zone ("Portugal", "US/Pacific"), which not
/// every calendar server knows.
fn proper(z: Tz) -> Tz {
    const OLD: [(&str, &str); 44] = [
        ("Portugal", "Europe/Lisbon"), ("Poland", "Europe/Warsaw"), ("Turkey", "Europe/Istanbul"), ("Eire", "Europe/Dublin"), ("GB", "Europe/London"), ("GB-Eire", "Europe/London"), ("W-SU", "Europe/Moscow"),
        ("Iceland", "Atlantic/Reykjavik"), ("Japan", "Asia/Tokyo"), ("Singapore", "Asia/Singapore"), ("Hongkong", "Asia/Hong_Kong"), ("PRC", "Asia/Shanghai"), ("ROC", "Asia/Taipei"), ("ROK", "Asia/Seoul"),
        ("Iran", "Asia/Tehran"), ("Israel", "Asia/Jerusalem"), ("Egypt", "Africa/Cairo"), ("Libya", "Africa/Tripoli"), ("Cuba", "America/Havana"), ("Jamaica", "America/Jamaica"), ("Navajo", "America/Denver"),
        ("NZ", "Pacific/Auckland"), ("NZ-CHAT", "Pacific/Chatham"), ("Kwajalein", "Pacific/Kwajalein"), ("US/Eastern", "America/New_York"), ("US/Central", "America/Chicago"), ("US/Mountain", "America/Denver"),
        ("US/Pacific", "America/Los_Angeles"), ("US/Alaska", "America/Anchorage"), ("US/Hawaii", "Pacific/Honolulu"), ("US/Arizona", "America/Phoenix"), ("EST5EDT", "America/New_York"), ("CST6CDT", "America/Chicago"),
        ("MST7MDT", "America/Denver"), ("PST8PDT", "America/Los_Angeles"), ("Canada/Eastern", "America/Toronto"), ("Canada/Central", "America/Winnipeg"), ("Canada/Mountain", "America/Edmonton"),
        ("Canada/Pacific", "America/Vancouver"), ("Canada/Atlantic", "America/Halifax"), ("Brazil/East", "America/Sao_Paulo"), ("Mexico/General", "America/Mexico_City"), ("Chile/Continental", "America/Santiago"),
        ("Asia/Calcutta", "Asia/Kolkata"),
    ];
    OLD.iter().find(|(old, _)| *old == z.name()).and_then(|(_, new)| new.parse().ok()).unwrap_or(z)
}

fn system_zone() -> Option<Tz> {
    #[cfg(phone)]
    if let Some(z) = *SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        return Some(z);
    }
    if let Ok(z) = std::env::var("TZ")
        && let Some(z) = zone_named(z.trim_start_matches(':'))
    {
        return Some(z);
    }
    #[cfg(unix)]
    {
        // /etc/localtime points into the zones' folder; Debian also writes the name
        if let Ok(p) = std::fs::canonicalize("/etc/localtime") {
            let p = p.to_string_lossy().into_owned();
            if let Some((_, name)) = p.split_once("zoneinfo/")
                && let Some(z) = zone_named(name.trim_start_matches("posix/").trim_start_matches("right/"))
            {
                return Some(z);
            }
        }
        if let Ok(p) = std::fs::read_link("/etc/localtime") {
            let p = p.to_string_lossy().into_owned();
            if let Some((_, name)) = p.split_once("zoneinfo/")
                && let Some(z) = zone_named(name)
            {
                return Some(z);
            }
        }
        if let Some(z) = std::fs::read_to_string("/etc/timezone").ok().and_then(|n| zone_named(n.trim())) {
            return Some(z);
        }
    }
    #[cfg(windows)]
    if let Some(z) = windows_zone() {
        return Some(z);
    }
    by_offsets()
}

#[cfg(windows)]
fn windows_zone() -> Option<Tz> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("tzutil").arg("/g").creation_flags(0x0800_0000).output().ok()?;
    zone_named(String::from_utf8_lossy(&out.stdout).trim().trim_end_matches("_dstoff"))
}

/// A zone whose clock agrees with this computer's through the year.
fn by_offsets() -> Option<Tz> {
    let year = Utc::now().year();
    let at: Vec<DateTime<Utc>> = (1..=12).filter_map(|m| Utc.with_ymd_and_hms(year, m, 15, 12, 0, 0).single()).collect();
    let ours: Vec<i32> = at.iter().map(|t| t.with_timezone(&chrono::Local).offset().local_minus_utc()).collect();
    matching(&at, &ours)
}

fn matching(at: &[DateTime<Utc>], ours: &[i32]) -> Option<Tz> {
    // the big places first, so that the name says something
    const LIKELY: &[Tz] = &[
        Tz::Europe__London, Tz::Europe__Paris, Tz::Europe__Athens, Tz::America__New_York, Tz::America__Chicago, Tz::America__Denver, Tz::America__Los_Angeles, Tz::America__Phoenix,
        Tz::America__Sao_Paulo, Tz::Asia__Kolkata, Tz::Asia__Shanghai, Tz::Asia__Tokyo, Tz::Asia__Dubai, Tz::Australia__Sydney, Tz::Pacific__Auckland,
    ];
    let fits = |z: &Tz| at.iter().zip(ours).all(|(t, o)| t.with_timezone(z).offset().fix().local_minus_utc() == *o);
    LIKELY.iter().find(|z| fits(z)).or_else(|| chrono_tz::TZ_VARIANTS.iter().find(|z| fits(z))).copied()
}

/// A zone by the name a calendar gives it: the usual ones ("Europe/Lisbon"), the
/// same with something before it ("/citadel.org/…/Europe/Lisbon"), Windows' names
/// ("GMT Standard Time") and a few that are only offsets.
pub fn zone_named(name: &str) -> Option<Tz> {
    let name = name.trim().trim_matches('"');
    if name.is_empty() {
        return None;
    }
    if let Ok(z) = name.parse::<Tz>() {
        return Some(z);
    }
    if let Some(z) = chrono_tz::TZ_VARIANTS.iter().find(|z| z.name().eq_ignore_ascii_case(name)) {
        return Some(*z);
    }
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
    for n in [3, 2] {
        if parts.len() > n
            && let Ok(z) = parts[parts.len() - n..].join("/").parse::<Tz>()
        {
            return Some(z);
        }
    }
    let low = name.to_ascii_lowercase();
    if let Some((_, iana)) = WINDOWS.iter().find(|(w, _)| w.eq_ignore_ascii_case(name)) {
        return iana.parse().ok();
    }
    if matches!(low.as_str(), "z" | "utc" | "gmt" | "etc/utc" | "coordinated universal time" | "tzone://microsoft/utc") {
        return Some(Tz::UTC);
    }
    // "(UTC+01:00) Amsterdam, Berlin, …" as old Outlooks write it: by the city
    if low.starts_with("(utc") || low.starts_with("(gmt") {
        let cities = low.split_once(')').map(|(_, c)| c).unwrap_or("");
        for city in cities.split([',', '&']).map(|c| c.trim().replace(' ', "_")).filter(|c| c.len() > 3) {
            if let Some(z) = chrono_tz::TZ_VARIANTS.iter().find(|z| z.name().to_ascii_lowercase().rsplit('/').next() == Some(&city)) {
                return Some(*z);
            }
        }
    }
    None
}

/// Windows' names for the zones people use (from Unicode's windowsZones).
const WINDOWS: &[(&str, &str)] = &[
    ("Dateline Standard Time", "Etc/GMT+12"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("Pacific Standard Time (Mexico)", "America/Tijuana"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time", "America/Denver"),
    ("Mountain Standard Time (Mexico)", "America/Chihuahua"),
    ("Central America Standard Time", "America/Guatemala"),
    ("Central Standard Time", "America/Chicago"),
    ("Central Standard Time (Mexico)", "America/Mexico_City"),
    ("Canada Central Standard Time", "America/Regina"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Eastern Standard Time", "America/New_York"),
    ("Eastern Standard Time (Mexico)", "America/Cancun"),
    ("US Eastern Standard Time", "America/Indianapolis"),
    ("Venezuela Standard Time", "America/Caracas"),
    ("Paraguay Standard Time", "America/Asuncion"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Central Brazilian Standard Time", "America/Cuiaba"),
    ("SA Western Standard Time", "America/La_Paz"),
    ("Pacific SA Standard Time", "America/Santiago"),
    ("Newfoundland Standard Time", "America/St_Johns"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("SA Eastern Standard Time", "America/Cayenne"),
    ("Argentina Standard Time", "America/Buenos_Aires"),
    ("Greenland Standard Time", "America/Godthab"),
    ("Montevideo Standard Time", "America/Montevideo"),
    ("Bahia Standard Time", "America/Bahia"),
    ("Azores Standard Time", "Atlantic/Azores"),
    ("Cape Verde Standard Time", "Atlantic/Cape_Verde"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("Morocco Standard Time", "Africa/Casablanca"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Romance Standard Time", "Europe/Paris"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("W. Central Africa Standard Time", "Africa/Lagos"),
    ("Jordan Standard Time", "Asia/Amman"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Middle East Standard Time", "Asia/Beirut"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("Syria Standard Time", "Asia/Damascus"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("FLE Standard Time", "Europe/Kiev"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("Arabic Standard Time", "Asia/Baghdad"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Belarus Standard Time", "Europe/Minsk"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("E. Africa Standard Time", "Africa/Nairobi"),
    ("Iran Standard Time", "Asia/Tehran"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Azerbaijan Standard Time", "Asia/Baku"),
    ("Mauritius Standard Time", "Indian/Mauritius"),
    ("Georgian Standard Time", "Asia/Tbilisi"),
    ("Caucasus Standard Time", "Asia/Yerevan"),
    ("Afghanistan Standard Time", "Asia/Kabul"),
    ("West Asia Standard Time", "Asia/Tashkent"),
    ("Ekaterinburg Standard Time", "Asia/Yekaterinburg"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("India Standard Time", "Asia/Kolkata"),
    ("Sri Lanka Standard Time", "Asia/Colombo"),
    ("Nepal Standard Time", "Asia/Kathmandu"),
    ("Central Asia Standard Time", "Asia/Almaty"),
    ("Bangladesh Standard Time", "Asia/Dhaka"),
    ("Myanmar Standard Time", "Asia/Rangoon"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("Cen. Australia Standard Time", "Australia/Adelaide"),
    ("AUS Central Standard Time", "Australia/Darwin"),
    ("E. Australia Standard Time", "Australia/Brisbane"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("West Pacific Standard Time", "Pacific/Port_Moresby"),
    ("Tasmania Standard Time", "Australia/Hobart"),
    ("Vladivostok Standard Time", "Asia/Vladivostok"),
    ("Central Pacific Standard Time", "Pacific/Guadalcanal"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("Fiji Standard Time", "Pacific/Fiji"),
    ("Tonga Standard Time", "Pacific/Tongatapu"),
    ("Samoa Standard Time", "Pacific/Apia"),
];

/// The moment a clock in `tz` shows this. An hour the clocks jump over is taken
/// as the one after it, and one they go through twice as the first time.
pub fn moment(t: NaiveDateTime, tz: Tz) -> i64 {
    match tz.from_local_datetime(&t) {
        LocalResult::Single(x) => x.timestamp(),
        LocalResult::Ambiguous(a, _) => a.timestamp(),
        LocalResult::None => {
            // the offset from before the jump, as RFC 5545 has it
            let before = tz.from_local_datetime(&(t - Duration::hours(3))).earliest().map_or(0, |x| x.offset().fix().local_minus_utc());
            t.and_utc().timestamp() - i64::from(before)
        }
    }
}

/// What the clock in `tz` shows at a moment.
pub fn clock(at: i64, tz: Tz) -> NaiveDateTime {
    DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&tz).naive_local()
}

/// What this computer's clock shows at a moment.
pub fn local(at: i64) -> NaiveDateTime {
    clock(at, here())
}

pub fn today() -> NaiveDate {
    local(now()).date()
}

pub fn now() -> i64 {
    #[cfg(test)]
    if let Some(t) = TEST_NOW.with(std::cell::Cell::get) {
        return t;
    }
    Utc::now().timestamp()
}

#[cfg(test)]
thread_local! {
    pub static TEST_NOW: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// The moment a day begins here.
pub fn day_start(d: NaiveDate) -> i64 {
    moment(d.and_time(NaiveTime::MIN), here())
}

impl When {
    pub fn is_day(&self) -> bool {
        matches!(self, When::Day(_))
    }

    /// The moment it is, read on this computer: a whole day begins at midnight here.
    pub fn at(&self) -> i64 {
        self.at_in(here())
    }

    pub fn at_in(&self, here: Tz) -> i64 {
        match self {
            When::Day(d) => moment(d.and_time(NaiveTime::MIN), here),
            When::At(t, Zone::Floating) => moment(*t, here),
            When::At(t, Zone::Utc) => t.and_utc().timestamp(),
            When::At(t, Zone::Named(z)) => moment(*t, *z),
        }
    }

    /// The clock's own hour where it was written; midnight for a whole day.
    pub fn naive(&self) -> NaiveDateTime {
        match self {
            When::Day(d) => d.and_time(NaiveTime::MIN),
            When::At(t, _) => *t,
        }
    }

    /// The same kind of time with another hour on the clock.
    pub fn with(&self, t: NaiveDateTime) -> When {
        match self {
            When::Day(_) => When::Day(t.date()),
            When::At(_, z) => When::At(t, *z),
        }
    }

    /// The clock here.
    pub fn local(&self) -> NaiveDateTime {
        match self {
            When::Day(d) => d.and_time(NaiveTime::MIN),
            When::At(t, Zone::Floating) => *t,
            _ => local(self.at()),
        }
    }

    pub fn zone(&self) -> Zone {
        match self {
            When::Day(_) => Zone::Floating,
            When::At(_, z) => *z,
        }
    }

    /// A moment, on the clock of the same place.
    pub fn at_moment(&self, at: i64) -> When {
        match self {
            When::Day(_) => When::Day(local(at).date()),
            When::At(_, Zone::Floating) => When::At(local(at), Zone::Floating),
            When::At(_, Zone::Utc) => When::At(clock(at, Tz::UTC), Zone::Utc),
            When::At(_, Zone::Named(z)) => When::At(clock(at, *z), Zone::Named(*z)),
        }
    }

    /// An hour here, as something new is written.
    pub fn here(t: NaiveDateTime) -> When {
        When::At(t, Zone::Named(here()))
    }
}

/// "9:30" or "21:30", or with "am" and "pm" where that's the habit.
pub fn hour_words(t: NaiveTime, twelve: bool) -> String {
    use chrono::Timelike;
    if !twelve {
        return t.format("%-H:%M").to_string();
    }
    let (pm, h) = t.hour12();
    let half = if pm { "pm" } else { "am" };
    if t.minute() == 0 { format!("{h} {half}") } else { format!("{h}:{:02} {half}", t.minute()) }
}

/// "+1", "+5:30": how far a place's clock is from UTC at a moment.
pub fn offset_words(tz: Tz, at: i64) -> String {
    let s = offset(tz, at);
    let (h, m) = (s.abs() / 3600, s.abs() % 3600 / 60);
    let sign = if s < 0 { '−' } else { '+' };
    if m == 0 { format!("{sign}{h}") } else { format!("{sign}{h}:{m:02}") }
}

pub fn offset(tz: Tz, at: i64) -> i32 {
    DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&tz).offset().fix().local_minus_utc()
}

/// "Lisbon", "New York": a zone by its town.
pub fn town(tz: Tz) -> String {
    if tz == Tz::UTC {
        return "UTC".into();
    }
    tz.name().rsplit('/').next().unwrap_or(tz.name()).replace('_', " ")
}

/// The first day of the week a day is in. `first`: 0 is Monday, 6 is Sunday.
pub fn week_start(d: NaiveDate, first: u32) -> NaiveDate {
    let back = (7 + d.weekday().num_days_from_monday() - first % 7) % 7;
    d - Duration::days(i64::from(back))
}

pub fn month_start(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap_or(d)
}

/// The same day some months on, or that month's last when it's shorter.
pub fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let m = d.year() * 12 + d.month0() as i32 + n;
    let (y, m0) = (m.div_euclid(12), m.rem_euclid(12) as u32);
    NaiveDate::from_ymd_opt(y, m0 + 1, d.day()).unwrap_or_else(|| month_end(NaiveDate::from_ymd_opt(y, m0 + 1, 1).unwrap_or(d)))
}

pub fn month_end(d: NaiveDate) -> NaiveDate {
    let (y, m) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
    NaiveDate::from_ymd_opt(y, m, 1).map_or(d, |x| x - Duration::days(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn old_names_of_zones() {
        for (old, new) in [(Tz::Portugal, "Europe/Lisbon"), (Tz::Japan, "Asia/Tokyo"), (Tz::US__Pacific, "America/Los_Angeles"), (Tz::Europe__Paris, "Europe/Paris")] {
            assert_eq!(proper(old).name(), new);
        }
    }

    #[test]
    fn zones_go_by_many_names() {
        let lisbon = Some(Tz::Europe__Lisbon);
        assert_eq!(zone_named("Europe/Lisbon"), lisbon);
        assert_eq!(zone_named("/citadel.org/20260101_1/Europe/Lisbon"), lisbon);
        assert_eq!(zone_named("/freeassociation.sourceforge.net/America/Argentina/Ushuaia"), Some(Tz::America__Argentina__Ushuaia));
        assert_eq!(zone_named("Romance Standard Time"), Some(Tz::Europe__Paris));
        assert_eq!(zone_named("(UTC+01:00) Amsterdam, Berlin, Bern, Rome"), Some(Tz::Europe__Amsterdam));
        assert_eq!(zone_named("Somewhere else"), None);
        // every Windows name leads to a zone there is
        for (w, _) in WINDOWS {
            assert!(zone_named(w).is_some(), "{w}");
        }
    }

    #[test]
    fn the_hours_the_clocks_change() {
        let z = Tz::Europe__Lisbon;
        // 29 March 2026: one o'clock becomes two
        assert_eq!(clock(moment(t("2026-03-29 01:30"), z), z), t("2026-03-29 02:30"));
        // 25 October 2026: one to two comes twice, the first is meant
        let first = moment(t("2026-10-25 01:30"), z);
        assert_eq!(offset(z, first), 3600);
        // nine stays nine on both sides
        assert_eq!(moment(t("2026-03-30 09:00"), z) - moment(t("2026-03-28 09:00"), z), 47 * 3600);
    }

    #[test]
    fn months_and_weeks() {
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!(add_months(d(2026, 1, 31), 1), d(2026, 2, 28));
        assert_eq!(add_months(d(2026, 1, 15), -1), d(2025, 12, 15));
        assert_eq!(week_start(d(2026, 12, 31), 0), d(2026, 12, 28));
        assert_eq!(week_start(d(2026, 12, 31), 6), d(2026, 12, 27));
        assert_eq!(week_start(d(2026, 12, 28), 0), d(2026, 12, 28));
        assert_eq!(month_end(d(2028, 2, 3)), d(2028, 2, 29));
    }

    #[test]
    fn a_zone_by_its_offsets() {
        let at: Vec<_> = (1..=12).filter_map(|m| Utc.with_ymd_and_hms(2026, m, 15, 12, 0, 0).single()).collect();
        let kathmandu = vec![20700; 12];
        assert_eq!(town(matching(&at, &kathmandu).unwrap()), "Kathmandu");
    }

    #[test]
    fn hours_in_words() {
        let h = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        assert_eq!(hour_words(h(9, 5), false), "9:05");
        assert_eq!(hour_words(h(0, 0), true), "12 am");
        assert_eq!(hour_words(h(15, 30), true), "3:30 pm");
        assert_eq!(offset_words(Tz::Asia__Kolkata, 0), "+5:30");
    }
}

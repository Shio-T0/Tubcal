//! How times, lengths and counts read.

use chrono::{Datelike, Local, TimeZone};

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn plural(n: i64, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// "just now", "3 hours ago", "2 weeks ago", "4 Mar 2023".
pub fn ago(t: i64) -> String {
    if t <= 0 {
        return String::new();
    }
    let d = now() - t;
    if d < 0 {
        return until(t);
    }
    if d < 60 {
        return "just now".into();
    }
    if d < 3600 {
        return format!("{} ago", plural(d / 60, "minute"));
    }
    if d < 86400 {
        return format!("{} ago", plural(d / 3600, "hour"));
    }
    if d < 7 * 86400 {
        return format!("{} ago", plural(d / 86400, "day"));
    }
    if d < 35 * 86400 {
        return format!("{} ago", plural(d / (7 * 86400), "week"));
    }
    if d < 365 * 86400 {
        return format!("{} ago", plural(d / (30 * 86400), "month"));
    }
    date(t)
}

/// Like `ago`, but in years past a year: for times only known roughly, such as
/// YouTube's "9 years ago", where a date would claim more than is known.
pub fn ago_rough(t: i64) -> String {
    let d = now() - t;
    if t > 0 && d >= 365 * 86400 {
        return format!("{} ago", plural(((d as f64) / (365.25 * 86400.0)).round() as i64, "year"));
    }
    ago(t)
}

/// "in 2 hours", "tomorrow at 18:00".
pub fn until(t: i64) -> String {
    let d = t - now();
    if d <= 0 {
        return "any moment".into();
    }
    if d < 3600 {
        return format!("in {}", plural((d / 60).max(1), "minute"));
    }
    if d < 86400 {
        return format!("in {}", plural(d / 3600, "hour"));
    }
    match Local.timestamp_opt(t, 0).single() {
        Some(dt) => {
            let today = Local::now().date_naive();
            if dt.date_naive() == today.succ_opt().unwrap_or(today) {
                format!("tomorrow at {}", dt.format("%H:%M"))
            } else {
                format!("{} at {}", dt.format("%a %-d %b"), dt.format("%H:%M"))
            }
        }
        None => String::new(),
    }
}

pub fn date(t: i64) -> String {
    match Local.timestamp_opt(t, 0).single() {
        Some(dt) => {
            if dt.year() == Local::now().year() {
                dt.format("%-d %b").to_string()
            } else {
                dt.format("%-d %b %Y").to_string()
            }
        }
        None => String::new(),
    }
}

pub fn long_date(t: i64) -> String {
    match Local.timestamp_opt(t, 0).single() {
        Some(dt) => dt.format("%-d %B %Y").to_string(),
        None => String::new(),
    }
}

pub fn clock_at(t: i64) -> String {
    match Local.timestamp_opt(t, 0).single() {
        Some(dt) => dt.format("%H:%M").to_string(),
        None => String::new(),
    }
}

/// A day that's still to come, whole: "today", "tomorrow, Monday 28 December",
/// "Sunday 3 January 2027, in 11 days". `day_label` is for days gone by.
pub fn day_ahead(t: i64) -> String {
    let Some(dt) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let today = Local::now().date_naive();
    let day = dt.format(if dt.year() == today.year() { "%A %-d %B" } else { "%A %-d %B %Y" }).to_string();
    match (dt.date_naive() - today).num_days() {
        0 => "today".into(),
        1 => format!("tomorrow, {day}"),
        n if n > 1 => format!("{day}, in {n} days,"),
        _ => day,
    }
}

/// "Today", "Yesterday", "Tuesday", "3 March", "3 March 2024".
pub fn day_label(t: i64) -> String {
    if t <= 0 {
        return "Undated".into();
    }
    let Some(dt) = Local.timestamp_opt(t, 0).single() else { return "Undated".into() };
    let today = Local::now().date_naive();
    let diff = (today - dt.date_naive()).num_days();
    if diff <= 0 {
        "Today".into()
    } else if diff == 1 {
        "Yesterday".into()
    } else if diff < 7 {
        dt.format("%A").to_string()
    } else if dt.year() == today.year() {
        dt.format("%-d %B").to_string()
    } else {
        dt.format("%-d %B %Y").to_string()
    }
}

/// "12:34" or "1:02:03".
pub fn length(secs: f64) -> String {
    if !(secs > 0.0) {
        return String::new();
    }
    let s = secs.round() as i64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "12 min left", "1 h 4 min left".
pub fn left(secs: f64) -> String {
    let m = (secs / 60.0).round() as i64;
    if m < 1 {
        "a moment left".into()
    } else if m < 60 {
        format!("{m} min left")
    } else {
        format!("{} h {} min left", m / 60, m % 60)
    }
}

/// 94552 → "94K", 1_200_000 → "1.2M".
pub fn count(n: i64) -> String {
    let f = n as f64;
    if n < 1000 {
        n.to_string()
    } else if n < 10_000 {
        let v = f / 1000.0;
        if (v * 10.0).round() % 10.0 == 0.0 { format!("{}K", v.round()) } else { format!("{v:.1}K") }
    } else if n < 1_000_000 {
        format!("{}K", (f / 1000.0).round())
    } else if n < 10_000_000 {
        let v = f / 1_000_000.0;
        if (v * 10.0).round() % 10.0 == 0.0 { format!("{}M", v.round()) } else { format!("{v:.1}M") }
    } else if n < 1_000_000_000 {
        format!("{}M", (f / 1_000_000.0).round())
    } else {
        format!("{:.1}B", f / 1_000_000_000.0)
    }
}

/// 94552 → "94,552".
pub fn grouped(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

pub fn plural_of(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The evening, for the theme that follows the day: 19:00 to 6:30.
pub fn is_evening() -> bool {
    use chrono::Timelike;
    let t = Local::now();
    let m = t.hour() * 60 + t.minute();
    m >= 19 * 60 || m < 6 * 60 + 30
}

/// "now", "12m", "3h", "2d", "5w", "4mo", "2y": a time ago in a few letters.
pub fn short_ago(t: i64) -> String {
    if t <= 0 {
        return String::new();
    }
    let d = (now() - t).max(0);
    match d {
        d if d < 60 => "now".into(),
        d if d < 3600 => format!("{}m", d / 60),
        d if d < 86400 => format!("{}h", d / 3600),
        d if d < 7 * 86400 => format!("{}d", d / 86400),
        d if d < 60 * 86400 => format!("{}w", d / (7 * 86400)),
        d if d < 365 * 86400 => format!("{}mo", d / (30 * 86400)),
        d => format!("{}y", d / (365 * 86400)),
    }
}

pub fn year_now() -> i64 {
    chrono::Local::now().year() as i64
}

/// "Wednesday".
pub fn weekday() -> String {
    Local::now().format("%A").to_string()
}

/// "10 December".
pub fn day_month() -> String {
    Local::now().format("%-d %B").to_string()
}

/// "Morning", "Afternoon", "Evening", "Late night".
pub fn part_of_day() -> &'static str {
    use chrono::Timelike;
    match Local::now().hour() {
        5..=11 => "Morning",
        12..=17 => "Afternoon",
        18..=22 => "Evening",
        _ => "Late night",
    }
}

/// Seconds as "3 h 20 min", "45 min", "under a minute".
pub fn span(secs: f64) -> String {
    let m = (secs / 60.0).round() as i64;
    if m < 1 {
        return "under a minute".into();
    }
    if m < 60 {
        return format!("{m} min");
    }
    let (h, m) = (m / 60, m % 60);
    if m == 0 { format!("{h} h") } else { format!("{h} h {m} min") }
}

/// Seconds as a figure to print large: "3.5 h", "45 min".
pub fn span_short(secs: f64) -> String {
    let m = secs / 60.0;
    if m < 60.0 {
        return format!("{} min", m.round() as i64);
    }
    let h = m / 60.0;
    if h < 10.0 { format!("{:.1} h", h).replace(".0 h", " h") } else { format!("{} h", h.round() as i64) }
}

/// The start of the local day `days_back` days before today, as a timestamp.
pub fn day_start(days_back: i64) -> i64 {
    let today = Local::now().date_naive() - chrono::Duration::days(days_back);
    today
        .and_hms_opt(0, 0, 0)
        .and_then(|d| Local.from_local_datetime(&d).earliest())
        .map(|d| d.timestamp())
        .unwrap_or(0)
}

/// A weekday's first letter, `days_back` days before today.
pub fn weekday_letter(days_back: i64) -> String {
    let d = Local::now().date_naive() - chrono::Duration::days(days_back);
    d.format("%a").to_string().chars().next().map(String::from).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rough_times_past_a_year_are_years() {
        let year = 365.25 * 86400.0;
        assert_eq!(ago_rough(now() - (9.0 * year) as i64), "9 years ago");
        assert_eq!(ago_rough(now() - year as i64), "1 year ago");
        assert_eq!(ago_rough(now() - 3 * 86400), "3 days ago");
        assert_eq!(ago_rough(0), "");
    }
}

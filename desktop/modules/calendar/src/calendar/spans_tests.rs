use super::*;
use crate::calendar::{event, time};

/// A Thursday, ten past ten in the morning.
fn now() -> NaiveDateTime {
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
    NaiveDate::from_ymd_opt(2026, 12, 31).unwrap().and_hms_opt(10, 10, 0).unwrap()
}

fn say(text: &str) -> String {
    let Some(s) = span(text, now(), 0) else { return "none".into() };
    let last = s.first + Duration::days(s.days - 1);
    let part = s.part.map(|(a, b)| format!(" {}-{}", a.format("%H:%M"), if b.date() > a.date() { "24:00".to_string() } else { b.format("%H:%M").to_string() })).unwrap_or_default();
    if last == s.first { format!("{}{part}", s.first) } else { format!("{} – {last}{part}", s.first) }
}

#[test]
fn days_that_are_asked_for() {
    for (text, want) in [
        ("today", "2026-12-31"),
        ("What do I have tomorrow?", "2027-01-01"),
        ("tomorrow.", "2027-01-01"),
        ("yesterday", "2026-12-30"),
        ("this week", "2026-12-28 – 2027-01-03"),
        ("How does my week look next week?", "2027-01-04 – 2027-01-10"),
        ("last week", "2026-12-21 – 2026-12-27"),
        ("the rest of the week", "2026-12-31 – 2027-01-03"),
        ("tuesday next week", "2027-01-05"),
        ("next week tuesday", "2027-01-05"),
        ("next month", "2027-01-01 – 2027-01-31"),
        ("this month", "2026-12-01 – 2026-12-31"),
        ("last month", "2026-11-01 – 2026-11-30"),
        ("January", "2027-01-01 – 2027-01-31"),
        ("in march", "2027-03-01 – 2027-03-31"),
        ("what's on in may 2028", "2028-05-01 – 2028-05-31"),
        ("may I ask something", "none"),
        ("3 january", "2027-01-03"),
        ("What do I have between the 10th and the 13th of January?", "2027-01-10 – 2027-01-13"),
        ("between monday and wednesday", "2027-01-04 – 2027-01-06"),
        ("am I free between 3 and 5 tomorrow", "2027-01-01 15:00-17:00"),
        ("10 to 13 january", "2027-01-10 – 2027-01-13"),
        ("from the 10th to the 13th of January", "2027-01-10 – 2027-01-13"),
        ("from the 10th to the 13th", "2027-01-10 – 2027-01-13"),
        ("January 3", "2027-01-03"),
        ("the 3rd of january", "2027-01-03"),
        ("Tuesday, 5 January 2027", "2027-01-05"),
        ("2027-01-05", "2027-01-05"),
        ("2027-01-04 to 2027-01-10", "2027-01-04 – 2027-01-10"),
        ("3-12 april", "2027-04-03 – 2027-04-12"),
        ("friday to sunday", "2027-01-01 – 2027-01-03"),
        ("the weekend", "2027-01-02 – 2027-01-03"),
        ("this weekend", "2027-01-02 – 2027-01-03"),
        ("next weekend", "2027-01-09 – 2027-01-10"),
        ("the next 10 days", "2026-12-31 – 2027-01-09"),
        ("in the next two weeks", "2026-12-31 – 2027-01-13"),
        ("the last three days", "2026-12-28 – 2026-12-31"),
        ("the next few days", "2026-12-31 – 2027-01-06"),
        ("last friday", "2026-12-25"),
        ("in 2028", "2028-01-01 – 2028-12-31"),
        ("friday evening", "2027-01-01 17:00-24:00"),
        ("tomorrow morning", "2027-01-01 06:00-12:00"),
        ("this afternoon", "2026-12-31 12:00-18:00"),
        ("tonight", "2026-12-31 17:00-24:00"),
        ("am I free friday at 3?", "2027-01-01 15:00-16:00"),
        ("friday between 14:00 and 16:00", "2027-01-01 14:00-16:00"),
        ("2027-01-05T15:00:00", "2027-01-05 15:00-16:00"),
        ("my dentist", "none"),
        ("", "none"),
    ] {
        assert_eq!(say(text), want, "{text}");
    }
}

#[test]
fn where_something_goes() {
    now();
    let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
    let mut e = event::blank(When::here(at("2027-01-05 15:00")));
    e.end = Some(When::here(at("2027-01-05 16:30")));
    let say = |text: &str| moved(text, &e, now(), 60).map(|n| format!("{} – {}", n.start.unwrap().naive().format("%m-%d %H:%M"), n.end.unwrap().naive().format("%m-%d %H:%M"))).unwrap_or("none".into());
    for (text, want) in [
        ("friday", "01-08 15:00 – 01-08 16:30"),
        ("to friday", "01-08 15:00 – 01-08 16:30"),
        ("to monday at 9", "01-04 09:00 – 01-04 10:30"),
        ("to next friday", "01-08 15:00 – 01-08 16:30"),
        ("to 4pm", "01-05 16:00 – 01-05 17:30"),
        ("to 4", "01-05 16:00 – 01-05 17:30"),
        ("17:00", "01-05 17:00 – 01-05 18:30"),
        ("2027-01-06T10:00:00", "01-06 10:00 – 01-06 11:30"),
        ("friday at 9:00", "01-08 09:00 – 01-08 10:30"),
        ("wednesday 10:00-10:30", "01-06 10:00 – 01-06 10:30"),
        ("tomorrow morning", "01-01 09:00 – 01-01 10:30"),
        ("an hour later", "01-05 16:00 – 01-05 17:30"),
        ("half an hour longer", "01-05 15:00 – 01-05 17:00"),
        ("an hour shorter", "01-05 15:00 – 01-05 15:30"),
        ("half an hour earlier", "01-05 14:30 – 01-05 16:00"),
        ("30 minutes later", "01-05 15:30 – 01-05 17:00"),
        ("a week later", "01-12 15:00 – 01-12 16:30"),
        ("a day earlier", "01-04 15:00 – 01-04 16:30"),
        ("until 17:00", "01-05 15:00 – 01-05 17:00"),
        ("until 5", "01-05 15:00 – 01-05 17:00"),
        ("for two hours", "01-05 15:00 – 01-05 17:00"),
        ("to next week", "01-12 15:00 – 01-12 16:30"),
        ("next month", "02-05 15:00 – 02-05 16:30"),
        ("tuesday next week at 11:00", "01-05 11:00 – 01-05 12:30"),
        ("somewhere else", "none"),
    ] {
        assert_eq!(say(text), want, "{text}");
    }
    // a whole day gets an hour, and keeps being one without
    let mut e = event::blank(When::Day(NaiveDate::from_ymd_opt(2027, 1, 5).unwrap()));
    e.end = Some(When::Day(NaiveDate::from_ymd_opt(2027, 1, 7).unwrap()));
    let n = moved("friday 8 january", &e, now(), 60).unwrap();
    assert_eq!((n.start.unwrap().naive(), n.end.unwrap().naive()), (at("2027-01-08 00:00"), at("2027-01-10 00:00")));
    let n = moved("at 14:00", &e, now(), 60).unwrap();
    assert_eq!((n.start.unwrap().naive(), n.end.unwrap().naive()), (at("2027-01-05 14:00"), at("2027-01-05 15:00")));
}

#[test]
fn a_computers_time_is_read() {
    assert_eq!(tidy("2027-01-05T15:00:00Z"), "2027-01-05 15:00");
    assert_eq!(tidy("2027-01-05 15:00:00 to 2027-01-05 16:00:00"), "2027-01-05 15:00 to 16:00");
    assert_eq!(tidy("Tuesday."), "Tuesday");
}

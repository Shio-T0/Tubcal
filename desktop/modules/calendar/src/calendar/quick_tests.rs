use super::*;

/// A Thursday, ten past ten in the morning.
fn now() -> NaiveDateTime {
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
    NaiveDate::from_ymd_opt(2026, 12, 31).unwrap().and_hms_opt(10, 10, 0).unwrap()
}

/// title | start – end | rule | place
fn say(text: &str) -> String {
    let q = read(text, now(), 60);
    let e = &q.event;
    let w = |w: &When| if w.is_day() { w.naive().format("%Y-%m-%d").to_string() } else { w.naive().format("%Y-%m-%d %H:%M").to_string() };
    let mut out = e.title.clone();
    if let Some(s) = &e.start {
        out += &format!(" | {}", w(s));
        if let Some(t) = &e.end {
            let same = !t.is_day() && t.naive().date() == s.naive().date();
            let one = s.is_day() && (t.naive() - s.naive()).num_days() == 1;
            if !one {
                out += &format!(" – {}", if same { t.naive().format("%H:%M").to_string() } else { w(t) });
            }
        }
    }
    if let Some(r) = &e.rule {
        out += &format!(" | {}", r.text());
    }
    if !e.place.is_empty() {
        out += &format!(" | @{}", e.place);
    }
    if e.task { format!("[] {out}") } else { out }
}

#[test]
fn days_and_hours() {
    for (typed, meant) in [
        ("dentist tuesday 3pm", "Dentist | 2027-01-05 15:00 – 16:00"),
        ("Dentist on Tuesday at 3", "Dentist | 2027-01-05 15:00 – 16:00"),
        ("lunch with Ana tomorrow 12:30-14:00 at Zé's", "Lunch with Ana | 2027-01-01 12:30 – 14:00 | @Zé's"),
        ("gym 7am", "Gym | 2027-01-01 07:00 – 08:00"),
        ("call mum in 2 hours", "Call mum | 2026-12-31 12:10 – 13:10"),
        ("call mum in 45min", "Call mum | 2026-12-31 10:55 – 11:55"),
        ("dinner tonight", "Dinner | 2026-12-31 20:00 – 21:00"),
        ("dinner tonight at 8", "Dinner | 2026-12-31 20:00 – 21:00"),
        ("breakfast tomorrow at 8", "Breakfast | 2027-01-01 08:00 – 09:00"),
        ("run tomorrow morning", "Run | 2027-01-01 09:00 – 10:00"),
        ("morning walk saturday", "Morning walk | 2027-01-02"),
        ("concert friday 9 in the evening", "Concert 9 | 2027-01-01 19:00 – 20:00"),
        ("concert friday at 9 in the evening", "Concert | 2027-01-01 21:00 – 22:00"),
        ("meeting 9 to 5", "Meeting | 2027-01-01 09:00 – 17:00"),
        ("meeting monday from 3 to 4:30pm", "Meeting | 2027-01-04 15:00 – 16:30"),
        ("shift sat 22:00-06:00", "Shift | 2027-01-02 22:00 – 2027-01-03 06:00"),
        ("film half past 8 tonight", "Film | 2026-12-31 20:30 – 21:30"),
        ("review friday 14h30 for 45 min", "Review | 2027-01-01 14:30 – 15:15"),
        ("review friday 2 pm for an hour and a half", "Review | 2027-01-01 14:00 – 15:30"),
        ("workshop 15 january 9:00 for 3 hours", "Workshop | 2027-01-15 09:00 – 12:00"),
        ("noon swim", "Swim | 2026-12-31 12:00 – 13:00"),
        ("3 people for tea sunday", "3 people for tea | 2027-01-03"),
        ("next friday review", "Review | 2027-01-08"),
        ("friday week review", "Review | 2027-01-08"),
        ("next week tuesday review 10:00", "Review | 2027-01-05 10:00 – 11:00"),
        ("review tuesday next week 10:00", "Review | 2027-01-05 10:00 – 11:00"),
        ("dinner this evening", "Dinner | 2026-12-31 19:00 – 20:00"),
    ] {
        assert_eq!(say(typed), meant, "{typed}");
    }
}

#[test]
fn dates() {
    for (typed, meant) in [
        ("Trip fri to sun", "Trip | 2027-01-01 – 2027-01-04"),
        ("Trip fri-sun", "Trip | 2027-01-01 – 2027-01-04"),
        ("Kyoto 3-12 april", "Kyoto | 2027-04-03 – 2027-04-13"),
        ("Kyoto April 3-12", "Kyoto | 2027-04-03 – 2027-04-13"),
        ("Kyoto from 28 march to 3 april", "Kyoto | 2027-03-28 – 2027-04-04"),
        ("Fair 5/2", "Fair | 2027-02-05"),
        ("Fair 13/2/28", "Fair | 2028-02-13"),
        ("Fair 2027-06-01 18:00", "Fair | 2027-06-01 18:00 – 19:00"),
        ("Fair 1.6.2027", "Fair | 2027-06-01"),
        ("Rent on the 1st", "Rent | 2027-01-01"),
        ("Visit march 3rd 2028", "Visit | 2028-03-03"),
        ("Visit friday 5 march", "Visit | 2027-03-05"),
        ("holiday next week for 5 days", "Holiday | 2027-01-04 – 2027-01-09"),
        ("party this weekend", "Party | 2027-01-02 – 2027-01-04"),
        ("iPhone repair friday", "iPhone repair | 2027-01-01"),
        ("stand-up", "Stand-up | 2026-12-31"),
        ("may day", "May day | 2026-12-31"),
        ("Version 2.0 release friday", "Version 2.0 release | 2027-01-01"),
        ("Christmas 25 december", "Christmas | 2026-12-25"),
    ] {
        assert_eq!(say(typed), meant, "{typed}");
    }
}

#[test]
fn again_and_again() {
    for (typed, meant) in [
        ("choir every monday 19:30-21:00", "Choir | 2027-01-04 19:30 – 21:00 | FREQ=WEEKLY;BYDAY=MO"),
        ("standup every weekday 9:15", "Standup | 2027-01-01 09:15 – 10:15 | FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
        ("yoga every tue and thu at 18:00 until june", "Yoga | 2026-12-31 18:00 – 19:00 | FREQ=WEEKLY;BYDAY=TU,TH;UNTIL=20270630T235959"),
        ("bins every other friday", "Bins | 2027-01-01 | FREQ=WEEKLY;INTERVAL=2;BYDAY=FR"),
        ("rent every month on the 5th", "Rent | 2027-01-05 | FREQ=MONTHLY;BYMONTHDAY=5"),
        ("review every last friday of the month 15:00", "Review | 2027-01-29 15:00 – 16:00 | FREQ=MONTHLY;BYDAY=-1FR"),
        ("Ana's birthday every 3 march", "Ana's birthday | 2027-03-03 | FREQ=YEARLY"),
        ("pills daily 8am for 10 days", "Pills | 2027-01-01 08:00 – 09:00 | FREQ=DAILY;UNTIL=20270109T235959"),
        ("course every 2 weeks on wed 10 times", "Course | 2027-01-06 | FREQ=WEEKLY;INTERVAL=2;BYDAY=WE;COUNT=10"),
        ("mondays at 9 planning", "Planning | 2027-01-04 09:00 – 10:00 | FREQ=WEEKLY;BYDAY=MO"),
    ] {
        assert_eq!(say(typed), meant, "{typed}");
    }
}

#[test]
fn the_rest_of_a_line() {
    let q = read("Plan with ana@tubcal.test friday 15:00 #work remind me 30 minutes before at Room 4", now(), 30);
    assert_eq!((q.calendar.as_str(), q.event.alarms.as_slice(), q.event.guests[0].email.as_str()), ("work", &[30i64][..], "ana@tubcal.test"));
    assert_eq!((q.event.title.as_str(), q.event.place.as_str(), q.event.length()), ("Plan", "Room 4", 1800));
    assert_eq!(say("todo buy milk"), "[] Buy milk");
    assert_eq!(say("todo look at the oven in 20 minutes"), "[] Look at the oven | 2026-12-31 10:30");
    assert_eq!(say("tea friday 4 o’clock"), "Tea | 2027-01-01 16:00 – 17:00");
    assert_eq!(say("todo pay rent on the 1st"), "[] Pay rent | 2027-01-01");
    assert_eq!(say("send the form by friday"), "[] Send the form | 2027-01-01");
    assert_eq!(say("task: call the bank monday 10:00"), "[] Call the bank | 2027-01-04 10:00");
    let q = read("call friday 9am Tokyo time", now(), 60);
    assert_eq!((q.event.title.as_str(), q.event.start.unwrap().local().format("%d %H:%M").to_string().as_str()), ("Call", "01 00:00"));
    assert!(!read("plain words", now(), 60).dated && read("", now(), 60).event.title.is_empty());
}

#[test]
fn nothing_typed_breaks_it() {
    let bits = ["every", "at", "3", "-", "friday", "to", "for", "in", "the", "31st", "february", "until", "99", "5pm", "#", "@", "half", "past", "next", "week", "remind", "me", "0", "a", "day", "é", "🌸", "24:00", "1h", "of", "month", "last", "times"];
    let mut n = 7u64;
    for _ in 0..40_000 {
        let line: Vec<&str> = (0..7)
            .map(|_| {
                n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                bits[(n >> 33) as usize % bits.len()]
            })
            .collect();
        read(&line.join(" "), now(), 60);
    }
}

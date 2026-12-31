use super::*;
use crate::calendar::event::{Event, Reach, blank};
use crate::calendar::rule::{Freq, Rule};
use crate::calendar::time::{self, When};
use chrono::NaiveDateTime;

/// Two devices, with nothing in either.
fn two() -> (tempfile::TempDir, Connection, Connection) {
    let d = tempfile::tempdir().unwrap();
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
    time::TEST_NOW.with(|n| n.set(Some(1_798_700_000)));
    let open = |name: &str| {
        store::TEST_DIR.with(|t| *t.borrow_mut() = Some(d.path().join(name)));
        store::open().unwrap()
    };
    let (a, b) = (open("computer"), open("phone"));
    (d, a, b)
}

fn event(title: &str, at: &str) -> Event {
    let mut e = blank(When::here(NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").unwrap()));
    e.title = title.into();
    e
}

fn over(from: &Connection, to: &Connection) {
    SHARES.iter().for_each(|k| take(to, k, &shares(from, k).unwrap()).unwrap());
}

fn titles(c: &Connection) -> Vec<String> {
    let mut v: Vec<String> = store::calendars(c).iter().flat_map(|k| store::all_in(c, k.id).into_iter().map(|i| format!("{}: {}", k.name, i.events[0].title))).collect();
    v.sort();
    v
}

#[test]
fn whats_only_here_is_there_too() {
    let (_d, a, b) = two();
    let k = deeds::home(&a, 0, false);
    let mut tea = event("Tea, cake; and\nmore", "2026-12-31 16:00");
    (tea.rule, tea.place) = (Some(Rule::new(Freq::Daily)), "Kissa".into());
    let made = deeds::add(&a, k, &tea);
    // one day of it is another
    let day = format!("{}|20270102T160000Z", deeds::split(&made.key).unwrap().0);
    let mut late = deeds::find(&a, &day).unwrap().event();
    late.title = "Late tea".into();
    deeds::change(&a, &day, &late, Reach::This, None).unwrap();
    deeds::add(&a, k, &Event { task: true, ..event("Call", "2027-01-02 10:00") });
    over(&a, &b);
    for kind in SHARES {
        assert_eq!(shares(&a, kind).unwrap(), shares(&b, kind).unwrap());
    }
    assert_eq!(shares(&b, "calendar.items").unwrap().len(), 2);

    // a change over there comes back the same
    let there = store::by_uid(&b, &store::kept(&a, deeds::split(&made.key).unwrap().0).unwrap().uid);
    let key = format!("{}|20270103T160000Z", there[0].id);
    deeds::remove(&b, &key, Reach::This).unwrap();
    over(&b, &a);
    assert_eq!(shares(&a, "calendar.items").unwrap(), shares(&b, "calendar.items").unwrap());
    assert!(deeds::find(&a, &format!("{}|20270103T160000Z", deeds::split(&made.key).unwrap().0)).is_none());
}

#[test]
fn both_begin_with_the_same_calendar() {
    let (_d, a, b) = two();
    deeds::add(&a, deeds::home(&a, 0, false), &event("Dentist", "2027-01-04 09:00"));
    deeds::add(&b, deeds::home(&b, 0, false), &event("Swim", "2027-01-05 09:00"));
    let more = store::put_calendar(&b, &Cal { name: "Garden".into(), ..deeds::blank_calendar(&b) });
    deeds::add(&b, more, &event("Prune", "2027-01-06 09:00"));
    over(&a, &b);
    over(&b, &a);
    let all = ["Garden: Prune", "Personal: Dentist", "Personal: Swim"];
    assert_eq!((titles(&a), titles(&b)), (all.map(String::from).to_vec(), all.map(String::from).to_vec()));

    // it's deleted here: there too, with what's in it
    let gone = Records::from_iter([(store::calendar(&b, more).unwrap().remote, Value::Null)]);
    take(&a, "calendar.calendars", &gone).unwrap();
    assert_eq!(titles(&a).len(), 2);
}

#[test]
fn nothing_of_a_server_or_a_subscription() {
    let (_d, a, _) = two();
    let k = |k: Cal| store::put_calendar(&a, &k);
    let theirs = k(Cal { name: "Work".into(), account: "x".into(), remote: "/work/".into(), events: true, ..Default::default() });
    let feed = k(Cal { name: "Club".into(), url: "https://club.example/secret.ics".into(), ..Default::default() });
    for c in [theirs, feed] {
        deeds::add(&a, c, &event("Meeting", "2027-01-04 09:00"));
    }
    assert!(SHARES.iter().all(|k| shares(&a, k).unwrap().is_empty()));
    // nor can a record change one
    let before = titles(&a);
    take(&a, "calendar.calendars", &Records::from_iter([("/work/".into(), Value::Null)])).unwrap();
    assert_eq!(titles(&a), before);
}

#[test]
fn what_makes_no_sense_is_passed_over() {
    let (_d, a, _) = two();
    let k = deeds::home(&a, 0, false);
    deeds::add(&a, k, &event("Tea", "2027-01-04 09:00"));
    let (name, v) = shares(&a, "calendar.items").unwrap().into_iter().next().unwrap();
    let wrong = [
        ("personal".to_string(), v.clone()),
        ("personal|event|another".into(), v.clone()),
        (name.replace("event", "task"), v.clone()),
        (name.replace("personal", "nowhere"), v),
        (name.clone(), json!({ "text": "BEGIN:VCALENDAR" })),
        (name, json!(3)),
    ];
    wrong.into_iter().for_each(|w| take(&a, "calendar.items", &Records::from_iter([w])).unwrap());
    assert_eq!(titles(&a), ["Personal: Tea"]);
    take(&a, "calendar.calendars", &Records::from_iter([("personal".into(), json!({ "name": "Mine", "tint": 900, "bells": [[5, 9_999_999], []] })), ("x".into(), json!({ "name": " " }))])).unwrap();
    let all = store::calendars(&a);
    assert_eq!((all.len(), all[0].name.as_str(), all[0].tint, all[0].bells.clone()), (1, "Mine", tint::COUNT, Some([vec![5], vec![]])));
}

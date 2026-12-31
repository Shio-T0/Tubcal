use super::super::event::{Item, blank};
use super::*;

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

fn start() {
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Madrid)));
    time::TEST_NOW.with(|n| n.set(Some(time::day_start(d(3, 4)) + 10 * 3600)));
}

fn slot(title: &str, a: NaiveDateTime, b: NaiveDateTime, whole: bool) -> Slot {
    let mut e = blank(if whole { When::Day(a.date()) } else { When::here(a) });
    e.title = title.into();
    e.end = Some(if whole { When::Day(b.date()) } else { When::here(b) });
    let h = Here { id: title.bytes().map(i64::from).sum(), cal: 1, error: false, item: std::rc::Rc::new(Item::make(&e)) };
    slots_of(&h, &[], &[], time::day_start(a.date()) - 86_400 * 40, time::day_start(b.date()) + 86_400 * 40).remove(0)
}

fn at(day: NaiveDate, h: u32, m: u32) -> NaiveDateTime {
    day.and_hms_opt(h, m, 0).unwrap()
}

#[test]
fn things_at_once_stand_side_by_side() {
    // one long, two short beside it, and one after them all
    let v = beside(&[(9.0, 12.0), (9.0, 10.0), (10.0, 11.0), (13.0, 14.0)], 0.4);
    assert_eq!(v, [(0.0, 0.5), (0.5, 0.5), (0.5, 0.5), (0.0, 1.0)]);
    // three at once; the later one takes the room of those that are over
    let v = beside(&[(9.0, 10.0), (9.0, 12.0), (9.5, 10.0), (11.0, 12.0)], 0.4);
    let third = 1.0 / 3.0;
    assert_eq!(v[1], (0.0, third));
    assert_eq!(v[0], (third, third));
    assert_eq!(v[2], (2.0 * third, third));
    assert_eq!(v[3], (third, 2.0 * third));
    // two that only touch don't share
    assert_eq!(beside(&[(9.0, 10.0), (10.0, 11.0)], 0.4), [(0.0, 1.0), (0.0, 1.0)]);
    // drawn longer than they are, they do
    assert_eq!(beside(&[(9.0, 9.1), (9.2, 9.4)], 0.5)[1], (0.5, 0.5));
    assert!(beside(&[], 0.4).is_empty());
}

#[test]
fn a_narrow_one_goes_on_under_its_neighbour() {
    start();
    let day = d(3, 3);
    let mut s = vec![slot("Review", at(day, 10, 0), at(day, 11, 0), false), slot("Budget", at(day, 10, 0), at(day, 10, 30), false), slot("Talk", at(day, 12, 0), at(day, 14, 0), false), slot("Lunch", at(day, 13, 0), at(day, 14, 0), false)];
    let p = hours(&s, day, 1, 0.4);
    let of = |p: &[Piece], n: usize| p.iter().find(|q| q.slot == n).map(|q| (q.x, q.w, q.clear)).unwrap();
    // begun together, the name keeps to its half; an hour later it has the whole width
    assert_eq!((of(&p, 0), of(&p, 1)), ((0.0, 0.8, 0.5), (0.5, 0.5, 0.5)));
    assert_eq!((of(&p, 2), of(&p, 3)), ((0.0, 0.8, 0.8), (0.5, 0.5, 0.5)));
    // called off, it takes no room
    s[0].state = State::Off;
    let p = hours(&s, day, 1, 0.4);
    assert_eq!((p[0].slot, of(&p, 0), of(&p, 1)), (0, (0.0, 1.0, 1.0), (0.0, 1.0, 1.0)));
}

#[test]
fn a_night_is_cut_at_midnight() {
    start();
    let s = [slot("Shift", at(d(3, 3), 22, 0), at(d(3, 4), 6, 0), false), slot("Trip", at(d(3, 3), 9, 0), at(d(3, 5), 9, 0), false)];
    let p = hours(&s, d(3, 2), 7, 0.4);
    assert_eq!(p.len(), 2, "what's longer than a day is a bar: {p:?}");
    assert_eq!((p[0].day, p[0].from, p[0].long, p[0].goes_on), (1, 22.0, 2.0, true));
    assert_eq!((p[1].day, p[1].from, p[1].long, p[1].begun), (2, 0.0, 6.0, true));
    // until midnight is only that day
    let s = [slot("Party", at(d(3, 3), 20, 0), at(d(3, 4), 0, 0), false)];
    let p = hours(&s, d(3, 2), 7, 0.4);
    assert_eq!((p.len(), p[0].long, p[0].goes_on), (1, 4.0, false));
    // five minutes before midnight is still seen
    let s = [slot("Call", at(d(3, 3), 23, 55), at(d(3, 3), 23, 58), false)];
    let p = hours(&s, d(3, 2), 7, 0.5);
    assert_eq!((p[0].from, p[0].long), (23.5, 0.5));
}

#[test]
fn bars_hold_their_line() {
    start();
    let s = [
        slot("Fair", at(d(3, 4), 0, 0), at(d(3, 5), 0, 0), true),
        slot("Trip", at(d(2, 27), 0, 0), at(d(3, 5), 0, 0), true),
        slot("Rest", at(d(3, 5), 0, 0), at(d(3, 12), 0, 0), true),
    ];
    let b = bars(&s, d(3, 2), 7, Slot::band);
    let of = |n: usize| b.iter().find(|b| b.slot == n).unwrap();
    assert_eq!((of(1).line, of(1).from, of(1).days, of(1).begun), (0, 0, 3, true));
    assert_eq!((of(0).line, of(0).from, of(0).days), (1, 2, 1));
    assert_eq!((of(2).line, of(2).from, of(2).days, of(2).goes_on), (0, 3, 4, true));
}

#[test]
fn a_crowded_day_says_how_many_more() {
    start();
    let mut s: Vec<Slot> = (0..5).map(|n| slot(&format!("At {n}"), at(d(3, 3), 9 + n, 0), at(d(3, 3), 10 + n, 0), false)).collect();
    s.push(slot("Trip", at(d(3, 2), 0, 0), at(d(3, 5), 0, 0), true));
    sort(&mut s);
    let (v, more) = week(&s, d(3, 2), 7, 4);
    // Tuesday has six: the bar, two lines and "3 more"
    assert_eq!(more, [0, 3, 0, 0, 0, 0, 0]);
    assert_eq!(v.iter().filter(|b| b.from <= 1 && b.from + b.days > 1).count(), 3);
    // exactly as many as there's room for needs no "more"
    let (v, more) = week(&s, d(3, 2), 7, 6);
    assert_eq!((v.len(), more), (6, vec![0; 7]));
    let (v, more) = week(&s, d(3, 2), 7, 1);
    assert_eq!((v.len(), more), (0, vec![1, 6, 1, 0, 0, 0, 0]));
    let (_, more) = week(&s, d(3, 2), 7, 0);
    assert_eq!(more[1], 6);
}

#[test]
fn the_weeks_of_a_month() {
    assert_eq!(month_weeks(d(3, 18), 0), (d(2, 23), 6));
    assert_eq!(month_weeks(d(3, 18), 6), (d(3, 1), 5));
    assert_eq!(month_weeks(NaiveDate::from_ymd_opt(2027, 2, 9).unwrap(), 0), (NaiveDate::from_ymd_opt(2027, 2, 1).unwrap(), 4));
    assert_eq!(week_number(d(12, 28), 0), 53);
    assert_eq!(week_number(d(3, 1), 6), 10);
}

#[test]
fn free_time_between_things() {
    start();
    let day = d(3, 5);
    let mut s = vec![slot("A", at(day, 10, 0), at(day, 11, 0), false), slot("B", at(day, 10, 30), at(day, 12, 0), false), slot("C", at(day, 12, 15), at(day, 13, 0), false)];
    let now = time::local(time::now());
    let say = |v: Vec<(NaiveDateTime, NaiveDateTime)>| v.iter().map(|(a, b)| hours_words(a.time(), b.time(), false)).collect::<Vec<_>>();
    assert_eq!(say(free(&s, day, 9, 18, 30, now)), ["9:00 – 10:00", "13:00 – 18:00"]);
    s[2].free = true;
    assert_eq!(say(free(&s, day, 9, 18, 30, now)), ["9:00 – 10:00", "12:00 – 18:00"]);
    // today, on from now
    assert_eq!(say(free(&[], d(3, 4), 9, 18, 30, at(d(3, 4), 10, 7))), ["10:15 – 18:00"]);
    assert!(free(&[], d(3, 4), 9, 18, 30, at(d(3, 4), 19, 0)).is_empty());
    assert!(free(&[slot("All", at(day, 8, 0), at(day, 20, 0), false)], day, 9, 18, 30, now).is_empty());
}

#[test]
fn when_it_is_in_words() {
    start();
    let w = |a, b, whole| when_words(a, b, whole, false, true);
    assert_eq!(w(at(d(3, 4), 15, 0), at(d(3, 4), 16, 30), false), "Today, 15:00 – 16:30");
    assert_eq!(w(at(d(3, 5), 9, 0), at(d(3, 5), 9, 0), false), "Tomorrow, 9:00");
    assert_eq!(w(at(d(3, 10), 0, 0), at(d(3, 11), 0, 0), true), "Tuesday 10 March");
    assert_eq!(w(at(d(4, 3), 0, 0), at(d(4, 6), 0, 0), true), "Fri 3 – Sun 5 April");
    assert_eq!(w(at(d(3, 30), 0, 0), at(d(4, 3), 0, 0), true), "Mon 30 March – Thu 2 April");
    assert_eq!(w(at(d(3, 6), 22, 0), at(d(3, 7), 6, 0), false), "Fri 6 Mar, 22:00 – Sat 7 Mar, 6:00");
    assert_eq!(hours_words(at(d(3, 6), 9, 0).time(), at(d(3, 6), 10, 30).time(), true), "9 – 10:30 am");
    assert_eq!(hours_words(at(d(3, 6), 11, 0).time(), at(d(3, 6), 13, 0).time(), true), "11 am – 1 pm");
}

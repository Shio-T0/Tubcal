use super::*;
use chrono::NaiveDate;

fn lisbon() {
    time::TEST_HERE.with(|h| h.set(Some(Tz::Europe__Lisbon)));
}

fn t(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

fn d(s: &str) -> When {
    When::Day(NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap())
}

fn at(s: &str) -> When {
    When::At(t(s), Zone::Named(Tz::Europe__Lisbon))
}

fn span(a: &str, b: &str) -> (i64, i64) {
    (time::moment(t(a), Tz::Europe__Lisbon), time::moment(t(b), Tz::Europe__Lisbon))
}

fn item(body: &str) -> Item {
    lisbon();
    let v = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}\r\nEND:VCALENDAR\r\n", body.trim().replace('\n', "\r\n"));
    Item::read_all(&v).remove(0)
}

const WEEKLY: &str = "BEGIN:VEVENT\nUID:w\nDTSTART;TZID=Europe/Lisbon:20261005T090000\nDTEND;TZID=Europe/Lisbon:20261005T100000\nRRULE:FREQ=WEEKLY;BYDAY=MO\nSUMMARY:Choir\nX-KEEP:me\nEND:VEVENT";

fn starts(it: &Item, a: &str, b: &str) -> Vec<String> {
    let (a, b) = span(a, b);
    it.occs(a, b).iter().map(|o| format!("{} {}", o.start.local().format("%m-%d %H:%M"), it.events[o.which].title)).collect()
}

fn day(it: &Item, s: &str) -> Occ {
    let (a, b) = span(&format!("{s} 00:00"), &format!("{s} 23:59"));
    it.occs(a, b).remove(0)
}

#[test]
fn a_weekly_event_keeps_its_hour_when_the_clocks_change() {
    let it = item(WEEKLY);
    assert_eq!(starts(&it, "2026-10-19 00:00", "2026-11-03 00:00"), ["10-19 09:00 Choir", "10-26 09:00 Choir", "11-02 09:00 Choir"]);
    let far = span("2036-10-05 00:00", "2036-10-08 00:00");
    assert_eq!(it.occs(far.0, far.1).len(), 1);
    assert_eq!(it.span().1, i64::MAX);
}

#[test]
fn exceptions_and_days_left_out() {
    let it = item(&format!(
        "{}\nBEGIN:VEVENT\nUID:w\nRECURRENCE-ID;TZID=Europe/Lisbon:20261012T090000\nDTSTART;TZID=Europe/Lisbon:20261013T110000\nDTEND;TZID=Europe/Lisbon:20261013T120000\nSUMMARY:Choir, moved\nEND:VEVENT",
        WEEKLY.replace("SUMMARY", "EXDATE;TZID=Europe/Lisbon:20261019T090000\nSUMMARY")
    ));
    assert_eq!(starts(&it, "2026-10-05 00:00", "2026-10-27 00:00"), ["10-05 09:00 Choir", "10-13 11:00 Choir, moved", "10-26 09:00 Choir"]);
    // found again by its key, wherever it was moved to
    let o = day(&it, "2026-10-13");
    assert_eq!(it.occ(&o.key()).unwrap(), o);
    assert_eq!(o.key(), "20261012T080000Z");
}

#[test]
fn one_day_is_changed() {
    let it = item(WEEKLY);
    let o = day(&it, "2026-10-12");
    let mut e = it.as_shown(&o);
    e.title = "Choir, outside".into();
    e.start = Some(at("2026-10-12 18:00"));
    e.end = Some(at("2026-10-12 19:30"));
    let (new, rest) = it.change(&o, &e, Reach::This);
    assert!(rest.is_none());
    assert_eq!(starts(&new, "2026-10-05 00:00", "2026-10-20 00:00"), ["10-05 09:00 Choir", "10-12 18:00 Choir, outside", "10-19 09:00 Choir"]);
    // what Tubcal doesn't know came along, and it reads the same from its text
    assert_eq!(new.comp(1).text("X-KEEP"), "me");
    assert_eq!(Item::read(&new.text()).unwrap().events, new.events);
    // and changed again, it's still one exception
    let o = day(&new, "2026-10-12");
    let mut e = new.as_shown(&o);
    e.title = "Choir, inside".into();
    assert_eq!(new.change(&o, &e, Reach::This).0.events.len(), 2);
    // taken out, it leaves no trace of the exception
    let less = new.without(&o, Reach::This).unwrap();
    assert_eq!(starts(&less, "2026-10-05 00:00", "2026-10-20 00:00"), ["10-05 09:00 Choir", "10-19 09:00 Choir"]);
    assert_eq!(less.events.len(), 1);
}

#[test]
fn all_of_them_move_and_the_exceptions_with_them() {
    let it = item(WEEKLY);
    let o = day(&it, "2026-10-12");
    let mut e = it.as_shown(&o);
    e.place = "The hall".into();
    let it = it.change(&o, &e, Reach::This).0;
    let it = it.without(&day(&it, "2026-10-19"), Reach::This).unwrap();
    // the one on the 26th goes to Tuesday at ten: so do all
    let o = day(&it, "2026-10-26");
    let mut e = it.as_shown(&o);
    e.start = Some(at("2026-10-27 10:00"));
    e.end = Some(at("2026-10-27 11:00"));
    let (new, _) = it.change(&o, &e, Reach::All);
    assert_eq!(starts(&new, "2026-10-05 00:00", "2026-11-04 00:00"), ["10-06 10:00 Choir", "10-13 10:00 Choir", "10-27 10:00 Choir", "11-03 10:00 Choir"]);
    assert_eq!(new.events[1].place, "The hall");
    assert_eq!(new.events[0].rule.as_ref().unwrap().text(), "FREQ=WEEKLY;BYDAY=TU");
}

#[test]
fn this_and_the_following() {
    let it = item(&WEEKLY.replace("BYDAY=MO", "BYDAY=MO;COUNT=6"));
    let o = day(&it, "2026-10-19");
    let mut e = it.as_shown(&o);
    e.title = "Orchestra".into();
    e.start = Some(at("2026-10-19 20:00"));
    e.end = Some(at("2026-10-19 21:00"));
    let (a, b) = it.change(&o, &e, Reach::Following);
    let b = b.unwrap();
    assert_eq!(starts(&a, "2026-10-01 00:00", "2027-01-01 00:00"), ["10-05 09:00 Choir", "10-12 09:00 Choir"]);
    assert_eq!(starts(&b, "2026-10-01 00:00", "2027-01-01 00:00"), ["10-19 20:00 Orchestra", "10-26 20:00 Orchestra", "11-02 20:00 Orchestra", "11-09 20:00 Orchestra"]);
    assert_ne!(a.uid(), b.uid());
    // from the first on is the whole of it
    let o = day(&it, "2026-10-05");
    assert!(it.change(&o, &it.as_shown(&o), Reach::Following).1.is_none());
    // and taken out from a day on
    let less = it.without(&day(&it, "2026-10-19"), Reach::Following).unwrap();
    assert_eq!(starts(&less, "2026-10-01 00:00", "2027-01-01 00:00").len(), 2);
    assert!(it.without(&o, Reach::Following).is_none());
}

#[test]
fn it_stops_coming_back() {
    let it = item(WEEKLY);
    let o = day(&it, "2026-10-19");
    let mut e = it.as_shown(&o);
    e.rule = None;
    let new = it.change(&o, &e, Reach::All).0;
    assert_eq!(starts(&new, "2026-10-01 00:00", "2027-01-01 00:00"), ["10-19 09:00 Choir"]);
    // and something single begins to
    let mut e = new.as_shown(&day(&new, "2026-10-19"));
    e.rule = Rule::parse("FREQ=DAILY;COUNT=3");
    let new = new.change(&day(&new, "2026-10-19"), &e, Reach::All).0;
    assert_eq!(starts(&new, "2026-10-01 00:00", "2027-01-01 00:00").len(), 3);
}

#[test]
fn an_end_goes_out_in_utc_and_comes_back_on_the_clock() {
    let it = item(&WEEKLY.replace("BYDAY=MO", "BYDAY=MO;UNTIL=20261026T090000Z"));
    // the 26th is after the change: nine there is nine in UTC, so it's still in
    assert_eq!(starts(&it, "2026-10-19 00:00", "2027-01-01 00:00"), ["10-19 09:00 Choir", "10-26 09:00 Choir"]);
    let mut e = it.events[0].clone();
    e.rule.as_mut().unwrap().until = Some(t("2026-10-19 09:00"));
    let o = it.occ("").unwrap();
    let new = it.change(&o, &e, Reach::All).0;
    assert!(new.text().contains("UNTIL=20261019T080000Z"), "{}", new.text());
}

#[test]
fn whole_days() {
    let it = item("BEGIN:VEVENT\nUID:h\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261227\nSUMMARY:Holidays\nEND:VEVENT");
    let (a, b) = span("2026-12-26 10:00", "2026-12-26 11:00");
    assert_eq!(it.occs(a, b).len(), 1);
    assert!(it.occs(span("2026-12-27 00:00", "2026-12-28 00:00").0, b + 86_400 * 2).is_empty());
    assert_eq!(it.events[0].length(), 3 * 86_400);
    // moved to an hour, it lasts one
    let o = it.occ("").unwrap();
    let mut e = it.as_shown(&o);
    e.start = Some(at("2026-12-25 12:00"));
    e.end = Some(ending(e.start.unwrap(), &it.events[0]));
    assert_eq!(e.length(), 3600);
    // no end is one day
    let one = item("BEGIN:VEVENT\nUID:h\nDTSTART;VALUE=DATE:20261224\nEND:VEVENT");
    assert_eq!(one.events[0].end, Some(d("2026-12-25")));
}

#[test]
fn a_day_moved_within_whole_days() {
    let it = item("BEGIN:VEVENT\nUID:b\nDTSTART;VALUE=DATE:20200314\nRRULE:FREQ=YEARLY\nSUMMARY:Birthday\nEND:VEVENT");
    let o = day(&it, "2026-03-14");
    let mut e = it.as_shown(&o);
    e.start = Some(d("2026-03-16"));
    e.end = Some(d("2026-03-17"));
    let new = it.change(&o, &e, Reach::All).0;
    assert_eq!(new.events[0].start, Some(d("2020-03-16")));
    assert_eq!(starts(&new, "2027-01-01 00:00", "2028-01-01 00:00"), ["03-16 00:00 Birthday"]);
}

#[test]
fn ends_that_are_not() {
    let it = item("BEGIN:VEVENT\nUID:x\nDTSTART:20261224T100000Z\nDTEND:20261224T090000Z\nEND:VEVENT");
    assert_eq!(it.events[0].length(), 0);
    let (a, b) = span("2026-12-24 00:00", "2026-12-25 00:00");
    assert_eq!(it.occs(a, b).len(), 1);
    let it = item("BEGIN:VEVENT\nUID:x\nDTSTART:20261224T100000Z\nDURATION:PT90M\nEND:VEVENT");
    assert_eq!(it.events[0].length(), 5400);
}

#[test]
fn tasks() {
    let it = item("BEGIN:VTODO\nUID:t\nSUMMARY:Water the plants\nDUE;VALUE=DATE:20261230\nDTSTART;VALUE=DATE:20261230\nRRULE:FREQ=DAILY;INTERVAL=2;COUNT=2\nEND:VTODO");
    time::TEST_NOW.with(|n| n.set(Some(span("2026-12-31 10:00", "2026-12-31 10:00").0)));
    // done once, it comes back; the last time it's done
    let next = it.ticked(true);
    assert_eq!(next.events[0].start, Some(d("2027-01-01")));
    assert_eq!(next.events[0].done, 0);
    let end = next.ticked(true);
    assert!(end.events[0].done > 0);
    assert!(end.text().contains("STATUS:COMPLETED") && end.text().contains("PERCENT-COMPLETE:100"));
    let back = end.ticked(false);
    assert_eq!(Item::read(&back.text()).unwrap().events[0].done, 0);
    // one with no day is a task still
    let any = item("BEGIN:VTODO\nUID:t\nSUMMARY:Someday\nEND:VTODO");
    assert!(any.events[0].start.is_none() && any.occs(0, i64::MAX / 2).is_empty());
}

#[test]
fn alarms() {
    let it = item("BEGIN:VEVENT\nUID:a\nDTSTART:20261224T100000Z\nDTEND:20261224T110000Z\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT1H\nEND:VALARM\nBEGIN:VALARM\nACTION:AUDIO\nTRIGGER;VALUE=DATE-TIME:20261223T100000Z\nEND:VALARM\nBEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT5M\nEND:VALARM\nEND:VEVENT");
    assert_eq!(it.events[0].alarms, [60, 1440]);
    let o = it.occ("").unwrap();
    let mut e = it.as_shown(&o);
    e.alarms = vec![10];
    let new = it.change(&o, &e, Reach::All).0;
    // the one that sends a mail is the server's business
    assert_eq!(new.comp(0).comps.len(), 2);
    assert_eq!(new.events[0].alarms, [10]);
    assert_eq!(Item::read(&new.text()).unwrap().events[0].alarms, [10]);
}

#[test]
fn guests_and_answers() {
    let it = item(&WEEKLY.replace(
        "SUMMARY",
        "ORGANIZER;CN=Ann:mailto:ann@tubcal.test\nATTENDEE;CN=Ann;PARTSTAT=ACCEPTED:mailto:ann@tubcal.test\nATTENDEE;CN=\"Me, too\";PARTSTAT=NEEDS-ACTION;RSVP=TRUE;X-P=1:MAILTO:me@tubcal.test\nSUMMARY",
    ));
    let me = vec!["ME@tubcal.test".to_string()];
    assert_eq!(it.events[0].guests[1].name, "Me, too");
    let all = it.answered(&me, Answer::Yes, None);
    assert_eq!(all.events[0].guests[1].answer, Answer::Yes);
    assert!(all.text().replace("\r\n ", "").contains("X-P=1;PARTSTAT=ACCEPTED:MAILTO:me@tubcal.test"), "{}", all.text());
    let one = all.answered(&me, Answer::No, Some(&day(&all, "2026-10-12")));
    assert_eq!(one.events[0].guests[1].answer, Answer::Yes);
    assert_eq!(one.events[1].guests[1].answer, Answer::No);
}

#[test]
fn calls_are_found() {
    let mut e = blank(at("2026-10-12 09:00"));
    e.notes = "Join: https://us02web.zoom.us/j/123456?pwd=abc.\nSee you".into();
    assert_eq!(e.call(None), "https://us02web.zoom.us/j/123456?pwd=abc");
    e.place = "https://meet.google.com/abc-defg-hij".into();
    assert_eq!(e.call(None), "https://meet.google.com/abc-defg-hij");
    // a page about zoom isn't one, nor is a host that only ends like one
    assert_eq!(Event { notes: "https://zoom.us/pricing https://evilzoom.us/j/1".into(), ..Default::default() }.call(None), "");
    assert_eq!(web_link("javascript:alert(1)"), "");
    assert_eq!(web_link("https://a:b@example.com"), "");
}

#[test]
fn notes_as_words() {
    assert_eq!(plain("a < b and c > d"), "a < b and c > d");
    assert_eq!(plain("Hello<br>there &amp; <b>here</b><ul><li>one</li><li>two</li></ul>"), "Hello\nthere & here\n• one\n• two");
    assert_eq!(plain("<a href=\"https://tubcal.test/x\">the plan</a><p>Next</p>"), "the plan (https://tubcal.test/x)\nNext");
    assert_eq!(plain("<p>x</p><script>alert(1)</script>y"), "x\ny");
    assert_eq!(plain("<br>&#0;&bogus;&"), "&#0;&bogus;&");
}

#[test]
fn a_whole_file_of_things() {
    lisbon();
    let v = "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:Odd Place\nEND:VTIMEZONE\nBEGIN:VEVENT\nDTSTART;TZID=Odd Place:20261224T100000\nSUMMARY:No uid\nEND:VEVENT\nBEGIN:VEVENT\nUID:2\nDTSTART:20261224T100000Z\nEND:VEVENT\nBEGIN:VJOURNAL\nUID:3\nEND:VJOURNAL\nBEGIN:VEVENT\nUID:4\nSUMMARY:no time\nEND:VEVENT\nEND:VCALENDAR\n";
    let all = Item::read_all(v);
    assert_eq!(all.len(), 2);
    assert!(all[0].uid().ends_with("@tubcal") && all[0].text().contains("TZID:Odd Place"));
    assert!(!all[1].text().contains("VTIMEZONE"));
    // the same file gives the same UID
    assert_eq!(Item::read_all(v)[0].uid(), all[0].uid());
}

#[test]
fn a_new_event_is_whole() {
    lisbon();
    let mut e = blank(at("2026-10-12 09:00"));
    (e.title, e.tint, e.alarms) = ("Tea; with, commas".into(), 3, vec![15]);
    e.rule = Rule::parse("FREQ=WEEKLY");
    let it = Item::make(&e);
    let back = Item::read(&it.text()).unwrap();
    assert_eq!(back.events[0], e);
    assert!(it.text().contains("BEGIN:VTIMEZONE") && it.text().contains("COLOR:tomato"));
}

#[test]
fn the_next_time() {
    let it = item(WEEKLY);
    let now = span("2026-12-29 10:00", "2026-12-29 10:00").0;
    assert_eq!(it.next(now).unwrap().start.local(), t("2027-01-04 09:00"));
    let yearly = item("BEGIN:VEVENT\nUID:b\nDTSTART;VALUE=DATE:20200228\nRRULE:FREQ=YEARLY;INTERVAL=4\nEND:VEVENT");
    assert_eq!(yearly.next(now).unwrap().start, d("2028-02-28"));
    let over = item(&WEEKLY.replace("BYDAY=MO", "BYDAY=MO;COUNT=3"));
    assert_eq!(over.next(now).unwrap().start.local(), t("2026-10-19 09:00"));
}

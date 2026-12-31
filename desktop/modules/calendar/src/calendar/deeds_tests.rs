use super::*;
use crate::calendar::event::{Guest, blank};
use crate::calendar::rule::{Freq, Rule};
use crate::calendar::store::Sync;
use chrono::NaiveDateTime;

fn setup() -> (tempfile::TempDir, Connection, i64, i64) {
    let d = tempfile::tempdir().unwrap();
    store::TEST_DIR.with(|t| *t.borrow_mut() = Some(d.path().join("calendar")));
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
    time::TEST_NOW.with(|n| n.set(Some(1_798_700_000)));
    let c = store::open().unwrap();
    let k = |name: &str| store::put_calendar(&c, &Cal { name: name.into(), events: true, tasks: true, shown: true, tint: 1, ..Default::default() });
    let (a, b) = (k("One"), k("Two"));
    (d, c, a, b)
}

fn t(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

fn event(title: &str, at: &str, rule: Option<Freq>) -> Event {
    let mut e = blank(When::here(t(at)));
    (e.title, e.rule) = (title.into(), rule.map(Rule::new));
    e
}

/// What's on in a calendar, over the first days of January.
fn on(c: &Connection, cal: i64) -> Vec<String> {
    let (a, b) = (time::moment(t("2026-12-31 00:00"), time::here()), time::moment(t("2027-01-06 00:00"), time::here()));
    let mut v: Vec<(i64, String)> = store::between(c, &[cal], a, b).iter().flat_map(|h| h.item.occs(a, b).into_iter().map(|o| (o.start.at(), format!("{} {}", o.start.local().format("%d %H"), h.item.events[o.which].title))).collect::<Vec<_>>()).collect();
    v.sort();
    v.into_iter().map(|x| x.1).collect()
}

#[test]
fn one_day_all_days_and_back() {
    let (_d, c, k, _) = setup();
    let made = add(&c, k, &event("Tea", "2026-12-31 16:00", Some(Freq::Daily)));
    let day = |n: &str| format!("{}|{n}T160000Z", split(&made.key).unwrap().0);
    let mut e = find(&c, &day("20270102")).unwrap().event();
    assert_eq!(e.start, Some(When::here(t("2027-01-02 16:00"))));
    e = moved(&e, When::here(t("2027-01-02 18:00")));
    let one = change(&c, &day("20270102"), &e, Reach::This, None).unwrap();
    assert_eq!(on(&c, k), ["31 16 Tea", "01 16 Tea", "02 18 Tea", "03 16 Tea", "04 16 Tea", "05 16 Tea"]);
    // the same day by the same key, where it went
    assert_eq!(one.key, day("20270102"));
    assert_eq!(find(&c, &one.key).unwrap().event().start, Some(When::here(t("2027-01-02 18:00"))));
    let gone = remove(&c, &day("20270103"), Reach::Following).unwrap();
    assert_eq!(on(&c, k), ["31 16 Tea", "01 16 Tea", "02 18 Tea"]);
    take_back(&c, &gone.undo);
    take_back(&c, &one.undo);
    assert_eq!(on(&c, k).len(), 6);
    assert_eq!(on(&c, k)[2], "02 16 Tea");
    // from a day on it's another one, and all of that comes back too
    let mut e = find(&c, &day("20270103")).unwrap().event();
    e.title = "Coffee".into();
    let two = change(&c, &day("20270103"), &e, Reach::Following, None).unwrap();
    assert_eq!(on(&c, k)[2..4], ["02 16 Tea", "03 16 Coffee"]);
    assert_eq!(find(&c, &two.key).unwrap().event().title, "Coffee");
    take_back(&c, &two.undo);
    assert_eq!(on(&c, k), ["31 16 Tea", "01 16 Tea", "02 16 Tea", "03 16 Tea", "04 16 Tea", "05 16 Tea"]);
}

#[test]
fn to_another_calendar() {
    let (_d, c, a, b) = setup();
    let made = add(&c, a, &event("Tea", "2026-12-31 16:00", Some(Freq::Daily)));
    let day = format!("{}|20270102T160000Z", split(&made.key).unwrap().0);
    let e = find(&c, &day).unwrap().event();
    let one = change(&c, &day, &e, Reach::This, Some(b)).unwrap();
    assert_eq!((on(&c, a).len(), on(&c, b)), (5, vec!["02 16 Tea".to_string()]));
    assert!(!find(&c, &one.key).unwrap().item.repeats());
    take_back(&c, &one.undo);
    assert_eq!((on(&c, a).len(), on(&c, b).len()), (6, 0));
    let all = change(&c, &day, &e, Reach::All, Some(b)).unwrap();
    assert_eq!((on(&c, a).len(), on(&c, b).len()), (0, 6));
    take_back(&c, &all.undo);
    assert_eq!((on(&c, a).len(), on(&c, b).len()), (6, 0));
}

#[test]
fn a_task_without_a_day() {
    let (_d, c, k, _) = setup();
    let e = Event { uid: event::new_uid(), task: true, title: "Water the ferns".into(), ..Default::default() };
    let made = add(&c, k, &e);
    let f = find(&c, &made.key).unwrap();
    assert!(f.occ.is_none());
    let mut n = f.event();
    n.start = Some(When::Day(time::today()));
    let dated = change(&c, &made.key, &n, Reach::All, None).unwrap();
    assert_eq!(find(&c, &dated.key).unwrap().event().start, Some(When::Day(time::today())));
    let done = tick(&c, &made.key, true).unwrap();
    assert!(find(&c, &made.key).unwrap().event().done > 0);
    take_back(&c, &done.undo);
    assert_eq!(find(&c, &made.key).unwrap().event().done, 0);
}

#[test]
fn gone_from_the_server_and_back() {
    let (_d, c, _, _) = setup();
    store::put_account(&c, &store::Account { id: "acc".into(), ..Default::default() });
    let k = store::put_calendar(&c, &Cal { name: "Theirs".into(), account: "acc".into(), remote: "r".into(), events: true, shown: true, tint: 1, ..Default::default() });
    let it = Item::make(&event("Tea", "2026-12-31 16:00", None));
    let id = store::take(&c, k, "tea.ics", "1", &it, 0);
    let gone = remove(&c, &format!("{id}|"), Reach::All).unwrap();
    assert!(find(&c, &format!("{id}|")).is_none());
    take_back(&c, &gone.undo);
    assert_eq!(store::kept(&c, id).unwrap().state, Sync::Same);
    assert_eq!(on(&c, k), ["31 16 Tea"]);
}

#[test]
fn somewhere_to_put_it() {
    let (_d, c, a, b) = setup();
    assert_eq!(home(&c, b, false), b);
    assert_eq!(home(&c, 999, false), a);
    let mut k = store::calendar(&c, a).unwrap();
    k.usual = vec![10];
    assert_eq!((usual_bells(&k, false), usual_bells(&k, true)), (vec![10], vec![]));
    k.bells = Some([vec![], vec![900]]);
    store::put_calendar(&c, &k);
    let k = store::calendar(&c, a).unwrap();
    assert_eq!((usual_bells(&k, false), usual_bells(&k, true)), (vec![], vec![900]));
    for id in [a, b] {
        store::forget_calendar(&c, id);
    }
    let new = home(&c, a, true);
    assert_eq!(store::calendar(&c, new).unwrap().name, "Personal");
}

#[test]
fn another_time_asks_everybody_again() {
    let who = |mail: &str, answer: Answer| Guest { email: mail.into(), answer, ..Default::default() };
    let mut e = event("Walk", "2027-01-01 15:00", None);
    (e.host, e.guests) = (Some(who("me@x.org", Answer::Yes)), vec![who("me@x.org", Answer::Yes), who("ana@x.org", Answer::Yes)]);
    let answers = |e: &Event| e.guests.iter().map(|g| g.answer).collect::<Vec<_>>();
    let me = ["me@x.org".to_string()];
    let mut named = e.clone();
    named.title = "Long walk".into();
    asked_anew(&e, &mut named, &me);
    assert_eq!(answers(&named), [Answer::Yes, Answer::Yes]);
    let mut later = moved(&e, When::here(t("2027-01-01 17:00")));
    asked_anew(&e, &mut later, &me);
    assert_eq!(answers(&later), [Answer::Yes, Answer::Waiting]);
    // it isn't yours to ask
    let mut theirs = moved(&e, When::here(t("2027-01-01 17:00")));
    asked_anew(&e, &mut theirs, &["ana@x.org".to_string()]);
    assert_eq!(answers(&theirs), [Answer::Yes, Answer::Yes]);
}

#[test]
fn somebody_elses_event_in_another_account() {
    let (_d, c, _, _) = setup();
    let guest = |m: &str| Guest { email: m.into(), ..Default::default() };
    let account = |id: &str| {
        store::put_account(&c, &store::Account { id: id.into(), mine: vec![format!("{id}@x.org")], ..Default::default() });
        store::put_calendar(&c, &Cal { name: id.into(), account: id.into(), remote: id.into(), events: true, shown: true, ..Default::default() })
    };
    let (work, home) = (account("work"), account("home"));
    let item = |id: i64| Item::read(&store::kept(&c, id).unwrap().text).unwrap();
    let mut e = event("Show", "2027-01-02 10:00", None);
    (e.uid, e.host, e.guests) = ("show@ann".into(), Some(guest("ann@x.org")), vec![guest("work@x.org"), guest("bob@x.org")]);
    let d = add(&c, work, &e);
    let d = change(&c, &d.key, &e, Reach::All, Some(home)).unwrap();
    let it = item(d.undo.made[0]);
    assert_eq!(it.copied().as_deref(), Some("show@ann"));
    assert_eq!(it.events[0].host.as_ref().unwrap().email, "ann@x.org");
    // yours is asked from the other address, and the guests are told
    (e.uid, e.host) = ("mine".into(), Some(guest("work@x.org")));
    let d = add(&c, work, &e);
    let d = change(&c, &d.key, &e, Reach::All, Some(home)).unwrap();
    let it = item(d.undo.made[0]);
    assert_eq!(it.copied(), None);
    assert_eq!(it.events[0].host.as_ref().unwrap().email, "home@x.org");
    assert_eq!(it.quiet(&["home@x.org".into()]), None);
}

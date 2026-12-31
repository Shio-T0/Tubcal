//! Two computers and one server, for real. They need a server to talk to:
//!
//! - CalDAV: `TUBCAL_CALDAV=http://me:secret@127.0.0.1:5232/`, with an empty calendar
//!   on it that takes events and tasks (Radicale, Xandikos, Nextcloud…);
//! - the others: `python stand_in.py 8941` beside this file, and
//!   `TUBCAL_STAND_IN=http://127.0.0.1:8941`.
//!
//! `cargo test --workspace --no-run`, then the `tubcal_calendar` binary it names with
//! `live --ignored`.

use super::super::event::{Answer, Event, Guest, Item, Reach, blank};
use super::super::store::{self, Account, Cal, Kind};
use super::super::time::{self, When};
use super::super::work;
use super::{Remote, caldav, google, graph, notion};
use chrono::NaiveDate;
use rusqlite::Connection;

struct Desk {
    c: Connection,
    a: Account,
    r: Box<dyn Remote>,
    _dir: tempfile::TempDir,
}

fn desk(a: Account, r: Box<dyn Remote>) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    store::TEST_DIR.with(|d| *d.borrow_mut() = Some(dir.path().into()));
    let c = store::open().unwrap();
    store::put_account(&c, &a);
    Desk { c, a, r, _dir: dir }
}

impl Desk {
    /// A look; what's yours goes out whether or not it could still be undone.
    fn sync(&self) {
        self.c.execute("UPDATE items SET due=0", []).unwrap();
        work::round(&self.c, self.r.as_ref(), &self.a, true, true).unwrap();
        let left = store::waiting_at_all(&self.c, &self.a.id);
        let why: Vec<String> = store::refused(&self.c).into_iter().map(|k| k.error).collect();
        assert_eq!(left, 0, "{why:?}");
    }
    fn cal(&self) -> Cal {
        store::calendars(&self.c).into_iter().find(|k| k.events && !k.fixed && !k.off).unwrap()
    }
    /// Every time something is on in those weeks: "05 09:00 Choir @Hall".
    fn days(&self) -> Vec<String> {
        let d = |m, d| time::day_start(NaiveDate::from_ymd_opt(2027, m, d).unwrap());
        // not Nextcloud's birthdays, which nobody can change
        let ids: Vec<i64> = store::calendars(&self.c).iter().filter(|k| !k.fixed).map(|k| k.id).collect();
        let mut out = Vec::new();
        for h in store::between(&self.c, &ids, d(1, 1), d(2, 1)) {
            for o in h.item.occs(d(1, 1), d(2, 1)) {
                let e = &h.item.events[o.which];
                out.push(format!("{} {}{}", o.start.local().format(if o.start.is_day() { "%d all day" } else { "%d %H:%M" }), e.title, if e.place.is_empty() { String::new() } else { format!(" @{}", e.place) }));
            }
        }
        out.sort();
        out
    }
    fn find(&self, title: &str) -> (i64, std::rc::Rc<Item>) {
        let ids: Vec<i64> = store::calendars(&self.c).iter().map(|k| k.id).collect();
        let h = store::search(&self.c, &ids, title, 5);
        let h = h.first().unwrap_or_else(|| panic!("no {title}"));
        (h.id, h.item.clone())
    }
    fn change(&self, title: &str, day: &str, reach: Reach, f: impl Fn(&mut Event)) {
        let (id, it) = self.find(title);
        let o = it.occ(day).unwrap();
        let mut e = it.as_shown(&o);
        f(&mut e);
        let (now, more) = it.change(&o, &e, reach);
        store::change(&self.c, id, &now);
        if let Some(m) = more {
            store::add(&self.c, self.cal().id, &m);
        }
    }
}

fn at(d: u32, h: u32) -> When {
    When::here(NaiveDate::from_ymd_opt(2027, 1, d).unwrap().and_hms_opt(h, 0, 0).unwrap())
}

fn start() {
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Madrid)));
}

/// What two computers do to one repeating event, and what both have in the end.
fn a_series_between_two(a: &Desk, b: &Desk) {
    a.sync();
    b.sync();
    assert_eq!(a.days(), Vec::<String>::new(), "the calendar should be empty");
    let mut e = blank(at(4, 9));
    (e.title, e.notes, e.alarms) = ("Choir".into(), "Bring the, book;\nand a pencil".into(), vec![30]);
    e.rule = super::super::rule::Rule::parse("FREQ=WEEKLY;BYDAY=MO");
    store::add(&a.c, a.cal().id, &Item::make(&e));
    let mut e = blank(When::Day(NaiveDate::from_ymd_opt(2027, 1, 6).unwrap()));
    e.title = "Fair".into();
    store::add(&a.c, a.cal().id, &Item::make(&e));
    a.sync();
    b.sync();
    let four = ["04 09:00 Choir", "06 all day Fair", "11 09:00 Choir", "18 09:00 Choir", "25 09:00 Choir"];
    assert_eq!(b.days(), four);
    let (_, it) = b.find("Choir");
    assert_eq!((it.events[0].notes.as_str(), it.events[0].alarms.as_slice()), ("Bring the, book;\nand a pencil", &[30i64][..]));
    // nothing new: nothing is written again
    let rev = |d: &Desk| d.c.query_row("SELECT max(rev) FROM items", [], |r| r.get::<_, i64>(0)).unwrap();
    let was = (rev(a), rev(b));
    a.sync();
    b.sync();
    assert_eq!((rev(a), rev(b)), was);

    // one moves a day of it while the other gives all of them a place
    b.change("Choir", "20270111T080000Z", Reach::This, |e| (e.start, e.end) = (Some(at(12, 18)), Some(at(12, 19))));
    a.change("Choir", "20270104T080000Z", Reach::All, |e| e.place = "Hall".into());
    b.sync();
    a.sync();
    b.sync();
    a.sync();
    assert_eq!(a.days(), b.days());
    let days = a.days();
    assert_eq!((days[0].as_str(), days[2].starts_with("12 18:00 Choir"), days.len()), ("04 09:00 Choir @Hall", true, 5));

    // a day is left out, and one is called something else
    a.change("Choir", "20270118T080000Z", Reach::This, |e| e.title = "Concert".into());
    let (id, it) = a.find("Choir");
    let gone = it.without(&it.occ("20270125T080000Z").unwrap(), Reach::This).unwrap();
    store::change(&a.c, id, &gone);
    a.sync();
    b.sync();
    assert_eq!(a.days(), b.days());
    let days = b.days();
    assert!(days.len() == 4 && days[3].starts_with("18 09:00 Concert"), "{days:?}");

    // from then on it's an hour later
    b.change("Choir", "20270104T080000Z", Reach::All, |e| (e.start, e.end) = (Some(at(4, 10)), Some(at(4, 11))));
    b.sync();
    a.sync();
    assert_eq!(a.days(), b.days());
    assert_eq!(a.days()[0], "04 10:00 Choir @Hall");

    // taken out here, gone there
    let (id, _) = a.find("Choir");
    store::take_out(&a.c, id);
    let (id, _) = b.find("Fair");
    store::take_out(&b.c, id);
    a.sync();
    b.sync();
    a.sync();
    assert_eq!((a.days(), b.days()), (vec![], vec![]));
}

#[test]
#[ignore = "needs a CalDAV server"]
fn caldav_two_computers() {
    start();
    let u = url::Url::parse(&std::env::var("TUBCAL_CALDAV").expect("TUBCAL_CALDAV")).unwrap();
    let mut bare = u.clone();
    bare.set_username("").unwrap();
    bare.set_password(None).unwrap();
    let password = u.password().unwrap().to_string();
    let make = |id: &str| {
        let mut a = Account { id: id.into(), login: u.username().into(), server: bare.to_string(), ..Default::default() };
        caldav::meet(&mut a, &password).unwrap();
        desk(a.clone(), Box::new(caldav::Caldav { a, password: password.clone() }))
    };
    let (a, b) = (make("a"), make("b"));
    eprintln!("{} | {:?}", a.a.server, a.r.calendars().unwrap());
    a_series_between_two(&a, &b);
    // a task, ticked off elsewhere
    let cal = store::calendars(&a.c).into_iter().find(|k| k.tasks).expect("a calendar that takes tasks");
    let t = Event { uid: super::super::event::new_uid(), task: true, title: "Buy ink".into(), start: Some(When::Day(NaiveDate::from_ymd_opt(2027, 1, 9).unwrap())), ..Default::default() };
    store::add(&a.c, cal.id, &Item::make(&t));
    a.sync();
    b.sync();
    let (id, it) = b.find("Buy ink");
    store::change(&b.c, id, &it.ticked(true));
    b.sync();
    a.sync();
    assert!(a.find("Buy ink").1.events[0].done > 0);
    let (id, _) = a.find("Buy ink");
    store::take_out(&a.c, id);
    a.sync();
    b.sync();
    assert_eq!(store::count(&b.c, store::calendars(&b.c).into_iter().find(|k| k.tasks).unwrap().id), 0);
    // a wrong password says so (Xandikos takes any)
    if std::env::var_os("TUBCAL_CALDAV_OPEN").is_none() {
        let bad = caldav::meet(&mut Account { login: u.username().into(), server: bare.to_string(), ..Default::default() }, "wrong");
        assert!(matches!(bad, Err(super::Trouble::SignIn(_))), "{bad:?}");
    }
}

fn stand_in(kind: Kind, var: &str) -> impl Fn(&str) -> Account {
    start();
    let at = std::env::var("TUBCAL_STAND_IN").expect("TUBCAL_STAND_IN");
    // SAFETY: these tests run one at a time (--test-threads 1)
    unsafe { std::env::set_var(var, &at) };
    super::super::net::send("POST", &format!("{at}/_empty"), &super::super::net::Auth::None, &[], b"{}").unwrap();
    move |id: &str| Account { id: id.into(), kind, login: "me@tubcal.test".into(), mine: vec!["me@tubcal.test".into()], sends: true, ..Default::default() }
}

#[test]
#[ignore = "needs the stand-in"]
fn google_two_computers() {
    let make = stand_in(Kind::Google, "TUBCAL_GOOGLE_AT");
    let make = |id: &str| desk(make(id), Box::new(google::Google { a: make(id), token: "t".into() }));
    let (a, b) = (make("a"), make("b"));
    a_series_between_two(&a, &b);
    answer_one(&a, &b);
    somebody_elses(&a, &b);
    // the place where it left off is forgotten there: everything is read again
    let at = std::env::var("TUBCAL_STAND_IN").unwrap();
    super::super::net::send("POST", &format!("{at}/_forget"), &super::super::net::Auth::None, &[], b"{}").unwrap();
    a.sync();
    assert_eq!(a.days(), b.days());
}

#[test]
#[ignore = "needs the stand-in"]
fn outlook_two_computers() {
    let make = stand_in(Kind::Outlook, "TUBCAL_GRAPH_AT");
    let make = |id: &str| desk(make(id), Box::new(graph::Graph { a: make(id), token: "t".into() }));
    let (a, b) = (make("a"), make("b"));
    a_series_between_two(&a, &b);
    answer_one(&a, &b);
    somebody_elses(&a, &b);
    // the mail of something Outlook knows already: it's that one, and it's answered there
    let (_, it) = b.find("Asked");
    let theirs = it.answered(&a.a.mine, Answer::Maybe, None);
    let (id, _) = a.find("Asked");
    a.c.execute("DELETE FROM items WHERE id=?", [id]).unwrap();
    store::add(&a.c, a.cal().id, &theirs);
    a.sync();
    b.sync();
    let (_, it) = b.find("Asked");
    assert_eq!(store::my_answer(&it.events[0], &b.a.mine), Some(Answer::Maybe));
    assert_eq!((a.days(), store::by_uid(&a.c, theirs.uid()).len()), (b.days(), 1));
}

/// Somebody asked me; I say yes here, and it's yes there.
fn answer_one(a: &Desk, b: &Desk) {
    let at = std::env::var("TUBCAL_STAND_IN").unwrap();
    super::super::net::send("POST", &format!("{at}/_invite"), &super::super::net::Auth::None, &[], b"{}").unwrap();
    a.sync();
    let (id, it) = a.find("Asked");
    assert_eq!(store::my_answer(&it.events[0], &a.a.mine), Some(Answer::Waiting));
    store::change(&a.c, id, &it.answered(&a.a.mine, Answer::Yes, None));
    a.sync();
    b.sync();
    let (_, it) = b.find("Asked");
    assert_eq!(store::my_answer(&it.events[0], &b.a.mine), Some(Answer::Yes));
    assert_eq!(it.events[0].host.as_ref().unwrap().name, "Ann");
}

/// Whoever the servers would have written to so far.
fn mails() -> Vec<String> {
    let at = std::env::var("TUBCAL_STAND_IN").unwrap();
    let got = super::super::net::send("GET", &format!("{at}/_mails"), &super::super::net::Auth::None, &[], b"").unwrap();
    let v: serde_json::Value = serde_json::from_slice(&got.body).unwrap();
    v["mails"].as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_string()).collect()
}

/// Something of Ann's that came by mail, and something out of a file: they go to the
/// server, and nobody is asked from there but by you.
fn somebody_elses(a: &Desk, b: &Desk) {
    let guest = |m: &str| Guest { email: m.into(), ..Default::default() };
    let had = mails().len();
    let mut e = blank(at(12, 18));
    (e.uid, e.title) = ("hanging@ann.test".into(), "Hanging".into());
    (e.host, e.guests) = (Some(guest("ann@tubcal.test")), vec![guest("me@tubcal.test"), guest("bob@tubcal.test")]);
    let it = Item::make(&e).answered(&a.a.mine, Answer::Yes, None);
    store::add(&a.c, a.cal().id, &it);
    a.sync();
    a.sync();
    b.sync();
    assert_eq!(b.days().iter().filter(|d| d.contains("Hanging")).count(), 1);
    let all = store::by_uid(&a.c, "hanging@ann.test");
    let here = |all: &[store::Kept]| Item::read(&all[0].text).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(here(&all).events[0].guests.len(), 2);
    assert_eq!(here(&all).events[0].host.as_ref().unwrap().email, "ann@tubcal.test");
    assert_eq!(store::my_answer(&here(&all).events[0], &a.a.mine), Some(Answer::Yes));
    // another answer, another hour, and then it's off
    store::change(&a.c, all[0].id, &here(&all).answered(&a.a.mine, Answer::No, None));
    a.change("Hanging", "", Reach::All, |e| (e.start, e.end) = (Some(at(12, 19)), Some(at(12, 20))));
    a.sync();
    b.change("Hanging", "", Reach::All, |e| e.place = "Hall".into());
    b.sync();
    a.sync();
    assert!(a.days().contains(&"12 19:00 Hanging @Hall".to_string()), "{:?}", a.days());
    let all = store::by_uid(&a.c, "hanging@ann.test");
    assert_eq!((store::my_answer(&here(&all).events[0], &a.a.mine), here(&all).events[0].guests.len()), (Some(Answer::No), 2));
    store::take_out(&a.c, all[0].id);
    a.sync();
    b.sync();
    assert!(!b.days().iter().any(|d| d.contains("Hanging")));
    // out of a file: yours, with people in it who were asked long ago
    let file = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:old@file\r\nDTSTART:20270113T100000Z\r\nDTEND:20270113T110000Z\r\nSUMMARY:Old\r\nORGANIZER:mailto:me@tubcal.test\r\nATTENDEE:mailto:bob@tubcal.test\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let it = Item::read(file).unwrap();
    store::add(&a.c, a.cal().id, &it.as_copy(it.uid()));
    a.sync();
    assert_eq!(a.find("Old").1.events[0].guests.len(), 1);
    // Google hears of the answer and tells Ann; the others only have a copy
    let told = mails()[had..].to_vec();
    assert_eq!(told, if a.a.kind == Kind::Google { vec!["ann@tubcal.test"] } else { vec![] });
    let had = had + told.len();
    // and one of your own does ask
    let mut e = blank(at(14, 18));
    (e.title, e.host, e.guests) = ("Mine".into(), Some(guest("me@tubcal.test")), vec![guest("bob@tubcal.test")]);
    store::add(&a.c, a.cal().id, &Item::make(&e));
    a.sync();
    assert_eq!(mails()[had..], ["bob@tubcal.test"]);
    for t in ["Old", "Mine"] {
        store::take_out(&a.c, a.find(t).0);
    }
    a.sync();
    b.sync();
}

#[test]
#[ignore = "needs the stand-in"]
fn notion_two_computers() {
    let make = stand_in(Kind::Notion, "TUBCAL_NOTION_AT");
    time::TEST_NOW.with(|n| n.set(Some(at(2, 9).at())));
    let make = |id: &str| desk(make(id), Box::new(notion::Notion::new(make(id), "t".into()).unwrap()));
    let (a, b) = (make("a"), make("b"));
    a.sync();
    b.sync();
    let mut e = blank(at(5, 9));
    (e.title, e.alarms, e.tint) = ("Plan".into(), vec![10], 4);
    store::add(&a.c, a.cal().id, &Item::make(&e));
    a.sync();
    b.sync();
    assert_eq!(b.days(), ["05 09:00 Plan"]);
    b.change("Plan", "", Reach::All, |e| (e.title, e.start, e.end) = ("Plans".into(), Some(at(6, 9)), Some(at(6, 11))));
    b.sync();
    a.sync();
    assert_eq!(a.days(), ["06 09:00 Plans"]);
    // what Notion has no place for stays here
    let (_, it) = a.find("Plans");
    assert_eq!((it.events[0].alarms.as_slice(), it.events[0].tint, it.events[0].length()), (&[10i64][..], 4, 7200));
    let (id, _) = a.find("Plans");
    store::take_out(&a.c, id);
    a.sync();
    b.sync();
    assert!(a.days().is_empty() && b.days().is_empty());
    somebody_elses(&a, &b);
}

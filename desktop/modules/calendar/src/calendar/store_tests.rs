use super::*;
use crate::calendar::event::{Reach, blank};
use crate::calendar::time::When;
use chrono::NaiveDateTime;

fn setup() -> (tempfile::TempDir, Connection) {
    let d = tempfile::tempdir().unwrap();
    TEST_DIR.with(|t| *t.borrow_mut() = Some(d.path().join("calendar")));
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
    time::TEST_NOW.with(|n| n.set(Some(1_798_700_000)));
    let c = open().unwrap();
    (d, c)
}

fn t(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

fn event(title: &str, at: &str) -> Item {
    let mut e = blank(When::here(t(at)));
    e.title = title.into();
    Item::make(&e)
}

fn retitled(it: &Item, title: &str) -> Item {
    let o = it.occ("").unwrap();
    let mut e = it.as_shown(&o);
    e.title = title.into();
    it.change(&o, &e, Reach::All).0
}

fn cal(c: &Connection, account: &str) -> i64 {
    put_calendar(c, &Cal { name: "One".into(), account: account.into(), remote: "r".into(), events: true, tasks: true, shown: true, tint: 1, ..Default::default() })
}

#[test]
fn on_this_computer_nothing_waits() {
    let (_d, c) = setup();
    let k = cal(&c, "");
    let id = add(&c, k, &event("Tea", "2026-12-31 16:00"));
    assert_eq!(kept(&c, id).unwrap().state, Sync::Same);
    let day = |c: &Connection| between(c, &[k], time::moment(t("2026-12-31 00:00"), time::here()), time::moment(t("2027-01-01 00:00"), time::here())).len();
    assert_eq!(day(&c), 1);
    let was = kept(&c, id).unwrap();
    take_out(&c, id);
    assert_eq!(day(&c), 0);
    put_back(&c, &was);
    assert_eq!(day(&c), 1);
    // found without its accents and in part
    add(&c, k, &event("Café com a Zé", "2027-01-03 10:00"));
    assert_eq!(search(&c, &[k], "cafe ze", 9).len(), 1);
    assert!(search(&c, &[k], "caf% x", 9).is_empty());
}

#[test]
fn a_change_goes_out_and_theirs_comes_in() {
    let (_d, c) = setup();
    let k = cal(&c, "acc");
    put_account(&c, &Account { id: "acc".into(), ..Default::default() });
    let it = event("Tea", "2026-12-31 16:00");
    let id = add(&c, k, &it);
    assert!(waiting(&c, "acc", time::now()).is_empty(), "there's time to undo");
    let out = waiting(&c, "acc", time::now() + HOLD);
    assert_eq!(out.len(), 1);
    // changed while it was on its way: that goes next
    change(&c, id, &retitled(&it, "Tea, two"));
    sent(&c, &out[0], "/a.ics", "e1", &it);
    let left = waiting(&c, "acc", time::now() + HOLD);
    assert_eq!((left.len(), left[0].remote.as_str()), (1, "/a.ics"));
    // the server's copy changed too: both stay
    let mut theirs = it.clone();
    let mut e = it.events[0].clone();
    e.place = "Garden".into();
    e.write(theirs.comp_mut(0), Some(&it.events[0]));
    let theirs = Item::read(&theirs.text()).unwrap();
    take(&c, k, "/a.ics", "e2", &theirs, 1);
    let now = kept(&c, id).unwrap();
    let e = &Item::read(&now.text).unwrap().events[0];
    assert_eq!((e.title.as_str(), e.place.as_str(), now.state), ("Tea, two", "Garden", Sync::Changed));
    sent(&c, &now, "/a.ics", "e3", &Item::read(&now.text).unwrap());
    assert_eq!(waiting_at_all(&c, "acc"), 0);
    // gone there
    drop_remote(&c, k, "/a.ics");
    assert!(kept(&c, id).is_none());
}

#[test]
fn undone_before_it_left_nothing_is_sent() {
    let (_d, c) = setup();
    let k = cal(&c, "acc");
    let it = event("Tea", "2026-12-31 16:00");
    let id = take(&c, k, "/a.ics", "e1", &it, 1);
    let was = kept(&c, id).unwrap();
    change(&c, id, &retitled(&it, "Coffee"));
    put_back(&c, &was);
    assert_eq!(waiting_at_all(&c, "acc"), 0);
    take_out(&c, id);
    assert_eq!(waiting_at_all(&c, "acc"), 1);
    put_back(&c, &was);
    assert_eq!((waiting_at_all(&c, "acc"), kept(&c, id).unwrap().state), (0, Sync::Same));
}

#[test]
fn a_whole_look_drops_what_is_gone_but_not_yours() {
    let (_d, c) = setup();
    let k = cal(&c, "acc");
    let (a, b) = (event("A", "2026-12-31 16:00"), event("B", "2026-12-31 17:00"));
    take(&c, k, "/a", "1", &a, 1);
    let ib = take(&c, k, "/b", "1", &b, 1);
    change(&c, ib, &retitled(&b, "B, changed"));
    let new = add(&c, k, &event("New", "2026-12-31 18:00"));
    drop_unseen(&c, k, 2);
    assert!(by_remote(&c, k, "/a").is_none());
    let kb = kept(&c, ib).unwrap();
    assert_eq!((kb.remote.as_str(), kb.state), ("", Sync::Changed));
    assert!(kept(&c, new).is_some());
}

#[test]
fn calendars_of_an_account() {
    let (_d, c) = setup();
    let one = |r: &str, n: &str, t: u8| Cal { remote: r.into(), name: n.into(), their_tint: t, events: true, shown: true, ..Default::default() };
    set_calendars(&c, "acc", &[one("1", "Home", 3), one("2", "Work", 3)]);
    let all = calendars(&c);
    assert_eq!((all[0].tint, all.len()), (3, 2));
    assert_ne!(all[1].tint, 3);
    // your own name stays, theirs follow
    put_calendar(&c, &Cal { name: "My home".into(), ..all[0].clone() });
    set_calendars(&c, "acc", &[one("1", "Casa", 3), one("3", "New", 0)]);
    let names: Vec<String> = calendars(&c).into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["My home", "New"]);
}

#[test]
fn a_file_twice_is_a_file_once() {
    let (_d, c) = setup();
    let k = cal(&c, "");
    let all = [event("A", "2026-12-31 16:00"), event("B", "2026-12-31 17:00")];
    assert_eq!(import(&c, k, &all), (2, 0));
    assert_eq!(import(&c, k, &all), (0, 2));
    assert_eq!(count(&c, k), 2);
}

#[test]
#[cfg(unix)]
fn only_you_can_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, _c) = setup();
    let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(dir()), mode(dir().join("calendar.db"))), (0o700, 0o600));
}

#[test]
fn people_you_met() {
    let (_d, c) = setup();
    let k = cal(&c, "acc");
    let it = Item::read_all("BEGIN:VEVENT\nUID:1\nDTSTART:20261224T100000Z\nATTENDEE;CN=Ann Doe:mailto:Ann@tubcal.test\nEND:VEVENT").remove(0);
    take(&c, k, "1", "", &it, 1);
    assert_eq!(people(&c, "do", 5), [("Ann Doe".to_string(), "ann@tubcal.test".to_string())]);
    assert!(people(&c, "nn", 5).is_empty());
}

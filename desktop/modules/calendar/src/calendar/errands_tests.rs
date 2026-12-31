use super::*;
use crate::ask::{Ask, Planner, Source};
use crate::calendar::event::blank;
use crate::calendar::knows::Knows;
use crate::calendar::rule::{Freq, Rule};
use crate::calendar::time::When;

fn t(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

/// A Thursday, 31 December 2026, ten past ten in Lisbon.
fn setup() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    store::TEST_DIR.with(|t| *t.borrow_mut() = Some(d.path().join("calendar")));
    time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
    time::TEST_NOW.with(|n| n.set(Some(time::moment(t("2026-12-31 10:10"), chrono_tz::Tz::Europe__Lisbon))));
    store::with(|c| {
        let k = |name: &str, fixed: bool| store::put_calendar(c, &Cal { name: name.into(), events: true, tasks: true, shown: true, tint: 1, fixed, usual: vec![10], ..Default::default() });
        let (home, work, days) = (k("Home", false), k("Work", false), k("Holidays", true));
        let put = |cal: i64, title: &str, start: When, rule: Option<Freq>, task: bool| {
            let mut e = blank(start);
            (e.title, e.rule, e.task) = (title.into(), rule.map(Rule::new), task);
            if task {
                e.end = None;
            }
            deeds::add(c, cal, &e);
        };
        let at = |s: &str| When::here(t(s));
        let day = |s: &str| When::Day(t(&format!("{s} 00:00")).date());
        put(home, "Dentist", at("2027-01-05 15:00"), None, false);
        put(home, "Dentist", at("2026-11-03 09:00"), None, false);
        put(home, "Tea lesson", at("2026-12-04 14:00"), Some(Freq::Weekly), false);
        put(work, "Team meeting", at("2027-01-04 10:00"), None, false);
        put(work, "Meeting with Ana", at("2027-01-04 15:00"), None, false);
        put(days, "New Year's Day", day("2027-01-01"), Some(Freq::Yearly), false);
        put(home, "Pay the rent", day("2026-12-28"), None, true);
        put(home, "Buy a kettle", day("2027-01-02"), None, true);
    });
    d
}

fn new(title: &str, when: &str) -> Errand {
    Errand { title: title.into(), when: when.into(), ..Default::default() }
}

fn say(e: Errand) -> String {
    match plan(&e) {
        Ok(p) => [p.kind, p.title, p.when, p.more, p.warn.replace('\n', " / ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" | "),
        Err(e) => format!("no: {e}"),
    }
}

#[test]
fn something_new() {
    let _d = setup();
    assert_eq!(say(new("dentist", "tuesday 3pm")), "no: \"Dentist\" is in the calendar already, at that time. Tell the user so.");
    assert!(say(new("dentist", "tuesday 5pm")).contains("is in the calendar already that day, 15:00 – 16:00. If the user wants it at another time, call change_event"));
    assert!(say(Errand { said: "add another dentist on tuesday at 5".into(), ..new("dentist", "tuesday 5pm") }).starts_with("Event | Dentist | Tuesday 5 January, 17:00"));
    assert_eq!(say(new("Lunch with Zé", "friday 14:30 for 45 minutes")), "Event | Lunch with Zé | Friday 1 January, 14:30 – 15:15  ·  tomorrow | Home | At the same time: Tea lesson");
    assert_eq!(say(new("Lunch with Zé", "friday at half past two for forty five minutes")), "Event | Lunch with Zé | Friday 1 January, 14:30 – 15:15  ·  tomorrow | Home | At the same time: Tea lesson");
    assert_eq!(say(new("Lunch with Zé", "friday 9")), "Event | Lunch with Zé | Friday 1 January, 9:00 – 10:00  ·  tomorrow | Home");
    assert!(say(new("Lunch with Zé", "8 january")).starts_with("Event | Lunch with Zé | Friday 8 January  ·"));
    assert!(say(new("Trip to Porto", "from the 10th to the 13th of January")).starts_with("Event | Trip to Porto | Sun 10 – Wed 13 January 2027  ·  in 10 days"), "{}", say(new("Trip to Porto", "from the 10th to the 13th of January")));
    assert!(say(new("Dinner with Zé", "friday at 8")).starts_with("Event | Dinner with Zé | Friday 1 January, 20:00 – 21:00"));
    assert!(say(new("Breakfast with Zé", "friday 6")).starts_with("Event | Breakfast with Zé | Friday 1 January, 6:00 – 7:00"));
    assert_eq!(say(new("call with Joana for the 7th at 16:30, half an hour", "")), "Event | Call with Joana | Thursday 7 January, 16:30 – 17:00  ·  in 7 days | Home");
    let weekly = Errand { said: "Add a tea tasting on Wednesday at 18:30 in the old library, every week".into(), ..new("Tea tasting", "wednesday 18:30") };
    assert!(say(weekly.clone()).contains("every week on Wednesday"), "{}", say(weekly));
    // all in one line
    assert_eq!(say(new("choir every monday 19:30-21:00", "")), "Event | Choir | Monday 4 January, 19:30 – 21:00  ·  in 4 days | every week on Monday  ·  Home");
    assert_eq!(say(new("Trip to Kyoto", "2027-04-03 to 2027-04-12")), "Event | Trip to Kyoto | Sat 3 – Mon 12 April 2027 | Home");
    assert_eq!(say(new("Call", "2027-01-05T09:00:00")), "Event | Call | Tuesday 5 January, 09:00 – 10:00  ·  in 5 days | Home".replace("09:00", "9:00"));
    assert_eq!(say(new("Dinner", "")), "no: It has no day. Ask the user when it is.");
    assert_eq!(say(new("", "friday")), "no: It has no name. Ask the user what it is.");
    assert!(say(new("Dinner", "when the moon is full")).starts_with("no: \"when the moon is full\" isn't understood as a time."));
    assert_eq!(say(Errand { calendar: "work".into(), place: "Room 4".into(), ..new("Review", "wednesday at 11") }), "Event | Review | Wednesday 6 January, 11:00 – 12:00  ·  in 6 days | at Room 4  ·  Work");
    assert!(say(Errand { calendar: "Holidays".into(), ..new("Review", "friday") }).contains("can only be read"));
    assert!(say(Errand { calendar: "Gym".into(), ..new("Review", "friday") }).contains("no calendar called \"gym\". Those that take events: Home, Work."));
}

#[test]
fn something_to_do() {
    let _d = setup();
    let task = |title: &str, when: &str| Errand { task: true, ..new(title, when) };
    assert_eq!(say(task("to call the bank", "tomorrow at 10")), "Task | Call the bank | Friday 1 January, 10:00  ·  tomorrow | Home");
    assert_eq!(say(task("Buy milk", "")), "Task | Buy milk | Without a day | Home");
    assert_eq!(say(task("in 20 minutes to look at the oven", "")), "Task | Look at the oven | Thursday 31 December, 10:30  ·  today | Home");
    // it rings when it's time
    plan(&task("Call", "tomorrow at 10")).unwrap();
    let bells = |e: &Errand| {
        plan(e).unwrap();
        PLANS.with(|p| match &p.borrow().last().unwrap().2 {
            Deed::Add(_, e) => e.alarms.clone(),
            _ => vec![],
        })
    };
    assert_eq!(bells(&task("Call", "tomorrow at 10")), [0]);
    assert_eq!(bells(&new("Call", "tomorrow at 10")), [10]);
    assert_eq!(bells(&Errand { remind: "an hour before".into(), ..new("Call", "tomorrow at 10") }), [60]);
    assert_eq!(bells(&Errand { remind: "30 minutes".into(), ..new("Call", "tomorrow at 10") }), [30]);
    assert_eq!(bells(&Errand { remind: "none".into(), ..new("Call", "tomorrow at 10") }), [0i64; 0]);
}

/// A model that counts the days wrong is held against what was said.
#[test]
fn the_day_that_was_said_is_the_one() {
    let _d = setup();
    let e = |when: &str, said: &str| say(Errand { said: said.into(), ..new("Lunch", when) });
    assert!(e("2027-01-02 13:00", "put lunch in my calendar for friday at 1").contains("Friday 1 January, 13:00"));
    assert!(e("Saturday 2 January 13:00", "lunch tomorrow at 1 please").contains("Friday 1 January, 13:00"));
    assert!(e("2027-01-08 13:00", "lunch on the 8th at 1").contains("Friday 8 January"));
    assert!(e("8 january 13:00", "lunch on 8 january at 1").contains("Friday 8 January"));
    // two days: which is which is for the model to say
    assert!(e("2027-01-02 13:00", "lunch on friday and on saturday").contains("Saturday 2 January"));
}

fn ids(name: &str) -> Vec<String> {
    store::with(|c| meant(c, name)).unwrap().into_iter().map(|f| format!("{} {}", f.title, f.words)).collect()
}

#[test]
fn which_one_is_meant() {
    let _d = setup();
    assert_eq!(ids("the dentist"), ["Dentist Tuesday 5 January 2027 (in 5 days), 15:00 – 16:00"]);
    assert_eq!(ids("dentist appointment"), ["Dentist Tuesday 5 January 2027 (in 5 days), 15:00 – 16:00"]);
    assert_eq!(ids("Tea lesson"), ["Tea lesson Friday 1 January 2027 (tomorrow), 14:00 – 15:00"]);
    assert_eq!(ids("tea lesson on 8 january"), ["Tea lesson Friday 8 January 2027 (in 8 days), 14:00 – 15:00"]);
    assert_eq!(ids("monday's meeting with Ana"), ["Meeting with Ana Monday 4 January 2027 (in 4 days), 15:00 – 16:00"]);
    assert_eq!(ids("my 10 o'clock on monday"), ["Team meeting Monday 4 January 2027 (in 4 days), 10:00 – 11:00"]);
    assert_eq!(ids("the rent"), ["Pay the rent Monday 28 December 2026 (3 days ago), all day"]);
    assert_eq!(ids("sumo"), [""; 0]);
    assert_eq!(ids(""), [""; 0]);
}

fn on(name: &str) -> String {
    store::with(|c| meant(c, name)).unwrap()[0].id.clone()
}

#[test]
fn moved_changed_and_taken_out() {
    let _d = setup();
    let dentist = || Errand { what: What::Change, id: on("dentist"), ..Default::default() };
    let p = plan(&Errand { when: "to friday at 4".into(), ..dentist() }).unwrap();
    assert_eq!((p.when.as_str(), p.was.as_str()), ("Friday 8 January, 16:00 – 17:00  ·  in 8 days", "Tuesday 5 January, 15:00 – 16:00"));
    assert_eq!(p.question, "Shall I move \"Dentist\" to Friday 8 January, 16:00 – 17:00?");
    assert_eq!(say(Errand { when: "tuesday 15:00".into(), ..dentist() }), "no: It's at that time already: Tuesday 5 January, 15:00 – 16:00.");
    assert_eq!(say(dentist()), "no: Nothing would change: \"Dentist\" is Tuesday 5 January, 15:00 – 16:00.");
    assert_eq!(say(Errand { title: "Dentist (Dr. Silva)".into(), place: "Rua Nova".into(), ..dentist() }), "Event | Dentist (Dr. Silva) | Tuesday 5 January, 15:00 – 16:00  ·  in 5 days | was called Dentist  ·  at Rua Nova");
    // the next one of a series, or all of them
    let tea = Errand { what: What::Change, id: on("tea lesson"), when: "an hour later".into(), ..Default::default() };
    assert!(say(tea.clone()).ends_with("Only this one; the others stay."));
    assert!(say(Errand { every: true, ..tea }).ends_with("All of them."));
    assert!(say(Errand { what: What::Delete, id: on("New Year's Day"), ..Default::default() }).contains("can only be read"));
    assert!(say(Errand { what: What::Done, id: on("dentist"), ..Default::default() }).contains("is an event, not a task"));
    assert_eq!(plan(&Errand { what: What::Done, id: on("rent"), ..Default::default() }).unwrap().question, "Shall I tick off \"Pay the rent\"?");
    // every week from now on
    let p = plan(&Errand { when: "every week".into(), ..dentist() }).unwrap();
    assert_eq!((p.more.as_str(), p.when.as_str()), ("every week on Tuesday", "Tuesday 5 January, 15:00 – 16:00  ·  in 5 days"));
}

#[test]
fn what_is_told_of_the_days() {
    let _d = setup();
    let d = |w: &str| {
        let d = Knows.days(w).unwrap();
        let days: Vec<String> = d.days.iter().map(|d| format!("{}: {} ({})", d.name, d.on.iter().map(|f| format!("{} {}", f.title, f.words)).collect::<Vec<_>>().join("; "), d.free)).collect();
        (d.text, days)
    };
    let (text, days) = d("what do I have on monday?");
    assert_eq!(text, "");
    assert_eq!(days, ["Monday 4 January 2027 (in 4 days): Team meeting 10:00 – 11:00, calendar Work; Meeting with Ana 15:00 – 16:00, calendar Work (8:00 – 10:00, 11:00 – 15:00, 16:00 – 20:00)"]);
    assert_eq!(d("am I free monday at 12").0, "Monday 4 January 12:00 – 13:00: nothing is on, they're FREE then.");
    assert_eq!(d("am I free monday at 10:30").0, "Monday 4 January 10:30 – 11:30: NOT free all of it, there is Team meeting (10:00 – 11:00).");
    assert_eq!(d("friday evening").0, "Friday 1 January 17:00 – 24:00: nothing is on, they're FREE then. All that day: New Year's Day.");
    assert_eq!(d("what did I do on monday").1.len(), 1);
    assert!(d("what did I do on monday").1[0].starts_with("Monday 28 December 2026 (3 days ago): Pay the rent"));
    assert_eq!(d("monday from 9 to 12").0, "Monday 4 January 9:00 – 12:00: NOT free all of it, there is Team meeting (10:00 – 11:00). Free in between: 9:00 – 10:00, 11:00 – 12:00.");
    let names: Vec<String> = Knows.days("what do I have on wednesday and thursday").unwrap().days.into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["Wednesday 6 January 2027 (in 6 days)", "Thursday 7 January 2027 (in 7 days)"]);
    // what's late is told with today
    assert!(d("today").1.last().unwrap().starts_with("Tasks that are late: Pay the rent due Monday 28 December 2026 (3 days ago), all day, not done yet"));
    assert_eq!(d("in february").1.len(), 4);
    assert!(d("in june 2031").1.iter().all(|d| d.contains("Tea lesson")));
    // by words, and by a day that's no word of what's on it
    let find = |words: &str| {
        let got = std::rc::Rc::new(RefCell::new(vec![]));
        let to = got.clone();
        Knows.find(Ask { words: words.split(' ').map(str::to_string).collect(), since: 0, most: 6 }, Box::new(move |r| *to.borrow_mut() = r.unwrap()));
        got.take().into_iter().map(|f| f.title).collect::<Vec<_>>()
    };
    assert_eq!(find("dentist"), ["Dentist", "Dentist"]);
    assert_eq!(find("monday"), ["Team meeting", "Meeting with Ana"]);
    assert_eq!(find("meeting ana")[0], "Meeting with Ana");
}

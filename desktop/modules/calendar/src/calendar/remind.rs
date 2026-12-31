//! Which reminders are due. They ring while Tubcal is open; what was missed while it
//! was closed is said at the next start, if it still helps.

use super::event::{Answer, State};
use super::store::{self, Cal};
use super::time::{self, When};
use chrono::Duration;
use rusqlite::Connection;

#[derive(Clone, Debug, PartialEq)]
pub struct Bell {
    pub item: i64,
    pub cal: i64,
    /// Which day of it, and how long before.
    pub day: String,
    pub mins: i64,
    /// When it rings, and when the thing itself begins and ends.
    pub at: i64,
    pub start: When,
    pub end: i64,
    pub title: String,
    pub place: String,
    pub call: String,
    pub task: bool,
}

/// The longest ahead a reminder can be: four weeks.
const AHEAD: i64 = 28 * 86_400;

/// Everything that rings until `to`, and what has been due and hasn't rung.
pub fn upcoming(c: &Connection, cals: &[Cal], mine: &dyn Fn(&str) -> Vec<String>, to: i64) -> Vec<Bell> {
    let now = time::now();
    let ids: Vec<i64> = cals.iter().filter(|k| k.remind && !k.off).map(|k| k.id).collect();
    let mut out = Vec::new();
    for h in store::with_bells(c, &ids, now - 86_400, to + AHEAD) {
        let me = cals.iter().find(|k| k.id == h.cal).map(|k| mine(&k.account)).unwrap_or_default();
        let occs = if h.item.task() {
            // a task rings for its day whether or not that's past
            h.item.next(now - 86_400).into_iter().collect()
        } else {
            h.item.occs(now - 86_400, to + AHEAD)
        };
        for o in occs {
            let e = &h.item.events[o.which];
            if e.state == State::Off || e.done > 0 || store::my_answer(e, &me) == Some(Answer::No) {
                continue;
            }
            let start = o.start.at();
            for m in &e.alarms {
                let at = start - m * 60;
                let day = o.key();
                let over = if e.task { start + 86_400 } else { o.end.at().max(start + 900) };
                if at > to || over <= now || store::rung(c, h.id, &day, *m).is_some() {
                    continue;
                }
                out.push(Bell { item: h.id, cal: h.cal, day, mins: *m, at, start: o.start, end: o.end.at(), title: e.title.clone(), place: e.place.clone(), call: e.call(Some(h.item.comp(o.which))), task: e.task });
            }
        }
    }
    // put off until later
    for (item, day, mins, again) in store::put_off(c) {
        if again > to {
            continue;
        }
        let Some(k) = store::kept(c, item) else { continue };
        let Some(it) = store::item(k.id, k.rev, &k.text) else { continue };
        let Some(o) = it.occ(&day) else { continue };
        let e = &it.events[o.which];
        if e.done == 0 {
            out.push(Bell { item, cal: k.cal, day, mins, at: again, start: o.start, end: o.end.at(), title: e.title.clone(), place: e.place.clone(), call: e.call(Some(it.comp(o.which))), task: e.task });
        }
    }
    out.sort_by_key(|b| b.at);
    // two reminders of the same thing that were both missed are one
    let mut late: Vec<Bell> = Vec::new();
    out.retain(|b| {
        if b.at > now {
            return true;
        }
        late.push(b.clone());
        false
    });
    let mut last: Vec<Bell> = Vec::new();
    for b in late {
        match last.iter_mut().find(|x| x.item == b.item && x.day == b.day) {
            Some(x) => {
                store::ring(c, x.item, &x.day, x.mins, 0);
                *x = b;
            }
            None => last.push(b),
        }
    }
    last.extend(out);
    last
}

/// "in 10 minutes", "now", "tomorrow at 9:00", "today".
pub fn how_soon(b: &Bell, twelve: bool) -> String {
    let now = time::now();
    let today = time::today();
    let s = b.start.local();
    let day = |d: chrono::NaiveDate| match (d - today).num_days() {
        0 => "today".to_string(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        2..=6 => d.format("on %A").to_string(),
        _ => d.format("on %-d %B").to_string(),
    };
    if b.start.is_day() {
        return if b.task { format!("due {}", day(s.date())) } else { day(s.date()) };
    }
    let mins = (b.start.at() - now + 59).div_euclid(60);
    let hour = time::hour_words(s.time(), twelve);
    match mins {
        0 => "now".into(),
        1 => format!("in a minute, at {hour}"),
        60 => format!("in an hour, at {hour}"),
        2..=90 => format!("in {mins} minutes, at {hour}"),
        -240..0 if b.end > now => format!("since {hour}"),
        i64::MIN..0 => format!("at {hour}"),
        _ => format!("{} at {hour}", day(s.date())),
    }
}

/// "10 minutes before", "1 day before", "At the start".
pub fn before(m: i64, whole_day: bool) -> String {
    let of = |n: i64, w: &str| if n == 1 { format!("1 {w}") } else { format!("{n} {w}s") };
    if whole_day {
        // counted from midnight: 9 in the morning the day before is 15 hours
        let t = chrono::NaiveDateTime::default() + Duration::days(400) - Duration::minutes(m);
        let days = 400 - (t.date() - chrono::NaiveDateTime::default().date()).num_days();
        let h = t.format("%H:%M");
        return match days {
            0 => format!("That day at {h}"),
            1 => format!("The day before at {h}"),
            7 => format!("A week before at {h}"),
            n => format!("{n} days before at {h}"),
        };
    }
    match m {
        0 => "At the start".into(),
        m if m < 0 => format!("{} after the start", of(-m, "minute")),
        m if m % 10_080 == 0 => format!("{} before", of(m / 10_080, "week")),
        m if m % 1440 == 0 => format!("{} before", of(m / 1440, "day")),
        m if m % 60 == 0 => format!("{} before", of(m / 60, "hour")),
        m => format!("{} before", of(m, "minute")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::event::{Item, blank};
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn rings_once_and_says_whats_missed() {
        let dir = tempfile::tempdir().unwrap();
        store::TEST_DIR.with(|d| *d.borrow_mut() = Some(dir.path().into()));
        time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
        let t = |h, m| NaiveDate::from_ymd_opt(2027, 1, 5).unwrap().and_hms_opt(h, m, 0).unwrap();
        let set = |h, m| time::TEST_NOW.with(|n| n.set(Some(When::here(t(h, m)).at())));
        set(8, 0);
        let c = store::open().unwrap();
        let id = store::put_calendar(&c, &Cal { name: "Home".into(), shown: true, events: true, tasks: true, remind: true, ..Default::default() });
        let mut e = blank(When::here(t(9, 0)));
        (e.title, e.alarms) = ("Dentist".into(), vec![10, 60]);
        let it = store::add(&c, id, &Item::make(&e));
        let look = |to_h| upcoming(&c, &store::calendars(&c), &|_| vec![], When::here(t(to_h, 0)).at());
        assert_eq!(look(9).iter().map(|b| b.mins).collect::<Vec<_>>(), [60, 10]);
        // opened at 8:55: both were due, the nearer one is said
        set(8, 55);
        let b = look(9);
        assert_eq!((b.len(), b[0].mins, how_soon(&b[0], false).as_str()), (1, 10, "in 5 minutes, at 9:00"));
        // put off until 8:58
        store::ring(&c, it, "", 10, When::here(t(8, 58)).at());
        assert_eq!(look(9).iter().map(|b| b.at).collect::<Vec<_>>(), [When::here(t(8, 58)).at()]);
        store::ring(&c, it, "", 10, 0);
        assert!(look(9).is_empty());
        // long over: nothing is said any more
        set(12, 0);
        assert!(look(13).is_empty());
    }

    #[test]
    fn words() {
        assert_eq!([before(0, false), before(90, false), before(120, false), before(1440, false), before(20_160, false)], ["At the start", "90 minutes before", "2 hours before", "1 day before", "2 weeks before"].map(String::from));
        assert_eq!([before(900, true), before(-540, true), before(0, true)], ["The day before at 09:00", "That day at 09:00", "That day at 00:00"].map(String::from));
    }
}

//! A page of the calendar, for any view and day: Kotlin keeps those beside the one you
//! see ready for a swipe, so it asks for each by itself. What's on it is worked out by
//! the desktop's own functions (`room`).

use crate::calendar::{prefs, room, time, views};
use chrono::{Datelike, Duration, NaiveDate};
use serde_json::{Map, Value, json};
use slint::Shown;

fn list<T: Shown>(v: &[T]) -> Value {
    v.iter().map(Shown::json).collect()
}

fn key(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub fn day(k: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(k, "%Y-%m-%d").ok()
}

/// `lines`: how many things a day of the month has room for. `least`: the shortest a slip
/// is drawn, in hours.
pub fn page(view: &str, on: NaiveDate, lines: usize, least: f32) -> Value {
    let p = prefs::get();
    let (first, days) = match view {
        // a month of the list; the one it is begins today
        "agenda" => {
            let end = time::month_end(on);
            (on, (end - on).num_days() + 1)
        }
        _ => room::range(view, on, &p, 0),
    };
    let slots = room::slots_on(first, days);
    let (title, year) = if view == "agenda" { (on.format("%B").to_string(), on.year().to_string()) } else { room::title_words(view, on, first, days) };
    let of = room::season_day(view, on, first, days);
    let (season, happening) = tubcal_core::season::of(of.month(), of.day());
    let mut m = Map::new();
    let mut put = |k: &str, v: Value| m.insert(k.into(), v);
    put("view", json!(view));
    put("on", json!(key(on)));
    put("first", json!(key(first)));
    put("last", json!(key(first + Duration::days(days - 1))));
    put("title", json!(title));
    put("year", json!(year));
    put("season", json!(season));
    put("happening", json!(happening));
    put("art", json!(of.month()));
    match view {
        "month" => {
            put("heads", list(&room::week_heads(first)));
            let weeks = room::weeks_of(&slots, on, first, days / 7, lines, &p);
            put("weeks", weeks.iter().map(|(n, d, s, more)| json!({ "number": if p.numbers { n.as_str() } else { "" }, "days": list(d), "slips": list(s), "more": more })).collect());
        }
        "year" => {
            let far = NaiveDate::MIN;
            put("months", (1..=12).filter_map(|k| NaiveDate::from_ymd_opt(on.year(), k, 1)).map(|d| room::small_month(d, &slots, (far, far), &p).json()).collect());
        }
        "agenda" => _ = put("list", list(&room::day_lines(&slots, first, days, &p))),
        _ => {
            let h = room::hours_of(&slots, first, days as usize, least, &p);
            put("days", list(&h.days));
            put("bars", list(&h.bars));
            put("bar_lines", json!(h.bar_lines));
            put("slips", list(&h.slips));
            put("heads", list(&room::hour_heads(&p)));
            put("clocks", room::other_clocks(first, &p).iter().map(|(town, hours)| json!({ "town": town.as_str(), "hours": list(hours) })).collect());
            put("here", json!(time::town(time::here())));
            put("begin", json!(p.begin));
            put("till", json!(p.till));
        }
    }
    m.into()
}

/// One day's things, in their order, and what the almanac says of it.
pub fn one(d: NaiveDate) -> Value {
    let p = prefs::get();
    let slots = room::slots_on(d, 1);
    let (s, h) = tubcal_core::season::of(d.month(), d.day());
    json!({
        "key": key(d), "title": views::day_words(d, true), "season": s, "happening": h,
        "slips": room::day_lines(&slots, d, 1, &p).iter().filter(|l| l.kind == "slip").map(|l| l.slip.json()).collect::<Value>(),
    })
}

/// A small month to choose a day from, with what's on.
pub fn small(d: NaiveDate, chosen: Option<NaiveDate>) -> Value {
    let p = prefs::get();
    let (a, _) = views::month_weeks(d, p.week);
    let far = NaiveDate::MIN;
    room::small_month(d, &room::slots_on(a, 42), chosen.map_or((far, far), |c| (c, c)), &p).json()
}

/// When something is, to be moved by hand. Nothing for what can't be: a whole day, a
/// task, or what its calendar doesn't let change.
pub fn times(key: &str) -> Value {
    let Some(f) = room::found(key).filter(|f| !f.cal.fixed) else { return Value::Null };
    let Some(o) = f.occ.as_ref().filter(|o| !o.start.is_day() && !f.event().task) else { return Value::Null };
    let w = |t: chrono::NaiveDateTime| t.format("%Y-%m-%dT%H:%M").to_string();
    json!({ "from": w(o.start.local()), "to": w(o.end.local()) })
}

/// What the pages go by, for Kotlin to count them.
pub fn set() -> Value {
    let p = prefs::get();
    json!({ "what": "set", "week": p.week, "twelve": p.twelve, "long": p.long, "days": p.days })
}

/// What fits some words, for the search in every room.
pub fn find(words: &str) -> Value {
    let p = prefs::get();
    let (ahead, past, open) = room::look_for(words);
    let mut out: Vec<Value> = ahead
        .iter()
        .chain(&past)
        .take(10)
        .map(|s| json!({ "key": s.key(), "title": room::title_of(s), "note": views::when_words(s.from, s.to, s.whole, p.twelve, true), "ahead": s.to >= time::local(time::now()) }))
        .collect();
    out.extend(open.iter().take(3).map(|s| json!({ "key": s.id.as_str(), "title": s.title.as_str(), "note": "Task", "ahead": true })));
    out.into()
}

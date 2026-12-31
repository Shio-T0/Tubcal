//! Outlook and Microsoft 365, over Microsoft Graph (v1.0). Graph can't say what
//! changed in a calendar as a whole, only between two dates. So a look asks for what
//! was changed since the last one, and for the numbers of everything there is to
//! find what's gone.

use super::super::event::{Answer, Event, Item, State, plain, same};
use super::super::ics::{self, Comp, Prop};
use super::super::net::{Auth, Res, Trouble, away, check, place, send};
use super::super::rule::{Freq, Nth, Rule};
use super::super::store::{self, Account, Cal, Kept, Sync};
use super::super::time::{self, When, Zone, zone_named};
use super::super::tint;
use super::google::{enc, main_as};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Weekday};
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub struct Graph {
    pub a: Account,
    pub token: String,
}

const FIELDS: &str = "id,iCalUId,changeKey,subject,body,start,end,originalStartTimeZone,isAllDay,location,recurrence,type,seriesMasterId,originalStart,isCancelled,isOrganizer,organizer,attendees,showAs,sensitivity,isReminderOn,reminderMinutesBeforeStart,onlineMeeting,onlineMeetingUrl,webLink,lastModifiedDateTime,responseStatus,cancelledOccurrences";
const DAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Mon),
    ("tuesday", Weekday::Tue),
    ("wednesday", Weekday::Wed),
    ("thursday", Weekday::Thu),
    ("friday", Weekday::Fri),
    ("saturday", Weekday::Sat),
    ("sunday", Weekday::Sun),
];
const ORDER: [(&str, i32); 5] = [("first", 1), ("second", 2), ("third", 3), ("fourth", 4), ("last", -1)];

fn ask(token: &str, method: &str, path: &str, tag: &str, body: Option<&Value>) -> Res<Value> {
    let base = format!("{}/v1.0", place("TUBCAL_GRAPH_AT", "https://graph.microsoft.com"));
    let url = if path.starts_with("https://") || path.starts_with("http://") {
        // the next page's whole address: only ever the same server's
        if !path.starts_with(&base) {
            return Err(away("Microsoft sent Tubcal on to another server."));
        }
        path.to_string()
    } else {
        format!("{base}{path}")
    };
    let mut heads = vec![("Accept", "application/json"), ("Prefer", "outlook.body-content-type=\"text\", IdType=\"ImmutableId\"")];
    if body.is_some() {
        heads.push(("Content-Type", "application/json"));
    }
    if !tag.is_empty() {
        heads.push(("If-Match", tag));
    }
    let text = body.map(Value::to_string).unwrap_or_default();
    Ok(check(send(method, &url, &Auth::Bearer(token), &heads, text.as_bytes())?, "Microsoft")?.json())
}

pub fn meet(a: &mut Account) -> Res<()> {
    let token = super::super::oauth::access(a)?;
    let v = ask(&token, "GET", "/me?$select=mail,userPrincipalName", "", None)?;
    let mail = v["mail"].as_str().or_else(|| v["userPrincipalName"].as_str()).unwrap_or("").to_lowercase();
    if !mail.is_empty() {
        a.login = mail;
    }
    a.mine = [v["mail"].as_str(), v["userPrincipalName"].as_str()].into_iter().flatten().map(str::to_lowercase).filter(|m| m.contains('@')).collect();
    a.mine.dedup();
    a.sends = true;
    Ok(())
}

fn naive(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s.trim_end_matches('Z').split('.').next()?, "%Y-%m-%dT%H:%M:%S").ok()
}

/// Times come in UTC, with the zone they were written in beside them.
fn when(v: &Value, zone: &str, day: bool) -> Option<When> {
    let t = naive(v["dateTime"].as_str()?)?;
    if day {
        return Some(When::Day(t.date()));
    }
    let from = v["timeZone"].as_str().and_then(zone_named).unwrap_or(chrono_tz::Tz::UTC);
    let at = time::moment(t, from);
    Some(match zone_named(zone) {
        Some(z) => When::At(time::clock(at, z), Zone::Named(z)),
        None => When::At(time::clock(at, chrono_tz::Tz::UTC), Zone::Utc),
    })
}

fn when_json(w: &When) -> Value {
    let (t, zone) = match w {
        When::Day(d) => (d.and_time(chrono::NaiveTime::MIN), "UTC".to_string()),
        When::At(t, Zone::Utc) => (*t, "UTC".into()),
        When::At(t, Zone::Named(z)) => (*t, z.name().into()),
        When::At(t, Zone::Floating) => (*t, time::here().name().into()),
    };
    json!({ "dateTime": t.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": zone })
}

fn read_rule(v: &Value) -> Option<Rule> {
    let p = &v["pattern"];
    let r = &v["range"];
    let days: Vec<Weekday> = p["daysOfWeek"].as_array().into_iter().flatten().filter_map(|d| DAYS.iter().find(|(n, _)| d.as_str().is_some_and(|d| d.eq_ignore_ascii_case(n))).map(|(_, w)| *w)).collect();
    let nth = ORDER.iter().find(|(n, _)| p["index"].as_str().is_some_and(|i| i.eq_ignore_ascii_case(n))).map_or(1, |(_, n)| *n);
    let every = p["interval"].as_u64().unwrap_or(1).clamp(1, 999) as u32;
    let kind = p["type"].as_str()?;
    let mut out = Rule::new(match kind {
        "daily" => Freq::Daily,
        "weekly" => Freq::Weekly,
        "absoluteMonthly" | "relativeMonthly" => Freq::Monthly,
        "absoluteYearly" | "relativeYearly" => Freq::Yearly,
        _ => return None,
    });
    out.every = every;
    match kind {
        "weekly" => {
            out.days = days.iter().map(|d| Nth { n: 0, day: *d }).collect();
            if let Some((_, w)) = DAYS.iter().find(|(n, _)| p["firstDayOfWeek"].as_str().is_some_and(|f| f.eq_ignore_ascii_case(n))) {
                out.week_from = *w;
            }
        }
        "relativeMonthly" | "relativeYearly" => {
            if let [d] = days.as_slice() {
                out.days = vec![Nth { n: nth, day: *d }];
            } else {
                out.days = days.iter().map(|d| Nth { n: 0, day: *d }).collect();
                out.picks = vec![nth];
            }
        }
        "absoluteMonthly" | "absoluteYearly" => out.month_days = p["dayOfMonth"].as_i64().filter(|d| (1..=31).contains(d)).map(|d| vec![d as i32]).unwrap_or_default(),
        _ => {}
    }
    if out.freq == Freq::Yearly {
        out.months = p["month"].as_u64().filter(|m| (1..=12).contains(m)).map(|m| vec![m as u32]).unwrap_or_default();
    }
    match r["type"].as_str() {
        Some("endDate") => {
            out.until = r["endDate"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).and_then(|d| d.and_hms_opt(23, 59, 59));
        }
        Some("numbered") => out.count = r["numberOfOccurrences"].as_u64().map(|n| n as u32),
        _ => {}
    }
    Some(out)
}

/// The rule in Outlook's words. It doesn't have all of iCalendar's.
fn rule_json(r: &Rule, start: &When) -> Res<Value> {
    let no = || Trouble::Refused("Outlook can't repeat an event like that.".into());
    let day = |d: Weekday| DAYS[d.num_days_from_monday() as usize].0;
    let s = start.naive();
    if !r.year_days.is_empty() || !r.weeks.is_empty() || !r.hours.is_empty() || !r.minutes.is_empty() || !r.seconds.is_empty() || r.month_days.len() > 1 || r.picks.len() > 1 {
        return Err(no());
    }
    let mut p = json!({ "interval": r.every });
    let nth = |n: i32| ORDER.iter().find(|(_, x)| *x == n).map(|(w, _)| *w);
    match r.freq {
        Freq::Daily if r.days.is_empty() && r.months.is_empty() && r.month_days.is_empty() => p["type"] = json!("daily"),
        Freq::Weekly if r.months.is_empty() && r.picks.is_empty() => {
            p["type"] = json!("weekly");
            p["firstDayOfWeek"] = json!(day(r.week_from));
            p["daysOfWeek"] = if r.days.is_empty() { json!([day(s.weekday())]) } else { json!(r.days.iter().map(|d| day(d.day)).collect::<Vec<_>>()) };
        }
        Freq::Monthly | Freq::Yearly => {
            let year = r.freq == Freq::Yearly;
            if !year && !r.months.is_empty() || r.months.len() > 1 {
                return Err(no());
            }
            let of = |a: &str, b: &str| if year { b.to_string() } else { a.to_string() };
            if r.days.is_empty() {
                match r.month_days.first().copied().unwrap_or(s.day() as i32) {
                    d if d > 0 => {
                        p["type"] = json!(of("absoluteMonthly", "absoluteYearly"));
                        p["dayOfMonth"] = json!(d);
                    }
                    -1 => {
                        p["type"] = json!(of("relativeMonthly", "relativeYearly"));
                        p["daysOfWeek"] = json!(DAYS.iter().map(|(n, _)| n).collect::<Vec<_>>());
                        p["index"] = json!("last");
                    }
                    _ => return Err(no()),
                }
            } else {
                let n = match (r.days.as_slice(), r.picks.as_slice()) {
                    ([d], []) if d.n != 0 => d.n,
                    (ds, [n]) if ds.iter().all(|d| d.n == 0) => *n,
                    _ => return Err(no()),
                };
                p["type"] = json!(of("relativeMonthly", "relativeYearly"));
                p["daysOfWeek"] = json!(r.days.iter().map(|d| day(d.day)).collect::<Vec<_>>());
                p["index"] = json!(nth(n).ok_or_else(no)?);
            }
            if year {
                p["month"] = json!(r.months.first().copied().unwrap_or(s.month()));
            }
        }
        _ => return Err(no()),
    }
    let mut g = json!({ "startDate": s.format("%Y-%m-%d").to_string() });
    if let Zone::Named(z) = start.zone() {
        g["recurrenceTimeZone"] = json!(z.name());
    }
    if let Some(n) = r.count {
        g["type"] = json!("numbered");
        g["numberOfOccurrences"] = json!(n);
    } else if let Some(u) = r.until {
        g["type"] = json!("endDate");
        g["endDate"] = json!(u.format("%Y-%m-%d").to_string());
    } else {
        g["type"] = json!("noEnd");
    }
    Ok(json!({ "pattern": p, "range": g }))
}

fn to_comp(v: &Value, rid: Option<When>) -> Option<Comp> {
    let t = |k: &str| v[k].as_str().unwrap_or("");
    let day = v["isAllDay"] == true;
    let zone = v["recurrence"]["range"]["recurrenceTimeZone"].as_str().filter(|z| !z.is_empty()).unwrap_or(t("originalStartTimeZone"));
    let mut c = Comp::new("VEVENT");
    c.set(Prop::words("UID", v["iCalUId"].as_str().or_else(|| v["id"].as_str())?));
    let start = when(&v["start"], zone, day)?;
    c.set(Prop::of_when("DTSTART", &start));
    if let Some(e) = when(&v["end"], zone, day) {
        c.set(Prop::of_when("DTEND", &e));
    }
    if let Some(r) = rid {
        c.set(Prop::of_when("RECURRENCE-ID", &r));
    }
    if let Some(r) = read_rule(&v["recurrence"]) {
        // written by way of the event, which puts its end in UTC
        let mut e = Event { start: Some(start), end: Some(start), ..Default::default() };
        let w = e.clone();
        e.rule = Some(r);
        let mut one = Comp::default();
        e.write(&mut one, Some(&w));
        c.props.extend(one.prop("RRULE").cloned());
    }
    c.set(Prop::words("SUMMARY", if t("subject").is_empty() && t("sensitivity") == "private" { "Busy" } else { t("subject") }));
    c.set(Prop::words("LOCATION", v["location"]["displayName"].as_str().unwrap_or("")));
    let body = v["body"]["content"].as_str().unwrap_or("");
    c.set(Prop::words("DESCRIPTION", if v["body"]["contentType"] == "html" { plain(body) } else { body.replace("\r\n", "\n") }.trim()));
    if matches!(t("showAs"), "free" | "workingElsewhere") {
        c.set(Prop::new("TRANSP", "TRANSPARENT"));
    }
    if t("showAs") == "tentative" {
        c.set(Prop::new("STATUS", "TENTATIVE"));
    }
    if v["isCancelled"] == true {
        c.set(Prop::new("STATUS", "CANCELLED"));
    }
    if matches!(t("sensitivity"), "private" | "confidential") {
        c.set(Prop::new("CLASS", "PRIVATE"));
    }
    let person = |name: &str, p: &Value| {
        let mut out = Prop::new(name, format!("mailto:{}", p["emailAddress"]["address"].as_str().unwrap_or("").replace(char::is_whitespace, "")));
        if let Some(n) = p["emailAddress"]["name"].as_str().filter(|n| !n.is_empty()) {
            out = out.with("CN", n);
        }
        out
    };
    let guests: Vec<&Value> = v["attendees"].as_array().into_iter().flatten().filter(|a| a["type"] != "resource").collect();
    if !guests.is_empty() {
        c.set(person("ORGANIZER", &v["organizer"]));
    }
    for g in guests {
        let answer = answer_of(g["status"]["response"].as_str().unwrap_or(""));
        c.props.push(person("ATTENDEE", g).with("PARTSTAT", answer.code()).with("ROLE", if g["type"] == "optional" { "OPT-PARTICIPANT" } else { "REQ-PARTICIPANT" }));
    }
    c.set(Prop::new("X-MICROSOFT-SKYPETEAMSMEETINGURL", v["onlineMeeting"]["joinUrl"].as_str().unwrap_or(t("onlineMeetingUrl"))));
    if v["isReminderOn"] == true {
        let mut a = Comp::new("VALARM");
        a.props = vec![Prop::new("ACTION", "DISPLAY"), Prop::words("DESCRIPTION", "Reminder"), Prop::new("TRIGGER", ics::write_length(-v["reminderMinutesBeforeStart"].as_i64().unwrap_or(15) * 60))];
        c.comps.push(a);
    }
    if let Some(at) = naive(t("lastModifiedDateTime")) {
        c.set(Prop::new("LAST-MODIFIED", at.format("%Y%m%dT%H%M%SZ").to_string()));
        c.set(Prop::new("DTSTAMP", at.format("%Y%m%dT%H%M%SZ").to_string()));
    }
    c.set(Prop::new("X-TUBCAL-ID", t("id")));
    c.set(Prop::new("X-TUBCAL-ID-TAG", t("@odata.etag")));
    Some(c)
}

fn answer_of(s: &str) -> Answer {
    match s {
        "accepted" | "organizer" => Answer::Yes,
        "tentativelyAccepted" => Answer::Maybe,
        "declined" => Answer::No,
        _ => Answer::Waiting,
    }
}

/// An event with the days that differ and the ones left out.
fn to_item(v: &Value) -> Option<Item> {
    let mut main = to_comp(v, None)?;
    let zone = main.prop("DTSTART").and_then(Prop::when)?;
    let mut tree = Comp::calendar();
    let mut days = Vec::new();
    for x in v["exceptionOccurrences"].as_array().into_iter().flatten() {
        let at = x["originalStart"].as_str().and_then(naive).or_else(|| naive(x["start"]["dateTime"].as_str().unwrap_or("")))?;
        let rid = if zone.is_day() { When::Day(at.date()) } else { zone.at_moment(at.and_utc().timestamp()) };
        if let Some(mut c) = to_comp(x, Some(rid)) {
            if let Some(u) = main.prop("UID").cloned() {
                c.set(u);
            }
            days.push(c);
        }
    }
    // "OID.<number>.2026-10-12": the day, on the event's own clock
    for x in v["cancelledOccurrences"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some(d) = x.rsplit('.').next().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
            main.props.push(Prop::of_when("EXDATE", &zone.with(d.and_time(zone.naive().time()))));
        }
    }
    tree.comps.push(main);
    tree.comps.append(&mut days);
    Item::of(tree.with_zones())
}

fn to_json(e: &Event, was: Option<&Event>, comp: &Comp, mine: &[String]) -> Res<Map<String, Value>> {
    let new = Event::default();
    let w = was.unwrap_or(&new);
    let all = was.is_none();
    let mut m = Map::new();
    if (all || e.start != w.start || e.end != w.end)
        && let Some(s) = &e.start
    {
        m.insert("start".into(), when_json(s));
        m.insert("end".into(), when_json(&e.end.unwrap_or(*s)));
        m.insert("isAllDay".into(), json!(s.is_day()));
    }
    if e.title != w.title {
        m.insert("subject".into(), json!(e.title));
    }
    if e.place != w.place {
        m.insert("location".into(), json!({ "displayName": e.place }));
    }
    if e.notes != w.notes {
        m.insert("body".into(), json!({ "contentType": "text", "content": e.notes }));
    }
    if e.rid.is_none() && (e.rule != w.rule || e.rule.is_some() && e.start != w.start) {
        m.insert("recurrence".into(), match (&e.rule, &e.start) {
            (Some(r), Some(s)) => rule_json(r, s)?,
            _ => Value::Null,
        });
    }
    if e.free != w.free || e.state != w.state {
        m.insert("showAs".into(), json!(if e.free { "free" } else if e.state == State::Maybe { "tentative" } else { "busy" }));
    }
    if e.private != w.private {
        m.insert("sensitivity".into(), json!(if e.private { "private" } else { "normal" }));
    }
    let others = |e: &Event| e.guests.iter().filter(|g| !mine.iter().any(|x| g.is(x))).map(|g| (g.email.to_lowercase(), g.name.clone(), g.optional)).collect::<Vec<_>>();
    if others(e) != others(w) {
        m.insert(
            "attendees".into(),
            json!(others(e).into_iter().filter(|g| !g.0.is_empty()).map(|(a, n, o)| json!({ "emailAddress": { "address": a, "name": n }, "type": if o { "optional" } else { "required" } })).collect::<Vec<_>>()),
        );
    }
    if all || e.alarms != w.alarms {
        // Outlook has one
        m.insert("isReminderOn".into(), json!(!e.alarms.is_empty()));
        if let Some(n) = e.alarms.iter().filter(|n| **n >= 0).min() {
            m.insert("reminderMinutesBeforeStart".into(), json!(n));
        }
    }
    if comp.prop("X-TUBCAL-MEET").is_some() {
        m.insert("isOnlineMeeting".into(), json!(true));
    }
    Ok(m)
}

impl Graph {
    fn ask(&self, method: &str, path: &str, tag: &str, body: Option<&Value>) -> Res<Value> {
        ask(&self.token, method, path, tag, body)
    }

    /// Its number there, by the name it goes by among everybody. Outlook writes a name it
    /// didn't give itself in a form of its own ([MS-OXCICAL], UID).
    fn known(&self, uid: &str) -> Res<Option<String>> {
        let mut own = b"\x04\0\0\0\x82\0\xe0\0\x74\xc5\xb7\x10\x1a\x82\xe0\x08".to_vec();
        own.extend([0; 20]);
        own.extend((uid.len() as u32 + 13).to_le_bytes());
        own.extend(b"vCal-Uid\x01\0\0\0");
        own.extend(uid.as_bytes());
        own.push(0);
        for name in [uid.replace('\'', "''"), own.iter().map(|b| format!("{b:02X}")).collect()] {
            match self.ask("GET", &format!("/me/events?$select=id&$filter={}", enc(&format!("iCalUId eq '{name}'"))), "", None) {
                Ok(v) => {
                    if let Some(id) = v["value"][0]["id"].as_str() {
                        return Ok(Some(id.into()));
                    }
                }
                Err(Trouble::Refused(_) | Trouble::Gone) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    fn pages(&self, first: String, mut each: impl FnMut(&Value) -> Res<()>) -> Res<()> {
        let mut at = first;
        for _ in 0..400 {
            let v = self.ask("GET", &at, "", None)?;
            for x in v["value"].as_array().into_iter().flatten() {
                each(x)?;
            }
            match v["@odata.nextLink"].as_str() {
                Some(n) => at = n.to_string(),
                None => return Ok(()),
            }
        }
        Err(away("Microsoft's list has no end."))
    }

    /// One event; a repeating one with its different days.
    fn whole(&self, id: &str) -> Res<Item> {
        let v = self.ask("GET", &format!("/me/events/{id}?$select={FIELDS}&$expand=exceptionOccurrences($select={FIELDS})"), "", None)?;
        to_item(&v).ok_or_else(|| away("Microsoft's copy can't be read."))
    }

    fn day(&self, id: &str, rid: &When) -> Res<String> {
        let f = |t: i64| DateTime::from_timestamp(t, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%S").to_string();
        let at = rid.at_in(chrono_tz::Tz::UTC);
        let v = self.ask("GET", &format!("/me/events/{id}/instances?startDateTime={}&endDateTime={}&$select=id,start,originalStart&$top=100", f(at - 36 * 3600), f(at + 36 * 3600)), "", None)?;
        let same_day = |x: &Value| {
            let t = x["originalStart"].as_str().and_then(naive).or_else(|| naive(x["start"]["dateTime"].as_str().unwrap_or("")));
            t.is_some_and(|t| if rid.is_day() { t.date() == rid.naive().date() } else { t.and_utc().timestamp() == at })
        };
        v["value"].as_array().into_iter().flatten().find(|x| same_day(x)).and_then(|x| x["id"].as_str()).map(str::to_string).ok_or(Trouble::Gone)
    }

    /// Your answer goes its own way: the one who asked is told.
    /// `tell`: whoever asked gets a mail from Outlook.
    fn answer(&self, id: &str, a: Answer, tell: bool) -> Res<()> {
        let verb = match a {
            Answer::Yes => "accept",
            Answer::Maybe => "tentativelyAccept",
            Answer::No => "decline",
            Answer::Waiting => return Ok(()),
        };
        self.ask("POST", &format!("/me/events/{id}/{verb}"), "", Some(&json!({ "sendResponse": tell }))).map(|_| ())
    }
}

impl super::Remote for Graph {
    fn calendars(&self) -> Res<Vec<Cal>> {
        let mut out = Vec::new();
        self.pages("/me/calendars?$top=100".into(), |x| {
            if let Some(id) = x["id"].as_str() {
                out.push((
                    x["isDefaultCalendar"] != true,
                    Cal {
                        remote: id.into(),
                        name: x["name"].as_str().unwrap_or("Calendar").into(),
                        their_tint: tint::near(x["hexColor"].as_str().filter(|h| !h.is_empty()).unwrap_or(match x["color"].as_str().unwrap_or("") {
                            "lightBlue" => "#5b83b4",
                            "lightGreen" => "#7f9a5a",
                            "lightOrange" => "#db8546",
                            "lightGray" => "#93908a",
                            "lightYellow" => "#d9a441",
                            "lightTeal" => "#5fa593",
                            "lightPink" => "#b8608a",
                            "lightBrown" => "#a2775c",
                            "lightRed" => "#d9694a",
                            _ => "",
                        })),
                        shown: true,
                        events: true,
                        tasks: false,
                        fixed: x["canEdit"] == false,
                        remind: true,
                        usual: vec![15],
                        ..Default::default()
                    },
                ));
            }
            Ok(())
        })?;
        out.sort_by_key(|(d, _)| *d);
        Ok(out.into_iter().map(|(_, c)| c).collect())
    }

    fn look(&self, c: &Connection, cal: &Cal, seen: i64) -> Res<String> {
        let at = format!("/me/calendars/{}/events", cal.remote);
        let now = DateTime::from_timestamp(time::now() - 120, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let whole = cal.token.is_empty();
        let filter = if whole { String::new() } else { format!("&$filter=lastModifiedDateTime%20ge%20{}", cal.token) };
        let mut rows: Vec<Value> = Vec::new();
        self.pages(format!("{at}?$select={FIELDS}&$top=200{filter}"), |x| {
            rows.push(x.clone());
            Ok(())
        })?;
        let mut items = Vec::new();
        for v in rows {
            let Some(id) = v["id"].as_str() else { continue };
            // the days that differ come only with the event asked for by itself
            let it = if v["type"] == "seriesMaster" { self.whole(id) } else { to_item(&v).ok_or(Trouble::Gone) };
            match it {
                Ok(it) => items.push((id.to_string(), it)),
                Err(Trouble::Gone) => {}
                Err(e) => return Err(e),
            }
        }
        let mut there: HashSet<String> = HashSet::new();
        self.pages(format!("{at}?$select=id&$top=999"), |x| {
            there.extend(x["id"].as_str().map(str::to_string));
            Ok(())
        })?;
        let tx = c.unchecked_transaction().map_err(|_| away("The calendar's file is busy."))?;
        for (id, it) in items {
            let it = store::with_ours(&tx, cal.id, &id, it, false);
            store::take(&tx, cal.id, &id, &it.comp(0).text("X-TUBCAL-ID-TAG"), &it, seen);
        }
        for id in store::tags(&tx, cal.id).keys().filter(|k| !there.contains(*k)) {
            store::drop_remote(&tx, cal.id, id);
        }
        tx.commit().map_err(|_| away("The calendar couldn't be written down."))?;
        Ok(now)
    }

    fn send(&self, c: &Connection, cal: &Cal, k: &Kept) -> Res<()> {
        if k.state == Sync::Gone {
            return match self.ask("DELETE", &format!("/me/events/{}", k.remote), "", None) {
                Ok(_) | Err(Trouble::Gone) => {
                    store::remove(c, k.id);
                    Ok(())
                }
                Err(e) => Err(e),
            };
        }
        let old = Item::read(&k.base);
        let it = Item::read(&k.text).ok_or_else(|| Trouble::Refused("It can't be read any more.".into()))?;
        let mine = &self.a.mine;
        let my = |e: &Event| store::my_answer(e, mine);
        let mut id = k.remote.clone();
        // Outlook makes whoever puts an event in the one who asks, and writes to everybody in
        // it: what's somebody else's or came out of a file goes there without its people
        let name = if id.is_empty() { it.quiet(mine) } else { it.copied() };
        if let Some(n) = name.clone().filter(|_| id.is_empty())
            && let Some(there) = self.known(&n)?
        {
            // unless the mail that asked you came there too: then Outlook has it already
            id = there;
            let theirs = self.whole(&id)?;
            let yours = |e: &Event| e.host.as_ref().is_some_and(|h| mine.iter().any(|m| h.is(m)));
            let now = match it.main().and_then(my) {
                Some(a) if a != Answer::Waiting && theirs.main().is_some_and(|t| my(t) != Some(a) && !yours(t)) => {
                    self.answer(&id, a, false)?;
                    self.whole(&id)
                }
                _ => Ok(theirs),
            };
            let now = match now {
                Ok(now) => store::carry(&it, now, false),
                // Outlook takes out what you say no to
                Err(Trouble::Gone) => {
                    store::remove(c, k.id);
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            store::sent(c, k, &id, &now.comp(0).text("X-TUBCAL-ID-TAG"), &now);
            return Ok(());
        }
        let bare = name.is_some();
        let only = |mut body: Map<String, Value>| {
            if bare {
                body.remove("attendees");
            }
            body
        };
        if let Some(e) = it.main() {
            let was = old.as_ref().and_then(Item::main);
            if id.is_empty() {
                let mut body = only(to_json(e, None, it.comp(0), mine)?);
                body.insert("transactionId".into(), json!(k.uid));
                let v = self.ask("POST", &format!("/me/calendars/{}/events", cal.remote), "", Some(&Value::Object(body)))?;
                id = v["id"].as_str().unwrap_or("").to_string();
                if id.is_empty() {
                    return Err(away("Microsoft gave no number for the event."));
                }
            } else {
                let body = only(to_json(e, was, it.comp(0), mine)?);
                if !body.is_empty() {
                    match self.ask("PATCH", &format!("/me/events/{id}"), &k.etag, Some(&Value::Object(body))) {
                        Err(Trouble::Changed) => {
                            let theirs = store::with_ours(c, cal.id, &id, self.whole(&id)?, false);
                            store::take(c, cal.id, &id, &theirs.comp(0).text("X-TUBCAL-ID-TAG"), &theirs, 0);
                            return Err(Trouble::Changed);
                        }
                        Err(Trouble::Gone) => {
                            store::drop_remote(c, cal.id, &id);
                            return Err(Trouble::Changed);
                        }
                        r => r?,
                    };
                }
                if let (Some(now), Some(w)) = (my(e), was)
                    && Some(now) != my(w)
                    && !bare
                {
                    self.answer(&id, now, true)?;
                }
            }
        }
        let before = old.as_ref().and_then(Item::main);
        for (i, e) in it.events.iter().enumerate() {
            let Some(rid) = &e.rid else { continue };
            let was = old.as_ref().and_then(|o| o.events.iter().find(|x| x.rid.as_ref().is_some_and(|r| same(r, rid))));
            let like = main_as(&it, rid);
            let was = was.or(like.as_ref());
            let body = only(to_json(e, was, it.comp(i), mine)?);
            let answer = my(e).filter(|a| !bare && was.is_some_and(|w| my(w) != Some(*a)));
            if body.is_empty() && answer.is_none() {
                continue;
            }
            let day = self.day(&id, rid)?;
            if !body.is_empty() {
                self.ask("PATCH", &format!("/me/events/{day}"), "", Some(&Value::Object(body)))?;
            }
            if let Some(a) = answer {
                self.answer(&day, a, true)?;
            }
        }
        if let Some(m) = it.main().filter(|m| m.repeats()) {
            for x in m.except.iter().filter(|x| before.is_none_or(|b| !b.except.iter().any(|y| same(x, y)))) {
                match self.day(&id, x).and_then(|d| self.ask("DELETE", &format!("/me/events/{d}"), "", None)) {
                    Ok(_) | Err(Trouble::Gone) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        // its colour is only Tubcal's: Outlook has nothing of the kind
        let it = name.map_or(it.clone(), |n| it.as_copy(&n));
        let now = match self.whole(&id) {
            Err(Trouble::Gone) if it.main().and_then(my) == Some(Answer::No) => {
                store::remove(c, k.id);
                return Ok(());
            }
            r => store::carry(&it, store::with_people(&it, r?), false),
        };
        let tag = now.comp(0).text("X-TUBCAL-ID-TAG");
        store::sent(c, k, &id, &tag, &now);
        Ok(())
    }
}

/// How far a look goes, for the ones that go by dates.
pub fn around(back: i64, on: i64) -> (NaiveDateTime, NaiveDateTime) {
    let now = time::clock(time::now(), chrono_tz::Tz::UTC);
    (now - Duration::days(back), now + Duration::days(on))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn master() -> Value {
        json!({ "id": "M", "@odata.etag": "W/\"1\"", "iCalUId": "040", "subject": "Stand-up", "type": "seriesMaster", "isAllDay": false, "originalStartTimeZone": "GMT Standard Time",
            "start": { "dateTime": "2026-10-05T08:00:00.0000000", "timeZone": "UTC" }, "end": { "dateTime": "2026-10-05T08:15:00.0000000", "timeZone": "UTC" },
            "body": { "contentType": "text", "content": "Short\r\none" }, "showAs": "busy", "isReminderOn": true, "reminderMinutesBeforeStart": 5,
            "recurrence": { "pattern": { "type": "weekly", "interval": 2, "daysOfWeek": ["monday", "wednesday"], "firstDayOfWeek": "sunday" }, "range": { "type": "endDate", "startDate": "2026-10-05", "endDate": "2026-12-31", "recurrenceTimeZone": "GMT Standard Time" } },
            "cancelledOccurrences": ["OID.M.2026-10-19"],
            "exceptionOccurrences": [{ "id": "X", "iCalUId": "041", "subject": "Stand-up, long", "isAllDay": false, "originalStart": "2026-10-07T08:00:00Z", "originalStartTimeZone": "GMT Standard Time",
                "start": { "dateTime": "2026-10-07T09:00:00.0000000", "timeZone": "UTC" }, "end": { "dateTime": "2026-10-07T10:00:00.0000000", "timeZone": "UTC" } }] })
    }

    #[test]
    fn a_series_with_its_days() {
        time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__London)));
        let it = to_item(&master()).unwrap();
        let day = |d| NaiveDate::from_ymd_opt(2026, 10, d).unwrap();
        let all: Vec<String> = it.occs(time::day_start(day(1)), time::day_start(day(30))).iter().map(|o| format!("{} {}", o.start.local().format("%d %H:%M"), it.events[o.which].title)).collect();
        assert_eq!(all, ["05 09:00 Stand-up", "07 10:00 Stand-up, long", "21 09:00 Stand-up"]);
        assert_eq!((it.events[0].notes.as_str(), it.events[0].alarms.as_slice()), ("Short\none", &[5i64][..]));
        // the clocks change on the 25th, nine o'clock stays
        let nov = it.occs(time::day_start(NaiveDate::from_ymd_opt(2026, 11, 2).unwrap()), time::day_start(NaiveDate::from_ymd_opt(2026, 11, 3).unwrap()));
        assert_eq!(nov[0].start.local().format("%H:%M").to_string(), "09:00");
    }

    #[test]
    fn rules_there_and_back() {
        let s = When::At(naive("2026-10-05T09:00:00").unwrap(), Zone::Named(chrono_tz::Tz::Europe__Lisbon));
        for r in [
            "FREQ=DAILY;INTERVAL=3;COUNT=5",
            "FREQ=WEEKLY;BYDAY=MO,FR",
            "FREQ=MONTHLY;BYMONTHDAY=5",
            "FREQ=MONTHLY;BYDAY=-1MO",
            "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1",
            "FREQ=YEARLY;BYMONTH=10;BYMONTHDAY=5",
            "FREQ=YEARLY;BYMONTH=10;BYDAY=2TU",
        ] {
            assert_eq!(read_rule(&rule_json(&Rule::parse(r).unwrap(), &s).unwrap()).unwrap().text(), r);
        }
        assert!(rule_json(&Rule::parse("FREQ=MONTHLY;BYMONTHDAY=1,15").unwrap(), &s).is_err());
        // "the last day" is Outlook's last of any weekday
        assert_eq!(rule_json(&Rule::parse("FREQ=MONTHLY;BYMONTHDAY=-1").unwrap(), &s).unwrap()["pattern"]["index"], "last");
    }

    #[test]
    fn whole_days_and_guests() {
        let v = json!({ "id": "D", "iCalUId": "d", "subject": "Fair", "isAllDay": true, "start": { "dateTime": "2026-10-05T00:00:00.0000000", "timeZone": "UTC" }, "end": { "dateTime": "2026-10-07T00:00:00.0000000", "timeZone": "UTC" },
            "organizer": { "emailAddress": { "name": "Ann", "address": "ann@tubcal.test" } },
            "attendees": [{ "type": "required", "status": { "response": "none" }, "emailAddress": { "name": "Me", "address": "me@tubcal.test" } }] });
        let it = to_item(&v).unwrap();
        assert_eq!(it.events[0].length(), 2 * 86_400);
        assert_eq!(it.events[0].guests[0].answer, Answer::Waiting);
        // my own answer isn't a change to the list of guests
        let mine = ["me@tubcal.test".to_string()];
        let yes = it.answered(&mine, Answer::Yes, None);
        assert!(to_json(&yes.events[0], it.main(), yes.comp(0), &mine).unwrap().is_empty());
    }
}

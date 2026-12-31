//! Notion Calendar, through the server Notion runs for other programs (MCP,
//! mcp.notion.com). Notion Calendar shows other people's calendars (Google, Outlook,
//! iCloud) and Notion's own, and this reads and writes what's connected there. It
//! gives the events of a stretch of time, each day of a repeating one by itself.

use super::super::event::{Answer, Event, Item, State, plain};
use super::super::ics::{Comp, Prop};
use super::super::net::{Auth, Res, Trouble, away, check, place, send};
use super::super::store::{self, Account, Cal, Kept, Sync};
use super::super::time::{self, When, Zone, zone_named};
use super::graph::around;
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::cell::Cell;

/// How far back and on a look goes, in days.
const BACK: i64 = 45;
const ON: i64 = 370;
const VERSION: &str = "2025-06-18";

pub struct Notion {
    a: Account,
    token: String,
    session: String,
    n: Cell<u64>,
}

fn at() -> String {
    format!("{}/mcp", place("TUBCAL_NOTION_AT", "https://mcp.notion.com"))
}

/// The answer to a request: plain JSON, or a stream of events with it in one of them.
fn answer(text: &str, kind: &str, id: u64) -> Option<Value> {
    if !kind.contains("event-stream") {
        return serde_json::from_str(text).ok();
    }
    let mut data = String::new();
    for line in text.lines().chain([""]) {
        if let Some(d) = line.strip_prefix("data:") {
            data.push_str(d.strip_prefix(' ').unwrap_or(d));
            data.push('\n');
        } else if line.is_empty() && !data.is_empty() {
            if let Ok(v) = serde_json::from_str::<Value>(&data)
                && v["id"] == id
            {
                return Some(v);
            }
            data.clear();
        }
    }
    None
}

impl Notion {
    pub fn new(a: Account, token: String) -> Res<Notion> {
        let mut n = Notion { a, token, session: String::new(), n: Cell::new(1) };
        let hello = json!({ "protocolVersion": VERSION, "capabilities": {}, "clientInfo": { "name": "Tubcal", "version": env!("CARGO_PKG_VERSION") } });
        let (_, session) = n.post("initialize", hello, true)?;
        n.session = session;
        n.post("notifications/initialized", json!({}), false)?;
        Ok(n)
    }

    fn post(&self, method: &str, params: Value, wants: bool) -> Res<(Value, String)> {
        let id = self.n.get();
        self.n.set(id + 1);
        let mut body = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        if wants {
            body["id"] = json!(id);
        }
        let mut heads = vec![("Content-Type", "application/json"), ("Accept", "application/json, text/event-stream"), ("MCP-Protocol-Version", VERSION)];
        if !self.session.is_empty() {
            heads.push(("Mcp-Session-Id", &self.session));
        }
        let got = check(send("POST", &at(), &Auth::Bearer(&self.token), &heads, body.to_string().as_bytes())?, "Notion")?;
        let session = got.head("mcp-session-id").to_string();
        if !wants {
            return Ok((Value::Null, session));
        }
        let v = answer(&got.text(), got.head("content-type"), id).ok_or_else(|| away("Notion's answer can't be read."))?;
        if let Some(m) = v["error"]["message"].as_str() {
            return Err(Trouble::Refused(format!("Notion says: {}", super::super::net::short(m))));
        }
        Ok((v["result"].clone(), session))
    }

    /// One of Notion's tools, and what it gave.
    fn tool(&self, name: &str, args: Value) -> Res<Value> {
        let (r, _) = self.post("tools/call", json!({ "name": name, "arguments": args }), true)?;
        let text = r["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
        if r["isError"] == true {
            let said = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["message"].as_str().map(str::to_string)).unwrap_or(text);
            return Err(Trouble::Refused(format!("Notion says: {}", super::super::net::short(&said))));
        }
        if r["structuredContent"].is_object() {
            return Ok(r["structuredContent"].clone());
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

/// "account|calendar": Notion names a calendar by both.
fn both(remote: &str) -> Value {
    let (a, c) = remote.split_once('|').unwrap_or(("", remote));
    json!({ "accountId": a, "calendarId": c })
}

fn moment(v: &Value, day: bool) -> Option<When> {
    let s = v.as_str().or_else(|| v["dateTime"].as_str()).or_else(|| v["date"].as_str())?;
    if day || s.len() == 10 {
        return NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok().map(When::Day);
    }
    let zone = v["timeZone"].as_str().and_then(zone_named);
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        let z = zone.unwrap_or_else(time::here);
        return Some(When::At(time::clock(t.timestamp(), z), Zone::Named(z)));
    }
    let t = NaiveDateTime::parse_from_str(s.get(..19).unwrap_or(s), "%Y-%m-%dT%H:%M:%S").or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M")).ok()?;
    Some(When::At(t, Zone::Named(zone.unwrap_or_else(time::here))))
}

fn to_item(v: &Value) -> Option<(String, Item)> {
    let t = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let id = v["eventId"].as_str().or_else(|| v["id"].as_str())?.to_string();
    let p = &v["period"];
    let day = p["type"] == "DATE" || p["start"]["date"].is_string();
    let start = moment(&p["start"], day)?;
    let end = moment(&p["end"], day);
    let mut e = Event { uid: format!("{id}@notion"), start: Some(start), title: t("summary"), place: t("location"), notes: plain(&t("description")), free: v["isTransparent"] == true, ..Default::default() };
    e.end = Some(match (start, end) {
        (When::Day(a), Some(When::Day(b))) if b > a => When::Day(b),
        (When::Day(a), _) => When::Day(a + chrono::Duration::days(1)),
        (s, Some(x)) if x.at() >= s.at() => x,
        (s, _) => s,
    });
    e.state = match t("eventStatus").to_ascii_lowercase().as_str() {
        "tentative" => State::Maybe,
        "cancelled" | "canceled" => return None,
        _ => State::Sure,
    };
    let answer = |s: &str| match s.to_ascii_lowercase().as_str() {
        "accepted" | "yes" => Answer::Yes,
        "tentative" | "maybe" => Answer::Maybe,
        "declined" | "no" => Answer::No,
        _ => Answer::Waiting,
    };
    for g in v["attendees"].as_array().into_iter().flatten() {
        let mine = g["isSelf"] == true;
        let said = g["responseStatus"].as_str().map(str::to_string).unwrap_or_else(|| if mine { t("responseStatus") } else { String::new() });
        e.guests.push(super::super::event::Guest {
            name: g["displayName"].as_str().unwrap_or("").into(),
            email: g["email"].as_str().unwrap_or("").into(),
            answer: answer(&said),
            optional: g["isOptional"] == true,
        });
    }
    let mut it = Item::make(&e);
    let c: &mut Comp = it.comp_mut(0);
    // the same each time it's read, or every look would be a change
    for n in ["DTSTAMP", "CREATED", "LAST-MODIFIED"] {
        c.drop(n);
    }
    c.set(Prop::new("X-GOOGLE-CONFERENCE", super::super::event::web_link(&t("conferencingUrl"))));
    c.set(Prop::new("X-TUBCAL-ID", id.clone()));
    Some((id, Item::of(it.tree)?))
}

fn period(e: &Event) -> Value {
    let one = |w: &When| match w {
        When::Day(d) => json!({ "date": d.format("%Y-%m-%d").to_string() }),
        w => {
            let z = match w.zone() {
                Zone::Named(z) => z,
                Zone::Utc => chrono_tz::Tz::UTC,
                Zone::Floating => time::here(),
            };
            json!({ "dateTime": w.naive().format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": z.name() })
        }
    };
    let s = e.start.unwrap_or(When::Day(time::today()));
    json!({ "type": if s.is_day() { "DATE" } else { "DATE_TIME" }, "start": one(&s), "end": one(&e.end.unwrap_or(s)) })
}

impl super::Remote for Notion {
    fn calendars(&self) -> Res<Vec<Cal>> {
        let v = self.tool("notion-calendar-list-calendars", json!({}))?;
        let mut out = Vec::new();
        for a in v["accounts"].as_array().into_iter().flatten() {
            let who = a["email"].as_str().or_else(|| a["name"].as_str()).unwrap_or("");
            let account = a["accountId"].as_str().or_else(|| a["id"].as_str()).unwrap_or(who);
            for c in a["calendars"].as_array().into_iter().flatten() {
                let Some(id) = c["calendarId"].as_str().or_else(|| c["id"].as_str()) else { continue };
                let account = c["accountId"].as_str().unwrap_or(account);
                out.push(Cal {
                    remote: format!("{account}|{id}"),
                    name: c["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(who).into(),
                    their_tint: super::super::tint::near(c["color"].as_str().or_else(|| c["backgroundColor"].as_str()).unwrap_or("")),
                    shown: c["isHidden"] != true && c["isSelected"] != false,
                    events: true,
                    tasks: false,
                    fixed: c["isReadOnly"] == true || matches!(c["accessRole"].as_str(), Some("reader" | "freeBusyReader")),
                    remind: true,
                    whose: who.to_lowercase(),
                    ..Default::default()
                });
            }
        }
        Ok(out)
    }

    fn look(&self, c: &Connection, cal: &Cal, seen: i64) -> Res<String> {
        // all of them come at once: the first calendar's look is every calendar's
        let (from, to) = around(BACK, ON);
        let f = |t: NaiveDateTime| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let v = self.tool("notion-calendar-list-events", json!({ "timeMin": f(from), "timeMax": f(to), "timeZone": time::here().name(), "includeDeclinedInvites": true }))?;
        let (account, id) = cal.remote.split_once('|').unwrap_or(("", &cal.remote));
        let tx = c.unchecked_transaction().map_err(|_| away("The calendar's file is busy."))?;
        for a in v["accounts"].as_array().into_iter().flatten() {
            let who = a["accountId"].as_str().or_else(|| a["id"].as_str()).or_else(|| a["email"].as_str()).unwrap_or(account);
            for k in a["calendars"].as_array().into_iter().flatten() {
                for x in k["events"].as_array().into_iter().flatten() {
                    let of = x["calendar"]["calendarId"].as_str().or_else(|| k["calendarId"].as_str()).unwrap_or("");
                    let by = x["calendar"]["accountId"].as_str().unwrap_or(who);
                    if of != id || by != account {
                        continue;
                    }
                    if let Some((n, it)) = to_item(x) {
                        let it = store::with_ours(&tx, cal.id, &n, it, true);
                        store::take(&tx, cal.id, &n, "", &it, seen);
                    }
                }
            }
        }
        store::drop_unseen(&tx, cal.id, seen);
        tx.commit().map_err(|_| away("The calendar couldn't be written down."))?;
        Ok("read".into())
    }

    fn send(&self, c: &Connection, cal: &Cal, k: &Kept) -> Res<()> {
        let whose = both(&cal.remote);
        if k.state == Sync::Gone {
            return match self.tool("notion-calendar-cancel-events", json!({ "events": [{ "calendar": whose, "eventId": k.remote }] })) {
                Ok(_) | Err(Trouble::Gone) => {
                    store::remove(c, k.id);
                    Ok(())
                }
                Err(e) => Err(e),
            };
        }
        let it = Item::read(&k.text).ok_or_else(|| Trouble::Refused("It can't be read any more.".into()))?;
        let e = &it.events[0];
        // whoever is in an event that's made there gets a mail: what's somebody else's or came
        // out of a file goes there without its people
        let name = if k.remote.is_empty() { it.quiet(&[&self.a.mine[..], std::slice::from_ref(&cal.whose)].concat()) } else { it.copied() };
        let bare = name.is_some();
        if k.remote.is_empty() {
            let mut n = json!({ "summary": e.title, "period": period(e), "calendar": whose, "disableConferencing": it.comp(0).prop("X-TUBCAL-MEET").is_none() });
            if !e.notes.is_empty() {
                n["description"] = json!(e.notes);
            }
            if !e.place.is_empty() {
                n["location"] = json!(e.place);
            }
            if !e.guests.is_empty() && !bare {
                n["attendees"] = json!(e.guests.iter().map(|g| json!({ "email": g.email })).collect::<Vec<_>>());
            }
            if let Some(r) = &e.rule {
                n["recurrenceRules"] = json!([format!("RRULE:{}", r.text())]);
            }
            let v = self.tool("notion-calendar-create-events", json!({ "events": [n], "timeZone": time::here().name() }))?;
            let made = v["events"][0]["eventId"].as_str().or_else(|| v["results"][0]["eventId"].as_str()).or_else(|| v["created"][0]["eventId"].as_str()).unwrap_or("").to_string();
            if made.is_empty() {
                // it's there, under a number that wasn't said: the next look brings it
                store::remove(c, k.id);
            } else {
                store::sent(c, k, &made, "", &name.map_or(it.clone(), |n| it.as_copy(&n)));
            }
            return Ok(());
        }
        let old = Item::read(&k.base);
        let was = old.as_ref().map(|o| o.events[0].clone()).unwrap_or_default();
        let which = json!({ "calendar": whose, "eventId": k.remote });
        let my = |e: &Event| store::my_answer(e, &self.a.mine);
        let mut ups = Vec::new();
        if let Some(a) = my(e).filter(|a| !bare && my(&was) != Some(*a)) {
            ups.push(json!({ "updateType": "RSVP", "event": which, "rsvp": { "responseStatus": match a { Answer::Yes => "accepted", Answer::Maybe => "tentative", Answer::No => "declined", Answer::Waiting => "needsAction" } } }));
        }
        let mut n = json!({});
        if e.title != was.title {
            n["summary"] = json!(e.title);
        }
        if e.start != was.start || e.end != was.end {
            n["period"] = period(e);
        }
        if e.notes != was.notes {
            n["description"] = json!(e.notes);
        }
        if e.place != was.place {
            n["location"] = json!(e.place);
        }
        let others = |e: &Event| e.guests.iter().filter(|g| !self.a.mine.iter().any(|m| g.is(m))).map(|g| (g.email.to_lowercase(), g.optional)).collect::<Vec<_>>();
        if !bare && others(e) != others(&was) {
            n["attendees"] = json!(e.guests.iter().filter(|g| !g.email.is_empty()).map(|g| json!({ "email": g.email, "isOptional": g.optional })).collect::<Vec<_>>());
        }
        if it.comp(0).prop("X-TUBCAL-MEET").is_some() {
            n["addConferencing"] = json!(true);
        }
        if n.as_object().is_some_and(|o| !o.is_empty()) {
            ups.push(json!({ "updateType": "UPDATE", "event": which, "update": n }));
        }
        if !ups.is_empty() {
            self.tool("notion-calendar-update-events", json!({ "updates": ups, "timeZone": time::here().name() }))?;
        }
        store::sent(c, k, &k.remote, "", &it);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_in_a_stream() {
        let s = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"ping\"}\n\ndata: {\"jsonrpc\":\"2.0\",\ndata: \"id\":4,\"result\":{\"ok\":1}}\n\n";
        assert_eq!(answer(s, "text/event-stream; charset=utf-8", 4).unwrap()["result"]["ok"], 1);
        assert!(answer(s, "text/event-stream", 5).is_none());
        assert_eq!(answer("{\"id\":1}", "application/json", 1).unwrap()["id"], 1);
    }

    #[test]
    fn events_as_notion_gives_them() {
        time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
        let v = json!({ "eventId": "e1", "calendar": { "accountId": "a", "calendarId": "c" }, "summary": "Plan", "isTransparent": false, "eventStatus": "confirmed", "responseStatus": "accepted",
            "period": { "type": "DATE_TIME", "start": { "dateTime": "2026-12-31T09:00:00+01:00", "timeZone": "Europe/Madrid" }, "end": { "dateTime": "2026-12-31T10:00:00+01:00", "timeZone": "Europe/Madrid" } },
            "attendees": [{ "displayName": "Me", "email": "me@tubcal.test", "isSelf": true }], "conferencingUrl": "https://meet.google.com/abc-defg-hij" });
        let (id, it) = to_item(&v).unwrap();
        assert_eq!(id, "e1");
        let e = &it.events[0];
        assert_eq!((e.start.unwrap().naive().format("%H:%M").to_string().as_str(), e.guests[0].answer), ("09:00", Answer::Yes));
        assert_eq!(e.call(Some(it.comp(0))), "https://meet.google.com/abc-defg-hij");
        // read twice, it's the same to the letter
        assert_eq!(to_item(&v).unwrap().1.text(), it.text());
        let d = json!({ "eventId": "e2", "summary": "Fair", "period": { "type": "DATE", "start": { "date": "2026-12-30" }, "end": { "date": "2027-01-01" } } });
        assert_eq!(to_item(&d).unwrap().1.events[0].length(), 2 * 86_400);
    }
}

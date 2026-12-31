//! Google Calendar, over its API (v3). Google keeps a repeating event and each day of
//! it that goes differently as events of their own; here they're one item, and every
//! part remembers its own number there (`X-TUBCAL-ID`).

use super::super::event::{Answer, Event, Item, State, key, plain, same};
use super::super::ics::{self, Comp, Prop};
use super::super::net::{Auth, Got, Res, Trouble, away, check, place, send};
use super::super::store::{self, Account, Cal, Kept, Sync};
use super::super::time::{self, When, Zone, zone_named};
use super::super::tint;
use chrono::{DateTime, NaiveDate};
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub struct Google {
    pub a: Account,
    pub token: String,
}

fn base() -> String {
    format!("{}/calendar/v3", place("TUBCAL_GOOGLE_AT", "https://www.googleapis.com"))
}

pub(super) fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

fn ask(token: &str, method: &str, path: &str, tag: &str, body: Option<&Value>) -> Res<Value> {
    let mut heads = vec![("Accept", "application/json")];
    if body.is_some() {
        heads.push(("Content-Type", "application/json"));
    }
    if !tag.is_empty() {
        heads.push(("If-Match", tag));
    }
    let text = body.map(Value::to_string).unwrap_or_default();
    let got = send(method, &format!("{}{path}", base()), &Auth::Bearer(token), &heads, text.as_bytes())?;
    Ok(judge(got)?.json())
}

fn judge(got: Got) -> Res<Got> {
    if got.status == 403 {
        let v = got.json();
        let why = v["error"]["errors"][0]["reason"].as_str().or_else(|| v["error"]["details"][0]["reason"].as_str()).unwrap_or("").to_string();
        match why.as_str() {
            "rateLimitExceeded" | "userRateLimitExceeded" | "quotaExceeded" | "dailyLimitExceeded" => return Err(away("Google asks for fewer requests. Trying again later.")),
            "accessNotConfigured" | "SERVICE_DISABLED" => return Err(Trouble::SignIn("The Google Calendar API isn't switched on in your Google project yet (step 2 of the registration).".into())),
            "insufficientPermissions" | "ACCESS_TOKEN_SCOPE_INSUFFICIENT" => return Err(Trouble::SignIn("The sign-in didn't include your calendars. Sign in again and leave the box for them ticked.".into())),
            _ => {}
        }
    }
    check(got, "Google")
}

pub fn meet(a: &mut Account) -> Res<()> {
    let token = super::super::oauth::access(a)?;
    let v = ask(&token, "GET", "/calendars/primary", "", None)?;
    a.login = v["id"].as_str().unwrap_or("").to_lowercase();
    a.mine = vec![a.login.clone()];
    a.sends = true;
    Ok(())
}

fn when(v: &Value) -> Option<When> {
    if let Some(d) = v["date"].as_str() {
        return NaiveDate::parse_from_str(d, "%Y-%m-%d").ok().map(When::Day);
    }
    let at = DateTime::parse_from_rfc3339(v["dateTime"].as_str()?).ok()?;
    Some(match v["timeZone"].as_str().and_then(zone_named) {
        Some(z) => When::At(time::clock(at.timestamp(), z), Zone::Named(z)),
        None => When::At(at.naive_utc(), Zone::Utc),
    })
}

/// A time for Google; what isn't said has to be taken away, or a day keeps its old hour.
fn when_json(w: &When) -> Value {
    match w {
        When::Day(d) => json!({ "date": d.format("%Y-%m-%d").to_string(), "dateTime": null, "timeZone": null }),
        When::At(t, z) => {
            let zone = match z {
                Zone::Named(z) => z.name(),
                Zone::Utc => "UTC",
                Zone::Floating => time::here().name(),
            };
            json!({ "date": null, "dateTime": format!("{}{}", t.format("%Y-%m-%dT%H:%M:%S"), if *z == Zone::Utc { "Z" } else { "" }), "timeZone": zone })
        }
    }
}

/// Google's event as a VEVENT. None for one that's only a gap (cancelled).
pub fn to_comp(v: &Value, cal: &Cal) -> Option<Comp> {
    let mut c = Comp::new("VEVENT");
    c.set(Prop::words("UID", v["iCalUID"].as_str().or_else(|| v["id"].as_str())?));
    c.set(Prop::of_when("DTSTART", &when(&v["start"])?));
    if let Some(e) = when(&v["end"]).filter(|_| v["endTimeUnspecified"] != true) {
        c.set(Prop::of_when("DTEND", &e));
    }
    if let Some(r) = when(&v["originalStartTime"]).filter(|_| v["recurringEventId"].is_string()) {
        c.set(Prop::of_when("RECURRENCE-ID", &r));
    }
    // the rules come as iCalendar's own lines
    let lines: Vec<&str> = v["recurrence"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|l| !l.contains(['\r', '\n'])).collect();
    if !lines.is_empty() {
        for r in ics::parse(&format!("BEGIN:VEVENT\n{}\nEND:VEVENT", lines.join("\n"))) {
            c.props.extend(r.props.into_iter().filter(|p| matches!(p.name.as_str(), "RRULE" | "RDATE" | "EXDATE")));
        }
    }
    let t = |k: &str| v[k].as_str().unwrap_or("");
    let kind = t("eventType");
    c.set(Prop::words("SUMMARY", if t("summary").is_empty() && t("visibility") == "private" { "Busy" } else { t("summary") }));
    c.set(Prop::words("LOCATION", t("location")));
    c.set(Prop::words("DESCRIPTION", &plain(t("description"))));
    if t("transparency") == "transparent" || kind == "workingLocation" {
        c.set(Prop::new("TRANSP", "TRANSPARENT"));
    }
    if matches!(t("visibility"), "private" | "confidential") {
        c.set(Prop::new("CLASS", "PRIVATE"));
    }
    match t("status") {
        "tentative" => c.set(Prop::new("STATUS", "TENTATIVE")),
        "cancelled" => return None,
        _ => {}
    }
    let tint = tint::of_google(t("colorId"));
    if tint > 0 {
        c.set(Prop::new("X-TUBCAL-COLOR", tint.to_string()));
        c.set(Prop::new("COLOR", tint::css(tint)));
    }
    let person = |name: &str, p: &Value| {
        let mut out = Prop::new(name, format!("mailto:{}", p["email"].as_str().unwrap_or("").replace(char::is_whitespace, "")));
        if let Some(n) = p["displayName"].as_str() {
            out = out.with("CN", n);
        }
        out
    };
    let guests: Vec<&Value> = v["attendees"].as_array().into_iter().flatten().filter(|a| a["email"].is_string() && a["resource"] != true).collect();
    // every event has an organizer there; it only means something when somebody's asked
    if !guests.is_empty() && v["organizer"]["email"].is_string() {
        c.set(person("ORGANIZER", &v["organizer"]));
    }
    for g in guests {
        let answer = match g["responseStatus"].as_str().unwrap_or("") {
            "accepted" => Answer::Yes,
            "tentative" => Answer::Maybe,
            "declined" => Answer::No,
            _ => Answer::Waiting,
        };
        c.props.push(person("ATTENDEE", g).with("PARTSTAT", answer.code()).with("ROLE", if g["optional"] == true { "OPT-PARTICIPANT" } else { "REQ-PARTICIPANT" }));
    }
    let call = t("hangoutLink");
    let call = if call.is_empty() { v["conferenceData"]["entryPoints"].as_array().into_iter().flatten().find(|p| p["entryPointType"] == "video").and_then(|p| p["uri"].as_str()).unwrap_or("") } else { call };
    c.set(Prop::new("X-GOOGLE-CONFERENCE", call));
    let bells: Vec<i64> = if v["reminders"]["useDefault"] == true { cal.usual.clone() } else { v["reminders"]["overrides"].as_array().into_iter().flatten().filter(|o| o["method"] != "email").filter_map(|o| o["minutes"].as_i64()).collect() };
    for m in bells {
        let mut a = Comp::new("VALARM");
        a.props = vec![Prop::new("ACTION", "DISPLAY"), Prop::words("DESCRIPTION", "Reminder"), Prop::new("TRIGGER", ics::write_length(-m * 60))];
        c.comps.push(a);
    }
    if let Some(at) = v["updated"].as_str().and_then(|u| DateTime::parse_from_rfc3339(u).ok()) {
        c.set(Prop::new("LAST-MODIFIED", at.naive_utc().format("%Y%m%dT%H%M%SZ").to_string()));
        c.set(Prop::new("DTSTAMP", at.naive_utc().format("%Y%m%dT%H%M%SZ").to_string()));
    }
    if let Some(n) = v["sequence"].as_i64().filter(|n| *n > 0) {
        c.set(Prop::new("SEQUENCE", n.to_string()));
    }
    c.set(Prop::new("X-TUBCAL-ID", t("id")));
    c.set(Prop::new("X-TUBCAL-ID-TAG", t("etag")));
    Some(c)
}

/// What Google is told of a change: only that.
fn to_json(e: &Event, was: Option<&Event>, comp: &Comp, cal: &Cal) -> Map<String, Value> {
    let new = Event::default();
    let w = was.unwrap_or(&new);
    let mut m = Map::new();
    let mut put = |k: &str, v: Value| {
        m.insert(k.into(), v);
    };
    let all = was.is_none();
    if all || e.start != w.start || e.end != w.end {
        if let Some(s) = &e.start {
            put("start", when_json(s));
            put("end", when_json(&e.end.unwrap_or(*s)));
        }
    }
    if e.title != w.title {
        put("summary", json!(e.title));
    }
    if e.place != w.place {
        put("location", json!(e.place));
    }
    if e.notes != w.notes {
        put("description", json!(e.notes));
    }
    if e.rid.is_none() && (e.rule != w.rule || e.more != w.more || e.repeats() && e.start != w.start) {
        let lines: Vec<String> = comp
            .props
            .iter()
            .filter(|p| matches!(p.name.as_str(), "RRULE" | "RDATE" | "EXDATE"))
            .map(|p| {
                let c = Comp { name: String::new(), props: vec![p.clone()], comps: vec![] }.write();
                c.lines().skip(1).filter(|l| !l.starts_with("END:")).map(|l| l.strip_prefix(' ').unwrap_or(l)).collect::<String>()
            })
            .collect();
        put("recurrence", json!(lines));
    }
    if e.free != w.free {
        put("transparency", json!(if e.free { "transparent" } else { "opaque" }));
    }
    if e.private != w.private {
        put("visibility", json!(if e.private { "private" } else { "default" }));
    }
    if e.state != w.state {
        put(
            "status",
            json!(match e.state {
                State::Sure => "confirmed",
                State::Maybe => "tentative",
                State::Off => "cancelled",
            }),
        );
    }
    if e.tint != w.tint {
        let n = if e.tint == 0 { 0 } else { tint::of(e.tint).google };
        put("colorId", if n == 0 { Value::Null } else { json!(n.to_string()) });
    }
    if e.guests != w.guests {
        put(
            "attendees",
            json!(
                e.guests
                    .iter()
                    .filter(|g| !g.email.is_empty())
                    .map(|g| {
                        let mut o = json!({ "email": g.email, "optional": g.optional, "responseStatus": match g.answer {
                            Answer::Yes => "accepted", Answer::Maybe => "tentative", Answer::No => "declined", Answer::Waiting => "needsAction",
                        } });
                        if !g.name.is_empty() {
                            o["displayName"] = json!(g.name);
                        }
                        o
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if all || e.alarms != w.alarms {
        let mut usual = cal.usual.clone();
        usual.sort_unstable();
        // Google keeps five, and none after the start
        let own: Vec<Value> = e.alarms.iter().filter(|m| (0..=40_320).contains(*m)).take(5).map(|m| json!({ "method": "popup", "minutes": m })).collect();
        put("reminders", if e.alarms == usual { json!({ "useDefault": true }) } else { json!({ "useDefault": false, "overrides": own }) });
    }
    if comp.prop("X-TUBCAL-MEET").is_some() {
        put("conferenceData", json!({ "createRequest": { "requestId": format!("{}-{}", number_of(&e.uid), e.rid.as_ref().map(key).unwrap_or_default()), "conferenceSolutionKey": { "type": "hangoutsMeet" } } }));
    }
    m
}

/// A number of our own for a new event: sending it twice makes it once.
fn number_of(uid: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(uid.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn together(mut main: Option<Comp>, mut days: Vec<Comp>, except: &[When]) -> Option<Item> {
    let mut tree = Comp::calendar();
    if let Some(m) = &mut main {
        let had: Vec<When> = m.all("EXDATE").flat_map(Prop::whens).collect();
        for x in except.iter().filter(|x| !had.iter().any(|h| same(h, x))) {
            m.props.push(Prop::of_when("EXDATE", x));
        }
        let uid = m.prop("UID").cloned();
        for d in &mut days {
            if let Some(u) = &uid {
                d.set(u.clone());
            }
        }
    }
    tree.comps.extend(main);
    tree.comps.append(&mut days);
    Item::of(tree.with_zones())
}

impl Google {
    fn ask(&self, method: &str, path: &str, tag: &str, body: Option<&Value>) -> Res<Value> {
        ask(&self.token, method, path, tag, body)
    }

    fn at(&self, cal: &Cal) -> String {
        format!("/calendars/{}/events", enc(&cal.remote))
    }

    /// One event with all its different days, as Google has it now.
    fn whole(&self, cal: &Cal, id: &str) -> Res<Item> {
        let v = self.ask("GET", &format!("{}/{}", self.at(cal), enc(id)), "", None)?;
        if v["status"] == "cancelled" {
            return Err(Trouble::Gone);
        }
        let mut rows = vec![v];
        if rows[0]["recurrence"].is_array() {
            // asked for by its UID, the days that differ come along
            let uid = rows[0]["iCalUID"].as_str().unwrap_or("").to_string();
            let more = self.ask("GET", &format!("{}?iCalUID={}&showDeleted=true&maxResults=2500", self.at(cal), enc(&uid)), "", None)?;
            rows.extend(more["items"].as_array().into_iter().flatten().filter(|x| x["recurringEventId"] == id).cloned());
        }
        group(&rows, id, None, cal).ok_or_else(|| away("Google's copy can't be read."))
    }
}

/// What came for one event, over what was known of it.
fn group(rows: &[Value], id: &str, known: Option<&Item>, cal: &Cal) -> Option<Item> {
    let mut main = known.and_then(|k| k.main().map(|_| k.comp(0).clone()));
    if let Some(m) = &mut main {
        // the days left out are put back below, less the ones that are there again
        m.drop("EXDATE");
    }
    let mut except: Vec<When> = known.and_then(Item::main).map(|m| m.except.clone()).unwrap_or_default();
    let mut days: BTreeMap<String, Comp> = BTreeMap::new();
    if let Some(k) = known {
        for (i, e) in k.events.iter().enumerate() {
            if let Some(r) = &e.rid {
                days.insert(key(r), k.comp(i).clone());
            }
        }
    }
    for v in rows {
        if v["recurringEventId"].is_string() {
            let Some(r) = when(&v["originalStartTime"]) else { continue };
            if v["status"] == "cancelled" {
                days.remove(&key(&r));
                if !except.iter().any(|x| same(x, &r)) {
                    except.push(r);
                }
            } else if let Some(c) = to_comp(v, cal) {
                except.retain(|x| !same(x, &r));
                days.insert(key(&r), c);
            }
        } else if v["id"] == id {
            // its own rules may have come with days left out
            main = to_comp(v, cal);
        }
    }
    together(main, days.into_values().collect(), &except)
}

impl super::Remote for Google {
    fn calendars(&self) -> Res<Vec<Cal>> {
        let mut out = Vec::new();
        let mut page = String::new();
        for _ in 0..20 {
            let v = self.ask("GET", &format!("/users/me/calendarList?maxResults=250{}", if page.is_empty() { String::new() } else { format!("&pageToken={}", enc(&page)) }), "", None)?;
            for x in v["items"].as_array().into_iter().flatten() {
                let Some(id) = x["id"].as_str() else { continue };
                let name = x["summaryOverride"].as_str().or_else(|| x["summary"].as_str()).unwrap_or(id);
                out.push((
                    x["primary"] != true,
                    Cal {
                        remote: id.into(),
                        name: name.into(),
                        their_tint: tint::near(x["backgroundColor"].as_str().unwrap_or("")),
                        shown: x["selected"] == true || x["primary"] == true,
                        events: true,
                        tasks: false,
                        fixed: !matches!(x["accessRole"].as_str(), Some("owner" | "writer" | "writerWithoutPrivateAccess")),
                        remind: x["accessRole"] == "owner",
                        usual: x["defaultReminders"].as_array().into_iter().flatten().filter(|r| r["method"] != "email").filter_map(|r| r["minutes"].as_i64()).collect(),
                        ..Default::default()
                    },
                ));
            }
            page = v["nextPageToken"].as_str().unwrap_or("").into();
            if page.is_empty() {
                break;
            }
        }
        out.sort_by_key(|(p, _)| *p);
        Ok(out.into_iter().map(|(_, c)| c).collect())
    }

    fn look(&self, c: &Connection, cal: &Cal, seen: i64) -> Res<String> {
        let whole = cal.token.is_empty();
        let mut rows: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut page = String::new();
        let next = loop {
            let mut path = format!("{}?maxResults=2500", self.at(cal));
            if !whole {
                path += &format!("&syncToken={}", enc(&cal.token));
            }
            if !page.is_empty() {
                path += &format!("&pageToken={}", enc(&page));
            }
            let mut v = self.ask("GET", &path, "", None)?;
            for x in v["items"].as_array_mut().map(std::mem::take).unwrap_or_default() {
                let Some(id) = x["recurringEventId"].as_str().or_else(|| x["id"].as_str()) else { continue };
                rows.entry(id.to_string()).or_default().push(x);
            }
            page = v["nextPageToken"].as_str().unwrap_or("").into();
            if page.is_empty() {
                break v["nextSyncToken"].as_str().unwrap_or("").to_string();
            }
        };
        let tx = c.unchecked_transaction().map_err(|_| away("The calendar's file is busy."))?;
        for (id, rows) in &rows {
            if rows.iter().any(|v| v["id"] == id.as_str() && v["status"] == "cancelled") {
                store::drop_remote(&tx, cal.id, id);
                continue;
            }
            let known = if whole { None } else { store::by_remote(&tx, cal.id, id).and_then(|k| Item::read(&k.base)) };
            if let Some(it) = group(rows, id, known.as_ref(), cal) {
                let old = store::by_remote(&tx, cal.id, id).and_then(|k| Item::read(&k.text));
                let it = old.map_or(it.clone(), |o| store::with_people(&o, it));
                store::take(&tx, cal.id, id, &it.comp(0).text("X-TUBCAL-ID-TAG"), &it, seen);
            } else if let Some(k) = known {
                // the last of its days is gone
                if k.main().is_none() {
                    store::drop_remote(&tx, cal.id, id);
                }
            }
        }
        if whole {
            store::drop_unseen(&tx, cal.id, seen);
        }
        tx.commit().map_err(|_| away("The calendar couldn't be written down."))?;
        Ok(next)
    }

    fn send(&self, c: &Connection, cal: &Cal, k: &Kept) -> Res<()> {
        let old = Item::read(&k.base);
        let it = Item::read(&k.text).ok_or_else(|| Trouble::Refused("It can't be read any more.".into()))?;
        // the others are told by Google, as when you change it there
        let guests = |i: &Item| i.events.iter().any(|e| e.guests.iter().any(|g| !self.a.mine.iter().any(|m| g.is(m))));
        // what's somebody else's or came out of a file goes in without a word to anybody
        let quiet = it.quiet(&self.a.mine).filter(|_| k.remote.is_empty());
        let mine = |g: &super::super::event::Guest| self.a.mine.iter().any(|m| g.is(m));
        let part = it.events.iter().any(|e| e.host.as_ref().is_none_or(mine) || e.guests.iter().any(mine));
        // and one Google won't have with its people, because you aren't among them, without them
        let bare = if k.remote.is_empty() { quiet.is_some() && !part } else { it.copied().is_some() };
        // of somebody else's only your answer is told, and only to whoever asked
        let theirs = it.quiet(&self.a.mine).is_some();
        let said = |i: &Item| i.events.iter().map(|e| (e.rid.map(|r| key(&r)), store::my_answer(e, &self.a.mine))).filter(|a| a.1.is_some()).collect::<Vec<_>>();
        let answered = k.state != Sync::Gone && old.as_ref().is_some_and(|o| said(o) != said(&it));
        let heard = if theirs { answered } else { guests(&it) || old.as_ref().is_some_and(guests) };
        let tell = if quiet.is_none() && !bare && heard { "all" } else { "none" };
        let only = |mut body: Map<String, Value>| {
            if bare {
                body.remove("attendees");
            }
            body
        };
        let how = format!("sendUpdates={tell}&conferenceDataVersion=1");
        let at = self.at(cal);
        if k.state == Sync::Gone {
            return match self.ask("DELETE", &format!("{at}/{}?{how}", enc(&k.remote)), "", None) {
                Ok(_) | Err(Trouble::Gone) => {
                    store::remove(c, k.id);
                    Ok(())
                }
                Err(e) => Err(e),
            };
        }
        let mut main: Option<Comp> = None;
        let mut id = k.remote.clone();
        if let Some(e) = it.main() {
            let was = old.as_ref().and_then(Item::main);
            if id.is_empty() {
                let mut body = only(to_json(e, None, it.comp(0), cal));
                let number = number_of(&k.uid);
                let v = if let Some(uid) = &quiet {
                    body.insert("iCalUID".into(), json!(uid));
                    if let Some(n) = it.comp(0).text("SEQUENCE").parse::<u32>().ok().filter(|_| !bare) {
                        body.insert("sequence".into(), json!(n));
                    }
                    if let Some(h) = e.host.as_ref().filter(|h| !bare && !mine(h)) {
                        body.insert("organizer".into(), json!({ "email": h.email, "displayName": h.shown() }));
                    }
                    self.ask("POST", &format!("{at}/import?conferenceDataVersion=1"), "", Some(&Value::Object(body)))?
                } else {
                    body.insert("id".into(), json!(number));
                    match self.ask("POST", &format!("{at}?{how}"), "", Some(&Value::Object(body))) {
                        // it arrived the last time, and only the answer was lost
                        Err(Trouble::Changed) => self.ask("GET", &format!("{at}/{number}"), "", None)?,
                        r => r?,
                    }
                };
                id = v["id"].as_str().unwrap_or(&number).to_string();
                main = to_comp(&v, cal);
            } else {
                let body = only(to_json(e, was, it.comp(0), cal));
                if body.is_empty() {
                    main = Some(it.comp(0).clone());
                } else {
                    let v = match self.ask("PATCH", &format!("{at}/{}?{how}", enc(&id)), &k.etag, Some(&Value::Object(body))) {
                        Err(Trouble::Changed) => {
                            let theirs = store::with_people(&it, self.whole(cal, &id)?);
                            store::take(c, cal.id, &id, &theirs.comp(0).text("X-TUBCAL-ID-TAG"), &theirs, 0);
                            return Err(Trouble::Changed);
                        }
                        Err(Trouble::Gone) => {
                            store::drop_remote(c, cal.id, &id);
                            return Err(Trouble::Changed);
                        }
                        r => r?,
                    };
                    main = to_comp(&v, cal);
                }
            }
        }
        // the days that go differently
        let mut days = Vec::new();
        for (i, e) in it.events.iter().enumerate() {
            let Some(rid) = &e.rid else { continue };
            let was = old.as_ref().and_then(|o| o.events.iter().find(|x| x.rid.as_ref().is_some_and(|r| same(r, rid))));
            let comp = it.comp(i);
            // one that's new here is compared with what the day was like before
            let like = main_as(&it, rid);
            let body = only(to_json(e, was.or(like.as_ref()), comp, cal));
            if body.is_empty() {
                days.push(comp.clone());
                continue;
            }
            let v = self.day(&at, &id, rid, "PATCH", &how, Some(&Value::Object(body)))?;
            if let Some(d) = to_comp(&v, cal) {
                days.push(d);
            }
        }
        let except = it.main().map(|m| m.except.clone()).unwrap_or_default();
        let before = old.as_ref().and_then(Item::main);
        for x in &except {
            if before.is_none_or(|b| !b.except.iter().any(|y| same(x, y))) && it.main().is_some_and(Event::repeats) {
                match self.day(&at, &id, x, "DELETE", &how, None) {
                    Ok(_) | Err(Trouble::Gone) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        // days that were put back as they were
        if let (Some(b), Some(m)) = (before, it.main()) {
            for x in b.except.iter().filter(|x| !m.except.iter().any(|y| same(x, y)) && m.start == b.start && m.rule == b.rule) {
                if let Some(like) = main_as(&it, x) {
                    let mut body = only(to_json(&like, None, &Comp::default(), cal));
                    body.insert("status".into(), json!("confirmed"));
                    let _ = self.day(&at, &id, x, "PATCH", &how, Some(&Value::Object(body)));
                }
            }
        }
        let name = it.copied().or(quiet).filter(|_| bare);
        let sent = together(main, days, &except).unwrap_or_else(|| it.clone());
        let sent = name.map_or(sent.clone(), |n| store::with_people(&it.as_copy(&n), sent));
        store::sent(c, k, &id, &sent.comp(0).text("X-TUBCAL-ID-TAG"), &sent);
        Ok(())
    }
}

impl Google {
    /// One day of a repeating event: its number is the event's with the day's own time
    /// after it. When that isn't it, Google is asked.
    fn day(&self, at: &str, id: &str, rid: &When, method: &str, how: &str, body: Option<&Value>) -> Res<Value> {
        let number = format!("{id}_{}", key(&utc(rid)));
        match self.ask(method, &format!("{at}/{}?{how}", enc(&number)), "", body) {
            Err(Trouble::Gone) if method != "DELETE" => {}
            r => return r,
        }
        let start = match rid {
            When::Day(d) => d.format("%Y-%m-%d").to_string(),
            w => DateTime::from_timestamp(w.at(), 0).unwrap_or_default().to_rfc3339(),
        };
        let v = self.ask("GET", &format!("{at}/{}/instances?originalStart={}", enc(id), enc(&start)), "", None)?;
        let number = v["items"][0]["id"].as_str().ok_or(Trouble::Gone)?;
        self.ask(method, &format!("{at}/{}?{how}", enc(number)), "", body)
    }
}

fn utc(w: &When) -> When {
    match w {
        When::At(..) => When::At(time::clock(w.at(), chrono_tz::Tz::UTC), Zone::Utc),
        d => *d,
    }
}

/// What a day of a repeating event is like when nothing about it is different.
pub fn main_as(it: &Item, rid: &When) -> Option<Event> {
    let m = it.main()?;
    let mut e = m.clone();
    (e.rule, e.more, e.except, e.rid) = (None, vec![], vec![], Some(*rid));
    e.start = Some(*rid);
    e.end = Some(super::super::event::ending(*rid, m));
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal() -> Cal {
        time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
        Cal { usual: vec![10], ..Default::default() }
    }

    fn weekly() -> Value {
        json!({ "id": "m1", "etag": "\"1\"", "iCalUID": "m1@google.com", "status": "confirmed", "summary": "Choir", "updated": "2026-12-01T10:00:00.000Z",
            "start": { "dateTime": "2026-10-05T09:00:00+01:00", "timeZone": "Europe/Lisbon" }, "end": { "dateTime": "2026-10-05T10:00:00+01:00", "timeZone": "Europe/Lisbon" },
            "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=MO"], "reminders": { "useDefault": true }, "organizer": { "email": "me@tubcal.test", "self": true } })
    }

    fn day(status: &str, on: &str, more: Value) -> Value {
        let mut v = json!({ "id": format!("m1_{on}"), "recurringEventId": "m1", "iCalUID": "m1@google.com", "status": status, "originalStartTime": { "dateTime": on, "timeZone": "Europe/Lisbon" } });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    }

    #[test]
    fn an_event_and_its_days_are_one() {
        let cal = cal();
        let moved = day("confirmed", "2026-10-12T09:00:00+01:00", json!({ "summary": "Choir, later", "start": { "dateTime": "2026-10-12T19:00:00+01:00" }, "end": { "dateTime": "2026-10-12T20:00:00+01:00" } }));
        let gap = day("cancelled", "2026-10-19T09:00:00+01:00", json!({}));
        let it = group(&[moved, weekly(), gap], "m1", None, &cal).unwrap();
        assert_eq!((it.events.len(), it.events[0].title.as_str(), it.events[1].title.as_str()), (2, "Choir", "Choir, later"));
        assert_eq!(it.events[0].alarms, [10]);
        assert_eq!(it.events[0].except.len(), 1);
        assert!(it.events[0].host.is_none());
        // later only the gap is filled again; the rest is remembered
        let back = day("confirmed", "2026-10-19T09:00:00+01:00", json!({ "summary": "Back", "start": { "dateTime": "2026-10-19T09:00:00+01:00" }, "end": { "dateTime": "2026-10-19T10:00:00+01:00" } }));
        let it = group(&[back], "m1", Some(&it), &cal).unwrap();
        assert_eq!((it.events.len(), it.events[0].except.len()), (3, 0));
        assert_eq!(Item::read(&it.text()).unwrap().events, it.events);
    }

    #[test]
    fn only_what_changed_is_sent() {
        let cal = cal();
        let it = group(&[weekly()], "m1", None, &cal).unwrap();
        let o = it.occ("").unwrap();
        let mut e = it.as_shown(&o);
        e.title = "Orchestra".into();
        e.alarms = vec![30];
        let new = it.change(&o, &e, super::super::super::event::Reach::All).0;
        let j = to_json(&new.events[0], it.main(), new.comp(0), &cal);
        assert_eq!(Value::Object(j), json!({ "summary": "Orchestra", "reminders": { "useDefault": false, "overrides": [{ "method": "popup", "minutes": 30 }] } }));
        // a day instead of an hour takes the hour away
        let mut e = it.as_shown(&o);
        e.start = Some(When::Day(NaiveDate::from_ymd_opt(2026, 10, 5).unwrap()));
        e.end = Some(When::Day(NaiveDate::from_ymd_opt(2026, 10, 6).unwrap()));
        let new = it.change(&o, &e, super::super::super::event::Reach::All).0;
        let j = to_json(&new.events[0], it.main(), new.comp(0), &cal);
        assert_eq!(j["start"], json!({ "date": "2026-10-05", "dateTime": null, "timeZone": null }));
        assert_eq!(j["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=MO"]));
    }

    #[test]
    fn a_days_number() {
        cal();
        let w = When::At(chrono::NaiveDateTime::parse_from_str("2026-10-12 09:00", "%Y-%m-%d %H:%M").unwrap(), Zone::Named(chrono_tz::Tz::Europe__Lisbon));
        assert_eq!(key(&utc(&w)), "20261012T080000Z");
        assert_eq!(key(&utc(&When::Day(NaiveDate::from_ymd_opt(2026, 10, 5).unwrap()))), "20261005");
        assert!(number_of("x").chars().all(|c| c.is_ascii_hexdigit()));
    }
}

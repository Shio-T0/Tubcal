//! What the phone and the computer keep in step: the calendars that are only on them, and
//! what's in them. One that's on a server comes from there on each, and the address of a
//! subscription can be a secret, so neither is among them.
use super::event::Item;
use super::store::{self, Cal};
use super::{deeds, tint};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

type Records = Map<String, Value>;

pub const SHARES: [&str; 2] = ["calendar.calendars", "calendar.items"];

/// As long as a name gets, and as large as one event does.
const NAME: usize = 120;
const LARGE: usize = 1 << 20;

/// Every record of a kind. An error isn't an empty list: that would mean it's all gone.
pub fn shares(c: &Connection, kind: &str) -> Result<Records, String> {
    match kind {
        "calendar.calendars" => {
            let (n, all) = (c.query_row("SELECT count(*) FROM calendars", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())?, store::calendars(c));
            if n != all.len() as i64 {
                return Err("The calendars can't be read.".into());
            }
            Ok(all.iter().filter(|k| k.own()).map(|k| (k.remote.clone(), json!({ "name": k.name, "tint": k.tint, "remind": k.remind, "bells": k.bells }))).collect())
        }
        "calendar.items" => items(c).map_err(|e| e.to_string()),
        _ => Err(format!("The calendar doesn't share {kind}.")),
    }
}

fn items(c: &Connection) -> rusqlite::Result<Records> {
    let mut q = c.prepare("SELECT c.remote, i.task, i.uid, i.text FROM items i JOIN calendars c ON c.id = i.cal WHERE c.account = '' AND c.url = '' AND i.state < 2 ORDER BY i.id DESC")?;
    let all = q.query_map([], |r| {
        let (cal, task, uid, text) = (r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?);
        let at = changed_at(&text);
        Ok((format!("{cal}|{}|{uid}", if task { "task" } else { "event" }), json!({ "text": text, "at": at })))
    })?;
    // of two with one name the older stays
    all.collect()
}

/// When it was last changed, as it says itself.
fn changed_at(text: &str) -> i64 {
    let of = |l: &str| l.strip_prefix("LAST-MODIFIED:").and_then(|t| chrono::NaiveDateTime::parse_from_str(t.trim(), "%Y%m%dT%H%M%SZ").ok()).map(|t| t.and_utc().timestamp());
    text.lines().filter_map(of).max().unwrap_or(0)
}

/// Records from the other side; null is one that's gone. One there's no calendar for yet is
/// passed over, and comes again.
pub fn take(c: &Connection, kind: &str, changes: &Records) -> Result<(), String> {
    let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
    for (name, v) in changes {
        match kind {
            "calendar.calendars" => calendar(&tx, name, v),
            "calendar.items" => item(&tx, name, v),
            _ => {}
        }
    }
    tx.commit().map_err(|e| e.to_string())
}

/// `shares` and `take`, with a database of the thread's own.
pub fn all(kind: &str) -> Result<Records, String> {
    store::with(|c| shares(c, kind)).unwrap_or_else(|| Err("The calendar can't be opened.".into()))
}

pub fn put(kind: &str, changes: &Records) -> Result<(), String> {
    store::with(|c| take(c, kind, changes)).unwrap_or_else(|| Err("The calendar can't be opened.".into()))
}

fn own(c: &Connection, name: &str) -> Option<Cal> {
    store::calendars(c).into_iter().find(|k| k.own() && k.remote == name)
}

fn calendar(c: &Connection, name: &str, v: &Value) {
    let here = own(c, name);
    if v.is_null() {
        return here.into_iter().for_each(|k| store::forget_calendar(c, k.id));
    }
    let called: String = v["name"].as_str().unwrap_or_default().chars().filter(|x| !x.is_control()).take(NAME).collect();
    if called.trim().is_empty() || name.is_empty() || name.len() > NAME || name.contains('|') {
        return;
    }
    let mut k = here.unwrap_or_else(|| Cal { remote: name.into(), ..deeds::blank_calendar(c) });
    k.name = called;
    k.tint = v["tint"].as_u64().map_or(k.tint, |t| t.clamp(1, tint::COUNT as u64) as u8);
    k.remind = v["remind"].as_bool().unwrap_or(k.remind);
    let bells: Option<[Vec<i64>; 2]> = serde_json::from_value(v["bells"].clone()).unwrap_or_default();
    k.bells = bells.map(|b| b.map(|l| l.into_iter().filter(|m| (-1440..=40320).contains(m)).take(8).collect()));
    store::put_calendar(c, &k);
}

fn item(c: &Connection, name: &str, v: &Value) {
    let mut parts = name.splitn(3, '|');
    let (Some(cal), Some(sort), Some(uid)) = (parts.next(), parts.next(), parts.next()) else { return };
    let task = sort == "task";
    let Some(cal) = own(c, cal) else { return };
    let here: Option<i64> = c.query_row("SELECT id FROM items WHERE cal=? AND uid=? AND task=? AND state<2 ORDER BY id LIMIT 1", params![cal.id, uid, task], |r| r.get(0)).optional().unwrap_or_default();
    if v.is_null() {
        return here.into_iter().for_each(|id| store::remove(c, id));
    }
    let text = v["text"].as_str().filter(|t| t.len() <= LARGE);
    let Some(it) = text.and_then(Item::read).filter(|i| i.uid() == uid && i.task() == task) else { return };
    match here {
        Some(id) => store::change(c, id, &it),
        None => _ = store::add(c, cal.id, &it),
    }
}

#[cfg(test)]
#[path = "share_tests.rs"]
mod tests;

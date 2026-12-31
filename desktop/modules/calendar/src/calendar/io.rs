//! Files: calendars out of iCalendar files (.ics, .vcs), a .zip of them (what Google
//! gives you), or a table (.csv, from Google, Outlook or Notion), and back into them.

use super::event::{Event, Item, new_uid};
use super::ics::{Comp, Prop};
use super::time::{self, When};
use super::{store, sync::caldav::clean};
use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use rusqlite::Connection;
use std::io::{Read, Write};
use std::path::Path;

/// One calendar out of a file.
#[derive(Debug, Default)]
pub struct Found {
    pub name: String,
    pub tint: u8,
    pub items: Vec<Item>,
}

/// Bigger than any calendar.
const MOST: u64 = 200 * 1024 * 1024;

pub fn read_file(p: &Path) -> Result<Vec<Found>, String> {
    let bad = |_| "The file can't be read.".to_string();
    let len = std::fs::metadata(p).map_err(bad)?.len();
    if len > MOST {
        return Err("The file is too big for a calendar.".into());
    }
    let bytes = std::fs::read(p).map_err(bad)?;
    let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let found = read(&bytes, &name)?;
    if found.iter().all(|f| f.items.is_empty()) {
        return Err("There are no events or tasks in that file.".into());
    }
    Ok(found)
}

pub fn read(bytes: &[u8], name: &str) -> Result<Vec<Found>, String> {
    if bytes.starts_with(b"PK\x03\x04") {
        return zipped(bytes);
    }
    let text = words(bytes);
    let head: String = text.trim_start().chars().take(400).collect::<String>().to_uppercase();
    if head.starts_with("BEGIN:V") {
        return Ok(vec![calendar(&text, name)]);
    }
    table(&text, name).map(|f| vec![f]).ok_or_else(|| "That isn't a calendar's file. Tubcal reads .ics, .zip and .csv.".into())
}

fn words(b: &[u8]) -> String {
    match b {
        [0xff, 0xfe, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xfe, 0xff, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        _ => match std::str::from_utf8(b) {
            Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
            // an old Outlook writes in Windows' own letters
            Err(_) => b.iter().map(|c| *c as char).collect(),
        },
    }
}

fn calendar(text: &str, name: &str) -> Found {
    let own = head(text, "X-WR-CALNAME").or_else(|| head(text, "NAME"));
    let tint = head(text, "X-APPLE-CALENDAR-COLOR").or_else(|| head(text, "COLOR")).map_or(0, |c| super::tint::near(&c));
    Found { name: own.unwrap_or_else(|| name.to_string()).chars().take(80).collect(), tint, items: Item::read_all(text) }
}

/// Something the calendar says of itself, before its events.
fn head(text: &str, name: &str) -> Option<String> {
    let top: String = text.lines().take_while(|l| !l.to_uppercase().starts_with("BEGIN:VEVENT")).take(200).collect::<Vec<_>>().join("\n");
    super::ics::parse(&top).first().map(|c| c.text(name).trim().to_string()).filter(|s| !s.is_empty())
}

fn zipped(bytes: &[u8]) -> Result<Vec<Found>, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "The .zip can't be opened.")?;
    let mut out = Vec::new();
    let mut read_in = 0;
    for i in 0..z.len().min(500) {
        let Ok(f) = z.by_index(i) else { continue };
        let Some(path) = f.enclosed_name() else { continue };
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ics")) {
            continue;
        }
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut b = Vec::new();
        // what it says it unpacks to isn't believed
        if f.take(MOST - read_in + 1).read_to_end(&mut b).is_err() {
            continue;
        }
        read_in += b.len() as u64;
        if read_in > MOST {
            return Err("The .zip is too big for calendars.".into());
        }
        out.push(calendar(&words(&b), &name));
    }
    if out.is_empty() { Err("There's no calendar in that .zip.".into()) } else { Ok(out) }
}

// ── tables ──────────────────────────────────────────────────────────────────

fn rows(text: &str) -> Vec<Vec<String>> {
    let first = text.lines().next().unwrap_or("");
    let sep = [',', ';', '\t'].into_iter().max_by_key(|c| first.matches(*c).count()).unwrap_or(',');
    let mut out = vec![vec![String::new()]];
    let mut quoted = false;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        let row = out.last_mut().unwrap();
        let cell = row.last_mut().unwrap();
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            c if c == sep && !quoted => row.push(String::new()),
            '\r' if !quoted => {}
            '\n' if !quoted => out.push(vec![String::new()]),
            c => cell.push(c),
        }
        if out.len() > 200_000 {
            break;
        }
    }
    out.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    out
}

fn table(text: &str, name: &str) -> Option<Found> {
    let mut all = rows(text);
    if all.len() < 2 {
        return None;
    }
    let head: Vec<String> = all.remove(0).iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
    let title = col(&["subject", "title", "name", "event", "summary", "event name", "task name", "task"])?;
    let from = col(&["start date", "date", "start", "begin", "starts", "when", "due", "due date", "deadline"])?;
    let (from_t, to, to_t) = (col(&["start time"]), col(&["end date", "end", "ends", "finish"]), col(&["end time"]));
    let (whole, notes, place, private) = (col(&["all day event", "all day", "all-day"]), col(&["description", "notes", "details"]), col(&["location", "place", "where"]), col(&["private"]));
    let get = |r: &[String], i: Option<usize>| i.and_then(|i| r.get(i)).map(|s| s.trim().to_string()).unwrap_or_default();
    // whether 3/4 is in March or April: some line of the file says so
    let dates: Vec<String> = all.iter().flat_map(|r| [get(r, Some(from)), get(r, to)]).collect();
    let day_first = order(&dates);
    let mut items = Vec::new();
    for r in &all {
        let name = get(r, Some(title));
        let (a, b) = {
            let v = get(r, Some(from));
            // Notion's range is in one cell
            match v.split_once('→') {
                Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
                None => (v, get(r, to)),
            }
        };
        let Some((d, mut t)) = moment(&a, day_first) else { continue };
        if t.is_none() {
            t = hour(&get(r, from_t));
        }
        if name.is_empty() && notes.is_none() {
            continue;
        }
        let all_day = matches!(get(r, whole).to_lowercase().as_str(), "true" | "yes" | "1");
        let end = moment(&b, day_first);
        let end_t = end.and_then(|(_, t)| t).or_else(|| hour(&get(r, to_t))).or_else(|| hour(&b));
        let e_day = end.map_or(d, |(d, _)| d);
        let (s, e) = match t.filter(|_| !all_day) {
            Some(t) => {
                let s = d.and_time(t);
                let e = end_t.map_or(s + Duration::hours(1), |x| e_day.and_time(x));
                (When::here(s), When::here(if e < s { e + Duration::days(1) } else { e }.max(s)))
            }
            None => (When::Day(d), When::Day(e_day.max(d) + Duration::days(1))),
        };
        items.push(Item::make(&Event {
            uid: format!("{}@tubcal", hash(&format!("{name}|{a}|{b}|{}", get(r, from_t)))),
            start: Some(s),
            end: Some(e),
            title: name,
            place: get(r, place),
            notes: get(r, notes),
            private: get(r, private).eq_ignore_ascii_case("true"),
            ..Default::default()
        }));
    }
    (!items.is_empty()).then(|| Found { name: name.to_string(), tint: 0, items })
}

fn hash(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Day before month? Known from a number over twelve, else as people here write.
fn order(dates: &[String]) -> bool {
    for d in dates {
        let n: Vec<u32> = d.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).take(3).collect();
        if n.len() >= 2 && n[0] <= 31 {
            if n[0] > 12 {
                return true;
            }
            if n[1] > 12 && n[1] <= 31 {
                return false;
            }
        }
    }
    // the exports of Google and Outlook are American unless they say otherwise
    dates.iter().any(|d| d.contains('.')) || !dates.iter().any(|d| d.contains('/')) || !time::here().name().starts_with("America/") && dates.iter().all(|d| !d.contains('/'))
}

fn moment(s: &str, day_first: bool) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    for f in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%B %d, %Y %I:%M %p", "%b %d, %Y %I:%M %p", "%B %d, %Y %H:%M"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s.trim_end_matches('Z'), f) {
            return Some((t.date(), Some(t.time())));
        }
    }
    for f in ["%Y-%m-%d", "%Y/%m/%d", "%B %d, %Y", "%b %d, %Y", "%d %B %Y", "%d %b %Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Some((d, None));
        }
    }
    let (date, rest) = s.split_once(' ').unwrap_or((s, ""));
    let n: Vec<u32> = date.split(['/', '.', '-']).filter_map(|p| p.parse().ok()).collect();
    let &[a, b, y] = n.as_slice() else { return None };
    let y = if y < 100 { 2000 + y as i32 } else { y as i32 };
    let d = if day_first { NaiveDate::from_ymd_opt(y, b, a) } else { NaiveDate::from_ymd_opt(y, a, b) }?;
    Some((d, hour(rest)))
}

fn hour(s: &str) -> Option<NaiveTime> {
    let s = s.trim().to_uppercase().replace('\u{202f}', " ");
    ["%I:%M:%S %p", "%I:%M %p", "%I:%M%p", "%H:%M:%S", "%H:%M"].iter().find_map(|f| NaiveTime::parse_from_str(&s, f).ok())
}

// ── out again ───────────────────────────────────────────────────────────────

/// Some events and tasks as one file.
pub fn to_ics(name: &str, tint: u8, items: &[Item]) -> String {
    let mut out = Comp::calendar();
    if !name.is_empty() {
        out.set(Prop::words("X-WR-CALNAME", name));
        out.set(Prop::words("NAME", name));
    }
    if tint > 0 {
        out.set(Prop::new("X-APPLE-CALENDAR-COLOR", super::tint::hex(tint)));
        out.set(Prop::new("COLOR", super::tint::css(tint)));
    }
    let mut zones = std::collections::HashSet::new();
    let mut inside = Vec::new();
    for it in items {
        for c in &it.tree.comps {
            // a zone is written once, however many events are in it
            if c.name == "VTIMEZONE" {
                if zones.insert(c.text("TZID")) {
                    out.comps.push(c.clone());
                }
            } else {
                inside.push(c.clone());
            }
        }
    }
    out.comps.append(&mut inside);
    clean(&mut out);
    out.write()
}

/// Every calendar in a .zip, one file each.
pub fn to_zip(all: &[(String, u8, Vec<Item>)]) -> std::io::Result<Vec<u8>> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut names = std::collections::HashSet::new();
    for (name, tint, items) in all {
        let base = file_name(name);
        let mut n = base.clone();
        let mut i = 2;
        while !names.insert(n.to_lowercase()) {
            n = format!("{base} {i}");
            i += 1;
        }
        z.start_file(format!("{n}.ics"), how)?;
        z.write_all(to_ics(name, *tint, items).as_bytes())?;
    }
    Ok(z.finish()?.into_inner())
}

/// A name that every system takes for a file.
pub fn file_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(['.', ' ']).chars().take(80).collect::<String>();
    if n.is_empty() { "Calendar".into() } else { n }
}

/// A table for a spreadsheet: each time something is on, over a stretch.
pub fn to_csv(all: &[(String, u8, Vec<Item>)], from: i64, to: i64) -> String {
    let cell = |s: &str| {
        // a cell that begins like a formula is run by some spreadsheets
        let s = if s.starts_with(['=', '+', '-', '@', '\t']) { format!("'{s}") } else { s.to_string() };
        if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
    };
    let mut lines: Vec<(i64, String)> = Vec::new();
    for (name, _, items) in all {
        for it in items {
            if it.task() {
                continue;
            }
            for o in it.occs(from, to) {
                let e = &it.events[o.which];
                let (s, x) = (o.start.local(), o.end.local());
                let day = o.start.is_day();
                let last = if day { x - Duration::days(1) } else { x };
                let h = |t: NaiveDateTime| if day { String::new() } else { t.format("%H:%M").to_string() };
                let row = [e.title.clone(), s.format("%Y-%m-%d").to_string(), h(s), last.format("%Y-%m-%d").to_string(), h(x), if day { "True" } else { "False" }.into(), e.place.clone(), e.notes.clone(), name.clone()];
                lines.push((o.start.at(), row.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",")));
            }
        }
    }
    lines.sort_by_key(|(t, _)| *t);
    let mut out = String::from("Subject,Start Date,Start Time,End Date,End Time,All Day Event,Location,Description,Calendar\r\n");
    for (_, l) in lines {
        out += &l;
        out += "\r\n";
    }
    out
}

/// One event for somebody else: without your own answer to it, your reminders or its number.
pub fn to_share(it: &Item) -> String {
    let mut t = it.tree.clone();
    for c in &mut t.comps {
        c.comps.retain(|a| a.name != "VALARM");
    }
    clean(&mut t);
    t.write()
}

/// The file's calendars into one of yours, or each into a new one.
pub fn bring_in(c: &Connection, found: &[Found], into: Option<i64>) -> (usize, usize, Vec<i64>) {
    let (mut new, mut there, mut made) = (0, 0, vec![]);
    for f in found {
        let cal = into.unwrap_or_else(|| {
            let taken: Vec<u8> = store::calendars(c).iter().map(|x| x.tint).collect();
            let tint = if f.tint > 0 && !taken.contains(&f.tint) { f.tint } else { super::tint::unused(&taken) };
            let name = if f.name.trim().is_empty() { "Imported".to_string() } else { f.name.trim().to_string() };
            // the one that's there at the start, still empty, is what it's meant for
            if let Some(k) = store::calendars(c).into_iter().find(|k| k.own() && k.name == name && store::count(c, k.id) == 0) {
                return k.id;
            }
            let id = store::put_calendar(c, &store::Cal { name, tint, shown: true, events: true, tasks: true, remind: true, ..Default::default() });
            made.push(id);
            id
        });
        let (n, t) = store::import(c, cal, &f.items);
        new += n;
        there += t;
    }
    (new, there, made)
}

/// A copy that's its own: with another UID, so that both can be in one calendar.
pub fn copy_of(it: &Item) -> Item {
    let uid = new_uid();
    let mut it = it.clone();
    for i in 0..it.events.len() {
        let c = it.comp_mut(i);
        c.set(Prop::new("UID", uid.clone()));
        c.drop("X-TUBCAL-ID");
        c.drop("X-TUBCAL-ID-TAG");
        c.drop("X-TUBCAL-ID-COPY");
    }
    let tree = it.tree.clone();
    Item::of(tree).unwrap_or(it)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() {
        time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
    }

    fn shown(f: &Found) -> Vec<String> {
        f.items
            .iter()
            .map(|i| {
                let e = &i.events[0];
                format!("{} {} {}", e.title, e.start.unwrap().naive().format("%Y-%m-%d %H:%M"), e.end.unwrap().naive().format("%Y-%m-%d %H:%M"))
            })
            .collect()
    }

    #[test]
    fn tables_of_others() {
        here();
        let google = "Subject,Start Date,Start Time,End Date,End Time,All Day Event,Description,Location,Private\r\nFinal Exam,05/30/2027,10:00 AM,05/30/2027,1:00 PM,False,\"50 questions, two essays\r\nand \"\"more\"\"\",\"Columbia, Room 614\",True\r\nFair,06/01/2027,,06/02/2027,,True,,,\r\n";
        let f = &read(google.as_bytes(), "x").unwrap()[0];
        assert_eq!(shown(f), ["Final Exam 2027-05-30 10:00 2027-05-30 13:00", "Fair 2027-06-01 00:00 2027-06-03 00:00"]);
        assert_eq!((f.items[0].events[0].notes.as_str(), f.items[0].events[0].private), ("50 questions, two essays\nand \"more\"", true));
        let notion = "Name,Date,Tags\nLaunch,\"January 5, 2027 3:00 PM → 4:30 PM\",x\nOffsite,\"March 3, 2027 → March 5, 2027\",\nNo date,,\n";
        assert_eq!(shown(&read(notion.as_bytes(), "x").unwrap()[0]), ["Launch 2027-01-05 15:00 2027-01-05 16:30", "Offsite 2027-03-03 00:00 2027-03-06 00:00"]);
        let mine = "Title;Start;End\nVisit;13.02.2027 09:00;13.02.2027 10:00\n";
        assert_eq!(shown(&read(mine.as_bytes(), "x").unwrap()[0]), ["Visit 2027-02-13 09:00 2027-02-13 10:00"]);
        assert!(read(b"just words", "x").is_err() && read(b"a,b\n1,2\n", "x").is_err());
    }

    #[test]
    fn out_and_in_again() {
        here();
        let make = |t: &str, d: u32| Item::make(&Event { title: t.into(), start: Some(When::here(NaiveDate::from_ymd_opt(2027, 1, d).unwrap().and_hms_opt(9, 0, 0).unwrap())), ..super::super::event::blank(When::here(NaiveDate::from_ymd_opt(2027, 1, d).unwrap().and_hms_opt(9, 0, 0).unwrap())) });
        let items = vec![make("One", 4), make("=Two, too", 5)];
        let text = to_ics("Home: a/b", 3, &items);
        assert_eq!(text.matches("BEGIN:VTIMEZONE").count(), 1);
        let f = &read(text.as_bytes(), "file").unwrap()[0];
        assert_eq!((f.name.as_str(), f.tint, f.items.len()), ("Home: a/b", 3, 2));
        assert_eq!(f.items[0].events, items[0].events);
        let z = to_zip(&[("Home".into(), 1, items.clone()), ("home".into(), 2, items.clone()), ("a/b".into(), 0, vec![])]).unwrap();
        let f = read(&z, "").unwrap();
        assert_eq!(f.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Home", "home", "a/b"]);
        let from = time::day_start(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        let csv = to_csv(&[("Home".into(), 1, items)], from, from + 86_400 * 31);
        assert_eq!(csv.lines().nth(2).unwrap(), "\"'=Two, too\",2027-01-05,09:00,2027-01-05,10:00,False,,,Home");
        assert_eq!(shown(&read(csv.as_bytes(), "x").unwrap()[0])[0], "One 2027-01-04 09:00 2027-01-04 10:00");
    }

    #[test]
    fn names_for_files() {
        assert_eq!(file_name("../a:b?"), "a b");
        assert_eq!(file_name("///"), "Calendar");
    }
}

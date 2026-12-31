//! What the pages show: the boxes, a list's lines, a conversation and its letters.

use crate::blocks::Block;
use crate::bridge::Answer;
use crate::fmt;
use crate::mail::account;
use crate::mail::compose;
use crate::mail::gather::{self, ahead, long_when, when_short};
use crate::mail::parse::{self, Person};
use crate::mail::store::{self, Conv, Msg, Scope};
use crate::mail::work::Job;
use crate::mail::{imap, secret};
use crate::room::{conv_in, is_mine, room, send_job};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn nothing<T: Default>(v: Option<T>) -> T {
    v.unwrap_or_default()
}

/// How each account is doing.
pub fn state() -> Answer {
    let r = room();
    let rows: Vec<Value> = r
        .accounts
        .iter()
        .map(|a| {
            let st = r.status.get(&a.id).cloned().unwrap_or_default();
            json!({ "id": a.id, "name": a.shown_name(), "on": a.on, "tint": a.tint, "busy": st.busy, "trouble": st.trouble, "fine": st.fine_at })
        })
        .collect();
    Ok(json!(rows))
}

pub fn boxes(only: &str) -> Answer {
    let all = room().accounts.clone();
    let accounts: Vec<_> = all.iter().filter(|a| a.on && (only.is_empty() || a.id == only)).cloned().collect();
    let gmail = !accounts.is_empty() && accounts.iter().all(|a| a.kind == account::Kind::Gmail);
    let mine = |a: &str| only.is_empty() || a == only;
    let got = store::with(|db| {
        let inbox = gather::box_folders(db, &accounts, "inbox");
        let piles = gather::prefs().piles;
        let unread = store::unread_threads(db, &inbox, piles.then_some(parse::PEOPLE));
        let drafts = store::drafts(db).into_iter().filter(|d| mine(&d.1)).count();
        let outbox = store::outbox(db).into_iter().filter(|o| mine(&o.account)).count();
        let snoozed = store::snoozed(db).into_iter().filter(|x| mine(&x.0)).count();
        let has = |role: &str| accounts.iter().any(|a| store::folders(db, &a.id).iter().any(|f| f.role == role || (role == "archive" && f.role == "all")));
        let row = |key: &str, count: i64, loud: bool| json!({ "key": key, "label": gather::title_of(key, gmail), "count": count, "loud": loud });
        let mut rows = vec![row("inbox", unread, true), row("starred", 0, false)];
        if snoozed > 0 {
            rows.push(row("snoozed", snoozed as i64, false));
        }
        rows.push(row("drafts", drafts as i64, false));
        rows.push(row("sent", 0, false));
        if outbox > 0 {
            rows.push(row("outbox", outbox as i64, true));
        }
        if has("archive") {
            rows.push(row("archive", 0, false));
        }
        rows.push(row("junk", store::unread_threads(db, &gather::box_folders(db, &accounts, "junk"), None), false));
        rows.push(row("trash", 0, false));
        let mut folders = Vec::new();
        for a in &accounts {
            for f in store::folders(db, &a.id).into_iter().filter(|f| f.role.is_empty() && !imap::hidden_role(&f.role)) {
                let unread = if f.synced > 0 { store::unread_here(db, &a.id, &f.path) } else { f.unseen };
                folders.push(json!({ "key": format!("folder:{}\u{1f}{}", a.id, f.path), "label": f.name, "count": unread, "depth": f.depth, "account": a.id, "of": a.shown_name(), "open": f.selectable }));
            }
        }
        json!({ "boxes": rows, "folders": folders, "unread": unread })
    });
    got.ok_or("The mail on this phone can't be opened.".into())
}

fn face(p: &Person) -> (String, i32) {
    (gather::initial(p), gather::tint_of(&p.addr))
}

fn day_of(last: &mut String, t: i64) -> String {
    let h = gather::day_heading(t);
    if h == *last {
        return String::new();
    }
    *last = h.clone();
    h
}

fn no_subject(s: &str) -> &str {
    if s.trim().is_empty() { "(no subject)" } else { s.trim() }
}

fn row(c: &Conv, accounts: &[account::Account], sent: bool, multi: bool) -> Value {
    let (who, p) = gather::who_line(c, sent, &is_mine(accounts));
    let (initial, tint) = face(&p);
    let latest = c.here.first().or(c.all.last());
    let a = accounts.iter().find(|a| a.id == c.account);
    json!({
        "kind": "conv", "account": c.account, "thread": c.thread, "who": who, "address": p.addr, "initial": initial, "tint": tint,
        "count": if c.all.len() > 1 { c.all.len() } else { 0 }, "subject": no_subject(&c.subject),
        "snippet": c.all.iter().rev().find(|m| !m.snippet.is_empty()).map(|m| m.snippet.as_str()).unwrap_or(""),
        "when": when_short(c.latest), "at": c.latest, "unread": c.here.iter().any(|m| !m.flags.seen), "starred": c.all.iter().any(|m| m.flags.flagged),
        "files": c.all.iter().any(|m| m.attach), "answered": latest.is_some_and(|m| m.flags.answered),
        "of": if multi { a.map(|a| a.shown_name()).unwrap_or_default() } else { String::new() }, "tone": a.map(|a| a.tint).unwrap_or(0),
        // a draft another program keeps on the server, alone in its conversation
        "draft": if c.all.iter().all(|m| m.flags.draft) { c.here.first().map(|m| m.id).unwrap_or(0) } else { 0 },
    })
}

pub fn list(key: &str, only: &str, pile: i64, query: &str, limit: usize) -> Answer {
    let all = room().accounts.clone();
    let accounts: Vec<_> = all.iter().filter(|a| a.on && (only.is_empty() || a.id == only)).cloned().collect();
    let multi = all.iter().filter(|a| a.on).count() > 1 && only.is_empty();
    let query = query.trim();
    let piled = key == "inbox" && gather::prefs().piles && query.is_empty();
    let sent = matches!(key, "sent" | "drafts" | "outbox");
    let mine = |a: &str| accounts.iter().any(|x| x.id == a);
    let got = store::with(|db| {
        let mut rows: Vec<Value> = Vec::new();
        let mut piles = [0i64; 3];
        let mut more = false;
        let mut last = String::new();
        match key {
            "outbox" => {
                for o in store::outbox(db).into_iter().filter(|o| mine(&o.account)) {
                    let failed = o.state == "failed";
                    rows.push(json!({
                        "kind": "out", "id": o.id, "account": o.account, "who": format!("To {}", o.to_line), "initial": "→", "tint": gather::tint_of(&o.to_line),
                        "subject": no_subject(&o.subject), "when": when_short(o.at), "at": o.at, "note": out_state(&o), "bad": failed,
                    }));
                }
            }
            "snoozed" => {
                let skip = gather::skip_for(db, &accounts, key);
                for (a, t, until) in store::snoozed(db).into_iter().filter(|x| mine(&x.0)) {
                    if let Some(c) = store::conversation(db, &a, &t, skip.get(&a).map(Vec::as_slice).unwrap_or(&[])) {
                        let mut r = row(&c, &all, false, multi);
                        r["note"] = json!(format!("Back {}", ahead(until)));
                        r["when"] = json!(when_short(until));
                        rows.push(r);
                    }
                }
            }
            key => {
                // drafts written here, whose copies on the server aren't shown twice
                let mut copies: HashSet<(String, u32)> = HashSet::new();
                if key == "drafts" {
                    for (id, acc, j, updated) in store::drafts(db).into_iter().filter(|d| mine(&d.1)) {
                        let Ok(d) = serde_json::from_str::<compose::Draft>(&j) else { continue };
                        if let Some((_, _, uid)) = store::draft(db, &id).filter(|x| x.2 > 0) {
                            copies.insert((acc.clone(), uid as u32));
                        }
                        if d.is_empty() || (!query.is_empty() && !format!("{} {} {}", d.subject, d.text, d.to_line()).to_lowercase().contains(&query.to_lowercase())) {
                            continue;
                        }
                        let words = compose::plain_of(&d.text).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect::<String>();
                        rows.push(json!({
                            "kind": "draft", "key": id, "account": acc, "who": if d.to_line().is_empty() { "No recipients yet".to_string() } else { format!("To {}", d.to_line()) },
                            "initial": "✎", "tint": gather::tint_of(&acc), "subject": no_subject(&d.subject), "snippet": words, "when": when_short(updated), "at": updated, "files": !d.files.is_empty(),
                        }));
                    }
                }
                // a search looks through every folder (spam and the bin only when you search in them)
                let wide = !query.is_empty() && !matches!(key, "junk" | "trash" | "drafts") && !key.starts_with("folder:");
                let folders = gather::box_folders(db, &accounts, if wide { "starred" } else { key });
                let scope = Scope { folders: folders.clone(), starred: key == "starred", unread_only: false, query: query.into(), skip: gather::skip_for(db, &accounts, key), hide_snoozed: key == "inbox" };
                let mut taken = 0;
                for mut c in store::conversations(db, &scope, if piled { limit * 3 + 60 } else { limit + 1 }) {
                    {
                        let r = room();
                        c.here.retain(|m| !r.leaves(m) && !copies.contains(&(m.account.clone(), m.uid)));
                        c.all.retain(|m| !r.leaves(m));
                    }
                    let Some(first) = c.here.first() else { continue };
                    if piled && first.pile.clamp(0, 2) != pile {
                        continue;
                    }
                    if taken >= limit {
                        more = true;
                        break;
                    }
                    taken += 1;
                    let mut r = row(&c, &all, sent, multi);
                    r["day"] = json!(day_of(&mut last, c.latest));
                    rows.push(r);
                }
                if piled {
                    for (i, n) in piles.iter_mut().enumerate() {
                        *n = store::unread_threads(db, &folders, Some(i as i64));
                    }
                }
            }
        }
        json!({ "rows": rows, "piles": piles, "piled": piled, "more": more })
    });
    let mut v = got.ok_or("The mail on this phone can't be opened.")?;
    let gmail = !accounts.is_empty() && accounts.iter().all(|a| a.kind == account::Kind::Gmail);
    v["title"] = json!(gather::title_of(key, gmail));
    // the first look isn't through
    let r = room();
    v["first"] = json!(!accounts.is_empty() && accounts.iter().all(|a| r.status.get(&a.id).is_none_or(|x| x.fine_at == 0)) && v["rows"].as_array().is_some_and(Vec::is_empty));
    Ok(v)
}

fn out_state(o: &store::Out) -> String {
    if o.state == "failed" {
        format!("Not sent: {}", o.error)
    } else if o.state == "sending" {
        "Sending".into()
    } else if !o.error.is_empty() {
        format!("Waiting: {}", o.error)
    } else {
        format!("Goes {}", if o.at - fmt::now() < 120 { "in a moment".to_string() } else { ahead(o.at) })
    }
}

/// A conversation: what the page's head says, and a line for each letter.
pub fn conv(acc: &str, thread: &str, key: &str, query: &str) -> Answer {
    let c = conv_in(acc, thread, key, query).ok_or("That conversation is no longer here.")?;
    let accounts = room().accounts.clone();
    let mine = is_mine(&accounts);
    let latest = c.all.last().map(|m| m.id).unwrap_or(0);
    let mut leave = String::new();
    let letters: Vec<Value> = c
        .all
        .iter()
        .map(|m| {
            let me = mine(&m.from.addr);
            if !m.unsub.is_empty() && !me {
                leave = m.from.full();
            }
            let to: Vec<Person> = m.to.iter().chain(m.cc.iter()).cloned().collect();
            let to = gather::people_words(&to, true, &mine);
            json!({
                "id": m.id, "who": if me { "You".to_string() } else { m.from.full() }, "address": m.from.addr, "initial": gather::initial(&m.from), "tint": gather::tint_of(&m.from.addr),
                "to": if to.is_empty() { String::new() } else { format!("to {to}") }, "when": when_short(m.date), "long": long_when(m.date), "snippet": m.snippet,
                "unread": !m.flags.seen, "starred": m.flags.flagged, "mine": me, "draft": m.flags.draft, "folder": gather::folder_word(m, key, !query.is_empty()),
                "open": !m.flags.seen || m.id == latest || m.flags.draft,
            })
        })
        .collect();
    let (places, roles, snoozed) = nothing(store::with(|db| {
        let folders = store::folders(db, acc);
        let here: HashSet<&str> = c.here.iter().map(|m| m.folder.as_str()).collect();
        let places: Vec<Value> = folders
            .iter()
            .filter(|f| f.selectable && !imap::hidden_role(&f.role) && f.role != "drafts" && !here.contains(f.path.as_str()))
            .map(|f| {
                let label = match f.role.as_str() {
                    "all" => "All mail".to_string(),
                    r @ ("inbox" | "sent" | "archive" | "junk" | "trash") => gather::title_of(r, false),
                    _ => imap::shown_path(&f.path, &f.delim),
                };
                json!({ "path": f.path, "label": label, "role": f.role })
            })
            .collect();
        let roles: Vec<String> = folders.iter().filter(|f| here.contains(f.path.as_str())).map(|f| f.role.clone()).collect();
        let until = store::snoozed(db).into_iter().find(|x| x.0 == acc && x.1 == thread).map(|x| x.2);
        (places, roles, until)
    }));
    let is = |r: &str| roles.iter().any(|x| x == r);
    let mut who: Vec<String> = Vec::new();
    for m in &c.all {
        let w = if mine(&m.from.addr) { "you".to_string() } else { m.from.short() };
        if !who.contains(&w) {
            who.push(w);
        }
    }
    let of = accounts.iter().filter(|a| a.on).count() > 1;
    Ok(json!({
        "account": acc, "thread": thread, "subject": no_subject(&c.subject), "people": who.join(", "), "of": if of { accounts.iter().find(|a| a.id == acc).map(|a| a.shown_name()) } else { None },
        "letters": letters, "starred": c.all.iter().any(|m| m.flags.flagged), "unread": c.here.iter().any(|m| !m.flags.seen),
        "snoozed": snoozed.map(|t| format!("Snoozed until {}", ahead(t))), "leave": leave,
        "pile": if is("inbox") && gather::prefs().piles { c.here.first().map(|m| m.pile).unwrap_or(0) } else { -1 },
        "places": places, "bin": key == "trash" || is("trash"), "junk": key == "junk" || is("junk"), "inbox": is("inbox"),
    }))
}

// ── a letter's words ────────────────────────────────────────────────────────

/// Where pictures and files out of mail wait while they're looked at.
pub fn parts() -> PathBuf {
    crate::local::cache_dir().join("parts")
}

/// A part of a mail as a file, by its own name.
fn part_file(id: i64, raw: &[u8], f: &parse::FilePart) -> Option<PathBuf> {
    let path = parts().join(format!("{id}-{}", f.part)).join(parse::safe_name(&f.name));
    if !path.exists() {
        crate::local::write_private(&path, &parse::part_bytes(raw, f.part)?, false).ok()?;
    }
    Some(path)
}

/// Blocks for the page. A picture on the web that may not load is a gap that says so.
fn blocks(all: &[Block], pictures: bool, cids: &HashMap<String, String>) -> Vec<Value> {
    all.iter()
        .map(|b| match b {
            Block::Picture { url, caption } => match cids.get(url) {
                Some(path) => json!({ "k": "Picture", "url": path, "caption": caption }),
                None if url.starts_with("http") && !pictures => json!({ "k": "Held", "caption": caption }),
                None => json!(b),
            },
            b => json!(b),
        })
        .collect()
}

fn files(id: i64, raw: &[u8], l: &parse::Letter) -> Vec<Value> {
    l.files
        .iter()
        .filter(|f| !f.inline)
        .map(|f| {
            let photo = gather::is_photo(&f.mime, &f.name) && f.size < 40_000_000;
            json!({
                "part": f.part, "name": f.name, "size": gather::size_words(f.size as u64), "kind": gather::file_kind(&f.mime, &f.name), "mime": f.mime,
                "picture": photo.then(|| part_file(id, raw, f)).flatten(),
            })
        })
        .collect()
}

fn body(id: i64, m: Option<&Msg>, raw: &[u8], pictures: bool) -> Value {
    let l = parse::letter(raw);
    let w = parse::words(&l, gather::cid_map(id, &l), gather::prefs().formatted);
    // pictures that came with the mail are shown from files of their own
    let mut own: HashMap<String, String> = HashMap::new();
    for b in w.blocks.iter().chain(w.earlier.iter()) {
        let Block::Picture { url, .. } = b else { continue };
        let Some(part) = url.strip_prefix(&format!("mail-part:{id}:")).and_then(|p| p.parse::<usize>().ok()) else { continue };
        if let Some(path) = l.files.iter().find(|f| f.part == part).and_then(|f| part_file(id, raw, f)) {
            own.insert(url.clone(), path.to_string_lossy().into_owned());
        }
    }
    let invite = l.invite.as_ref().map(|i| {
        let me = m.and_then(|m| crate::room::account(&m.account)).map(|a| a.identities().into_iter().map(|i| i.address).collect::<Vec<_>>());
        json!({ "title": if i.summary.is_empty() { "Invitation" } else { &i.summary }, "when": if i.when > 0 { long_when(i.when).split(" (").next().unwrap_or("").to_string() } else { String::new() }, "at": i.when, "place": i.place,
            // for the Calendar, if it's here
            "ics": if me.is_some() { &i.ics } else { "" }, "from": m.map_or("", |m| &m.from.addr), "me": me.unwrap_or_default() })
    });
    json!({
        "blocks": blocks(&w.blocks, pictures, &own), "earlier": blocks(&w.earlier, pictures, &own), "signature": w.signature,
        "held": if pictures { 0 } else { w.remote }, "files": files(id, raw, &l), "invite": invite,
    })
}

pub fn letter(id: i64, pictures: bool) -> Answer {
    let (m, raw, kind) = store::with(|db| {
        let m = store::msg(db, id)?;
        let (raw, kind) = (store::body(db, id), store::sender_pictures(db, &m.from.addr));
        Some((m, raw, kind))
    })
    .flatten()
    .ok_or("That mail is no longer here.")?;
    let details = gather::header_lines(&m, None);
    let Some(raw) = raw else {
        let mut r = room();
        if let Some(t) = r.lost.remove(&id) {
            return Ok(json!({ "trouble": t, "details": details }));
        }
        let ask = r.asked.insert(id);
        drop(r);
        if ask {
            send_job(&m.account, Job::Body(id));
        }
        return Ok(json!({ "coming": true, "details": details }));
    };
    let accounts = room().accounts.clone();
    let allowed = pictures || kind || gather::prefs().pictures == "always" || is_mine(&accounts)(&m.from.addr);
    let mut v = body(id, Some(&m), &raw, allowed);
    v["details"] = json!(details);
    Ok(v)
}

/// A mail that waits to go.
pub fn out(id: i64) -> Answer {
    let o = store::with(|db| store::out(db, id)).flatten().ok_or("Already sent.")?;
    let l = parse::letter(&o.raw);
    let me = l.head.from.clone();
    let accounts = room().accounts.clone();
    let mut v = body(-id, None, &o.raw, true);
    v["subject"] = json!(no_subject(&o.subject));
    v["state"] = json!(out_state(&o));
    v["bad"] = json!(o.state == "failed");
    v["who"] = json!(me.full());
    v["address"] = json!(me.addr);
    v["initial"] = json!(gather::initial(&me));
    v["tint"] = json!(gather::tint_of(&me.addr));
    v["to"] = json!(format!("to {}", gather::people_words(&l.head.to, false, &is_mine(&accounts))));
    Ok(v)
}

/// The mail as it came. A very long one is cut: what matters is at the top.
pub fn source(id: i64) -> Answer {
    let raw = store::with(|db| store::body(db, id)).flatten().ok_or("This mail hasn't fully downloaded yet.")?;
    Ok(json!(String::from_utf8_lossy(&raw).chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).take(120_000).collect::<String>()))
}

/// A file out of a mail, where Kotlin can hand it on.
pub fn file(id: i64, part: usize) -> Answer {
    let raw = if id < 0 { store::with(|db| store::out(db, -id)).flatten().map(|o| o.raw) } else { store::with(|db| store::body(db, id)).flatten() };
    let raw = raw.ok_or("This mail hasn't fully downloaded yet.")?;
    let l = parse::letter(&raw);
    let f = l.files.iter().find(|f| f.part == part).ok_or("That file isn't in the mail.")?;
    let path = part_file(id, &raw, f).ok_or("The file couldn't be read from the mail.")?;
    Ok(json!({ "path": path, "name": parse::safe_name(&f.name), "mime": f.mime }))
}

pub fn preview(v: &Value) -> Answer {
    let d: compose::Draft = serde_json::from_value(v.clone()).map_err(|_| "This draft can't be read.")?;
    let sig = room().accounts.iter().find(|a| a.id == d.account).map(|a| a.signature.clone()).unwrap_or_default();
    let cids: HashMap<String, String> = d
        .files
        .iter()
        .filter(|f| !f.cid.is_empty())
        .map(|f| {
            let at = if f.path.is_empty() {
                let raw = store::with(|db| store::body(db, f.row)).flatten().unwrap_or_default();
                let l = parse::letter(&raw);
                l.files.iter().find(|x| x.part == f.part).and_then(|x| part_file(f.row, &raw, x)).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
            } else {
                f.path.clone()
            };
            (f.cid.clone(), at)
        })
        .collect();
    let same = cids.values().map(|p| (p.clone(), p.clone())).collect();
    Ok(json!(blocks(&gather::preview(&d, &sig, cids), true, &same)))
}

/// The people you write to, as you type.
pub fn people(typed: &str, but: &Value) -> Answer {
    let but: HashSet<String> = but.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_lowercase).collect();
    let found = if typed.trim().is_empty() { Vec::new() } else { nothing(store::with(|db| store::find_people(db, typed.trim(), 12))) };
    Ok(json!(
        found
            .into_iter()
            .filter(|p| !but.contains(&p.addr.to_lowercase()))
            .take(6)
            .map(|p| {
                let who = Person { name: p.name.clone(), addr: p.addr.clone() };
                let (initial, tint) = face(&who);
                json!({ "name": if p.name.is_empty() { p.addr.split('@').next().unwrap_or("") } else { &p.name }, "addr": p.addr, "initial": initial, "tint": tint,
                    "note": if p.sent > 3 { "you write to them often" } else if p.sent > 0 { "you've written to them" } else { "" } })
            })
            .collect::<Vec<_>>()
    ))
}

// ── for Today, notices, search and Settings ─────────────────────────────────

/// Unread mail from people, for Today.
pub fn waiting(most: usize) -> Answer {
    let accounts = room().accounts.clone();
    let on: Vec<_> = accounts.iter().filter(|a| a.on).cloned().collect();
    let multi = on.len() > 1;
    let piles = gather::prefs().piles;
    let got = store::with(|db| {
        let folders = gather::box_folders(db, &on, "inbox");
        let pile = piles.then_some(parse::PEOPLE);
        let scope = Scope { folders: folders.clone(), unread_only: true, skip: gather::skip_for(db, &on, "inbox"), hide_snoozed: true, ..Default::default() };
        let rows: Vec<Value> = store::conversations(db, &scope, most * 6)
            .iter()
            .filter(|c| !piles || c.here.first().is_some_and(|m| m.pile == parse::PEOPLE))
            .take(most)
            .map(|c| row(c, &accounts, false, multi))
            .collect();
        json!({ "count": store::unread_threads(db, &folders, pile), "rows": rows, "accounts": on.len() })
    });
    Ok(got.unwrap_or(json!({ "count": 0, "rows": [], "accounts": on.len() })))
}

/// New mail, for a notice: by your choice only from people, and nothing read meanwhile.
pub fn fresh(ids: &Value) -> Answer {
    let ids: Vec<i64> = ids.as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    let p = gather::prefs();
    let msgs: Vec<Msg> = nothing(store::with(|db| store::msgs(db, &ids)));
    Ok(json!(
        msgs.iter()
            .filter(|m| !m.flags.seen && p.notify != "none" && (p.notify == "all" || m.pile == parse::PEOPLE))
            .map(|m| json!({ "id": m.id, "account": m.account, "thread": m.thread, "who": m.from.full(), "short": m.from.short(), "subject": no_subject(&m.subject), "snippet": m.snippet, "at": m.date }))
            .collect::<Vec<_>>()
    ))
}

pub fn find(words: &str, most: usize) -> Answer {
    let accounts = room().accounts.clone();
    let on: Vec<_> = accounts.iter().filter(|a| a.on).cloned().collect();
    let multi = on.len() > 1;
    let rows = store::with(|db| {
        let scope = Scope { folders: gather::box_folders(db, &on, "starred"), query: words.trim().into(), skip: gather::skip_for(db, &on, "starred"), ..Default::default() };
        store::conversations(db, &scope, most).iter().map(|c| row(c, &accounts, false, multi)).collect::<Vec<_>>()
    });
    Ok(json!(rows.unwrap_or_default()))
}

pub fn accounts() -> Answer {
    let r = room();
    Ok(json!(
        r.accounts
            .iter()
            .map(|a| {
                let st = r.status.get(&a.id).cloned().unwrap_or_default();
                let needs = if a.oauth() { secret::get(&a.id, "refresh").is_none() } else { secret::get(&a.id, "password").is_none() };
                let words = if needs {
                    if a.oauth() { "Sign in with Microsoft to continue.".to_string() } else { "Enter its password again.".into() }
                } else if !st.trouble.is_empty() {
                    st.trouble.clone()
                } else if !st.busy.is_empty() {
                    st.busy.clone()
                } else if st.fine_at > 0 {
                    format!("Checked {}", fmt::short_ago(st.fine_at))
                } else {
                    "Not checked yet".into()
                };
                json!({
                    "id": a.id, "kind": a.kind.key(), "of": a.kind.name(), "address": a.address, "name": a.shown_name(), "tint": a.tint, "on": a.on, "state": words, "bad": needs || !st.trouble.is_empty(), "signature": a.signature,
                    "from": a.identities().iter().map(|i| json!({ "address": i.address, "name": i.name })).collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>()
    ))
}

/// How much is kept.
pub fn copy() -> Answer {
    let (all, whole) = nothing(store::with(store::counts));
    Ok(json!({ "mails": all, "whole": whole, "size": gather::size_words(store::size_on_disk()) }))
}

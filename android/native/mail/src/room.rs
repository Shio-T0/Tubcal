//! What goes on in the room: the accounts and their threads, what's done to mail, and
//! what's written.

use crate::bridge::{Answer, s, tell};
use crate::mail::account::{self, Account};
use crate::mail::compose::{self, Draft};
use crate::mail::{gather, invites};
use crate::mail::net::{self, MailError, Trouble};
use crate::mail::store::{self, Conv, Msg};
use crate::mail::work::{self, Event, Hands, Job};
use crate::mail::{oauth, parse, secret};
use crate::{agenda, fmt, local};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Room {
    pub accounts: Vec<Account>,
    pub hands: HashMap<String, Hands>,
    pub status: HashMap<String, Status>,
    /// Rows on their way out of a folder: out of sight there until the server says.
    leaving: HashMap<i64, (String, Instant)>,
    pub asked: HashSet<i64>,
    pub lost: HashMap<i64, String>,
    awake: bool,
    pinned: Vec<(String, u16, String)>,
    doors: HashMap<u16, u16>,
}

#[derive(Default, Clone)]
pub struct Status {
    pub busy: String,
    pub trouble: String,
    pub fine_at: i64,
}

impl Room {
    pub fn leaves(&self, m: &Msg) -> bool {
        self.leaving.get(&m.id).is_some_and(|(from, at)| *from == m.folder && at.elapsed() < Duration::from_secs(30))
    }

    fn hide<'a>(&mut self, all: impl Iterator<Item = &'a Msg>) {
        let now = Instant::now();
        self.leaving.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(30));
        self.leaving.extend(all.map(|m| (m.id, (m.folder.clone(), now))));
    }
}

static ROOM: LazyLock<Mutex<Room>> = LazyLock::new(Default::default);

pub fn room() -> MutexGuard<'static, Room> {
    ROOM.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn account(id: &str) -> Option<Account> {
    room().accounts.iter().find(|a| a.id == id).cloned()
}

/// A letter about a date, from the Calendar.
pub fn date(a: &Value) -> Answer {
    let l = agenda::Letter {
        from: s(a, "from").into(),
        to: a["to"].as_array().into_iter().flatten().map(|p| (s(p, "name").to_string(), s(p, "mail").to_string())).collect(),
        subject: s(a, "subject").into(),
        words: s(a, "words").into(),
        ics: s(a, "ics").into(),
        method: match s(a, "method") {
            "REPLY" => "REPLY",
            "CANCEL" => "CANCEL",
            _ => "REQUEST",
        },
    };
    let all = room().accounts.clone();
    invites::send(&all, &l).map(|()| Value::Null)
}

pub fn is_mine(all: &[Account]) -> impl Fn(&str) -> bool + '_ {
    |addr| all.iter().any(|a| a.is_mine(addr))
}

pub fn open() -> Result<(), String> {
    store::open().map_err(|e| format!("The mail on this phone can't be opened ({e})."))?;
    room().accounts = account::load();
    // files that were opened from mail last time
    let _ = std::fs::remove_dir_all(crate::show::parts());
    sweep();
    work::start_outbox(Box::new(|o: &store::Out| {
        let a = account::load().into_iter().find(|a| a.id == o.account)?;
        let db = store::open().ok()?;
        let sent = store::folder_by_role(&db, &a.id, "sent").map(|f| f.path);
        Some((a, sent))
    }));
    work::poke_outbox();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(20));
        let Ok(db) = store::open() else { return };
        let p = work::plan();
        if p.days > 0 {
            let before = fmt::now() - p.days * 86400;
            store::drop_bodies_before(&db, before - 30 * 86400);
            store::drop_messages_before(&db, before - 60 * 86400);
        }
    });
    Ok(())
}

pub fn choices(all: Value) -> Answer {
    local::set("mail", all);
    work::set_plan(gather::plan_of(&gather::prefs()));
    Ok(Value::Null)
}

/// Where a port of the computer's is met on this phone, while it's connected.
pub fn door(port: u16) -> u16 {
    room().doors.get(&port).copied().unwrap_or(port)
}

pub fn doors(v: &Value) -> Answer {
    let doors: HashMap<u16, u16> = v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_u64()? as u16))).collect();
    room().doors = doors;
    Ok(Value::Null)
}

pub fn open_web(url: &str) {
    tell(json!({ "what": "web", "url": url }));
}

// ── the threads ─────────────────────────────────────────────────────────────

pub fn awake(on: bool) -> Answer {
    let mut r = room();
    r.awake = on;
    if on {
        let new: Vec<Account> = r.accounts.iter().filter(|a| a.on && !r.hands.contains_key(&a.id)).cloned().collect();
        for a in new {
            r.hands.insert(a.id.clone(), work::start(a));
        }
        drop(r);
        work::poke_outbox();
    } else {
        for (_, h) in r.hands.drain() {
            h.stop();
        }
        // what was asked of threads that are gone is asked again
        r.asked.clear();
        r.status.values_mut().for_each(|x| x.busy.clear());
    }
    Ok(Value::Null)
}

/// The accounts changed: threads for the new ones, none for the ones gone or off.
fn changed() {
    let accounts = account::load();
    let mut r = room();
    let old = std::mem::replace(&mut r.accounts, accounts.clone());
    for a in &old {
        let now = accounts.iter().find(|x| x.id == a.id);
        let same = now.is_some_and(|n| n.on && serde_json::to_string(n).ok() == serde_json::to_string(a).ok());
        if !same {
            if let Some(h) = r.hands.remove(&a.id) {
                h.stop();
            }
        }
        if now.is_none() {
            r.status.remove(&a.id);
            let id = a.id.clone();
            std::thread::spawn(move || {
                if let Ok(db) = store::open() {
                    store::forget_account(&db, &id);
                }
                tell(json!({ "what": "changed", "folders": true }));
            });
        }
    }
    let on = r.awake;
    drop(r);
    if on {
        let _ = awake(true);
    }
    tell(json!({ "what": "changed", "folders": true }));
}

pub fn send_job(account: &str, job: Job) {
    let mut r = room();
    if !r.hands.contains_key(account) {
        // something done from a notice, say, with the room asleep
        let Some(a) = r.accounts.iter().find(|a| a.id == account && a.on).cloned() else { return };
        r.hands.insert(a.id.clone(), work::start(a));
    }
    if let Some(h) = r.hands.get(account) {
        let _ = h.act.send(job);
    }
}

pub fn look(who: Option<String>, folder: Option<String>) -> Answer {
    let r = room();
    for (id, h) in r.hands.iter().filter(|(id, _)| who.as_ref().is_none_or(|w| w == *id)) {
        let _ = id;
        let _ = h.look.send(Job::Look { only: folder.clone().map(|f| vec![f]) });
    }
    drop(r);
    work::poke_outbox();
    Ok(Value::Null)
}

/// What's new in each inbox, with Tubcal closed. The threads say it as they'd say it
/// any time (`Fresh`).
pub fn check() -> Answer {
    let (accounts, awake) = {
        let r = room();
        (r.accounts.iter().filter(|a| a.on).cloned().collect::<Vec<_>>(), r.awake)
    };
    if !awake {
        let looks: Vec<_> = accounts.into_iter().map(|a| std::thread::spawn(move || {
            if let Err(e) = work::look_once(&a) {
                on_event(Event::Trouble { account: a.id.clone(), err: e });
            }
        })).collect();
        for l in looks {
            let _ = l.join();
        }
    }
    work::poke_outbox();
    // what's due goes before Android puts Tubcal to sleep again
    let until = Instant::now() + Duration::from_secs(40);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(600));
        let going = store::with(|db| store::outbox(db).iter().any(|o| o.state == "sending" || (o.state != "failed" && o.at <= fmt::now()))).unwrap_or(false);
        if !going {
            break;
        }
    }
    Ok(json!({ "next": next() }))
}

/// When the next mail goes out by itself.
pub fn next() -> Option<i64> {
    store::with(|db| store::outbox(db).iter().filter(|o| o.state != "failed").map(|o| o.at).min()).flatten()
}

/// Files put with a mail are copied into a folder by its draft's name: those of drafts
/// that are neither kept nor on their way aren't needed any more.
fn sweep() {
    let Ok(all) = std::fs::read_dir(local::state_dir().join("attach")) else { return };
    let Some(kept) = store::with(|db| {
        let mut ids: Vec<String> = store::drafts(db).into_iter().map(|d| d.0).collect();
        ids.extend(store::outbox(db).iter().filter_map(|o| serde_json::from_str::<Draft>(&o.draft).ok()).map(|d| d.id));
        ids
    }) else {
        return;
    };
    for d in all.flatten() {
        if !kept.iter().any(|id| d.file_name().to_string_lossy() == *id) {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}

pub fn on_event(ev: Event) {
    match ev {
        Event::Changed { folders, .. } => {
            tell(json!({ "what": "changed", "folders": folders }));
        }
        Event::Busy { account, words } => {
            room().status.entry(account).or_default().busy = words;
            tell(json!({ "what": "state" }));
        }
        Event::Fine { account } => {
            {
                let mut r = room();
                let st = r.status.entry(account).or_default();
                st.busy.clear();
                st.trouble.clear();
                st.fine_at = fmt::now();
            }
            tell(json!({ "what": "state" }));
        }
        Event::Trouble { account, err } => {
            {
                let mut r = room();
                // what was to go is where it was
                r.leaving.clear();
                let st = r.status.entry(account).or_default();
                st.busy.clear();
                st.trouble = err.words;
            }
            tell(json!({ "what": "state" }));
        }
        Event::Fresh { account, ids } => tell(json!({ "what": "fresh", "account": account, "ids": ids })),
        Event::Sent { out, ok, words } => tell(json!({ "what": "sent", "out": out, "ok": ok, "words": words, "told": ok && gather::told(out) })),
        Event::Answered { reply } => {
            if let Some((a, row)) = reply.split_once('\u{1f}').and_then(|(a, r)| Some((a, r.parse::<i64>().ok()?))) {
                // on the outbox's own thread, whose connection isn't `with`'s
                flag(a, &[row], "\\Answered", true);
            }
        }
        Event::NoBody { id, words } => {
            {
                let mut r = room();
                r.lost.insert(id, words);
                r.asked.remove(&id);
            }
            tell(json!({ "what": "changed", "folders": false }));
        }
    }
}

// ── what's done to mail ─────────────────────────────────────────────────────

fn flag(account: &str, ids: &[i64], flag: &'static str, on: bool) {
    if ids.is_empty() {
        return;
    }
    store::with(|db| {
        for id in ids {
            if let Some(m) = store::msg(db, *id) {
                let mut f = m.flags;
                match flag {
                    "\\Seen" => f.seen = on,
                    "\\Flagged" => f.flagged = on,
                    "\\Answered" => f.answered = on,
                    _ => {}
                }
                store::set_flags(db, *id, f);
            }
        }
    });
    send_job(account, Job::Flag { ids: ids.to_vec(), flag, on });
    tell(json!({ "what": "changed", "folders": false }));
}

pub fn read(ids: &Value, on: bool) -> Answer {
    let ids: Vec<i64> = ids.as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    let msgs = store::with(|db| store::msgs(db, &ids)).unwrap_or_default();
    let mut by: HashMap<String, Vec<i64>> = HashMap::new();
    for m in msgs.iter().filter(|m| m.flags.seen != on) {
        by.entry(m.account.clone()).or_default().push(m.id);
    }
    for (a, ids) in by {
        flag(&a, &ids, "\\Seen", on);
    }
    Ok(Value::Null)
}

/// A conversation as the box shows it: what's in the box, and all of it.
pub fn conv_in(account: &str, thread: &str, key: &str, query: &str) -> Option<Conv> {
    let accounts = room().accounts.clone();
    store::with(|db| {
        let skip = gather::skip_for(db, &accounts, key).remove(account).unwrap_or_default();
        let mut c = store::conversation(db, account, thread, &skip)?;
        let wide = matches!(key, "snoozed" | "starred" | "") || (!query.is_empty() && !matches!(key, "junk" | "trash") && !key.starts_with("folder:"));
        if !wide {
            let folders = gather::box_folders(db, &accounts, key);
            let here: Vec<Msg> = c.here.iter().filter(|m| folders.iter().any(|(a, f)| *a == m.account && *f == m.folder)).cloned().collect();
            // one that has left the box is still worth reading
            if !here.is_empty() {
                c.here = here;
            }
        }
        let r = room();
        c.all.retain(|m| !r.leaves(m));
        c.here.retain(|m| !r.leaves(m));
        (!c.all.is_empty()).then_some(c)
    })
    .flatten()
}

pub fn act(what: &str, to: &str, key: &str, query: &str, list: &Value) -> Answer {
    let convs: Vec<Conv> = list.as_array().into_iter().flatten().filter_map(|x| conv_in(s(x, "account"), s(x, "thread"), key, query)).collect();
    if convs.is_empty() {
        return Err("That conversation is no longer here.".into());
    }
    let many = |one: &str| if convs.len() == 1 { one.to_string() } else { format!("{one}: {} conversations", convs.len()) };
    let ids = |v: &[Msg], f: &dyn Fn(&Msg) -> bool| v.iter().filter(|m| f(m)).map(|m| m.id).collect::<Vec<i64>>();
    match what {
        "star" => {
            let on = !convs.iter().all(|c| c.all.iter().any(|m| m.flags.flagged));
            for c in &convs {
                // a star goes on the latest mail; taken off, it leaves every one
                let which = if on { c.here.first().or(c.all.last()).map(|m| vec![m.id]).unwrap_or_default() } else { ids(&c.all, &|m| m.flags.flagged) };
                flag(&c.account, &which, "\\Flagged", on);
            }
            Ok(json!({ "said": many(if on { "Starred" } else { "Star removed" }) }))
        }
        "read" | "unread" => {
            for c in &convs {
                if what == "read" {
                    flag(&c.account, &ids(&c.all, &|m| !m.flags.seen), "\\Seen", true);
                } else {
                    flag(&c.account, &c.here.first().map(|m| vec![m.id]).unwrap_or_default(), "\\Seen", false);
                }
            }
            Ok(json!({ "said": many(if what == "read" { "Marked as read" } else { "Marked as unread" }) }))
        }
        "archive" | "junk" | "trash" | "inbox" | "folder" => {
            let mut moves: Vec<Value> = Vec::new();
            for c in &convs {
                let to = if what == "folder" { Some(to.to_string()) } else { gather::role_path(&c.account, what) };
                let Some(to) = to else {
                    let name = match what {
                        "archive" => "archive",
                        "junk" => "spam",
                        "trash" => "bin",
                        w => w,
                    };
                    return Err(format!("This account has no {name} folder."));
                };
                let mut by: HashMap<String, Vec<i64>> = HashMap::new();
                for m in c.here.iter().filter(|m| m.folder != to) {
                    by.entry(m.folder.clone()).or_default().push(m.id);
                }
                let all: Vec<i64> = by.values().flatten().copied().collect();
                if all.is_empty() {
                    continue;
                }
                room().hide(c.here.iter().filter(|m| all.contains(&m.id)));
                send_job(&c.account, Job::Move { ids: all, to });
                moves.extend(by.into_iter().map(|(from, ids)| json!({ "account": c.account, "to": from, "ids": ids })));
            }
            let said = match what {
                "archive" => "Archived".to_string(),
                "junk" => "Moved to spam".into(),
                "trash" => "Moved to bin".into(),
                "inbox" => "Moved to inbox".into(),
                _ => format!("Moved to {}", crate::mail::imap::shown_path(to, "/")),
            };
            Ok(json!({ "said": many(&said), "moves": moves }))
        }
        "destroy" => {
            for c in &convs {
                let all: Vec<i64> = c.here.iter().map(|m| m.id).collect();
                room().hide(c.here.iter());
                send_job(&c.account, Job::Destroy { ids: all });
            }
            Ok(json!({ "said": many("Deleted permanently") }))
        }
        "snooze" => {
            let until = to.parse::<i64>().ok().filter(|t| *t > fmt::now()).or_else(|| gather::snooze_time(to)).ok_or("Pick a time to snooze it until.")?;
            store::with(|db| {
                for c in &convs {
                    if until == 0 { store::unsnooze(db, &c.account, &c.thread) } else { store::snooze(db, &c.account, &c.thread, until) }
                }
            });
            tell(json!({ "what": "changed", "folders": true }));
            Ok(json!({ "said": if until == 0 { "Snooze removed".to_string() } else { format!("Snoozed until {}", gather::ahead(until)) }, "until": until }))
        }
        "pile" => {
            let pile = to.parse::<i64>().unwrap_or(0);
            let from: Vec<String> = convs.iter().filter_map(|c| c.here.first()).map(|m| m.from.addr.clone()).collect();
            store::with(|db| from.iter().for_each(|f| store::set_sender_pile(db, f, pile)));
            tell(json!({ "what": "changed", "folders": true }));
            let name = match pile {
                parse::NEWS => "Newsletters",
                parse::NOTICES => "Notifications",
                _ => "People",
            };
            Ok(json!({ "said": format!("Mail from {} now goes to {name}", if from.len() == 1 { from[0].clone() } else { "them".into() }) }))
        }
        _ => Err("That can't be done to mail.".into()),
    }
}

/// Moves taken back, as `act` gave them.
pub fn undo(moves: &Value) -> Answer {
    for m in moves.as_array().into_iter().flatten() {
        let ids: Vec<i64> = m["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
        room().leaving.retain(|id, _| !ids.contains(id));
        send_job(s(m, "account"), Job::Move { ids, to: s(m, "to").to_string() });
    }
    Ok(Value::Null)
}

pub fn always_pictures(address: &str) -> Answer {
    store::with(|db| store::set_sender_pictures(db, address, true));
    Ok(Value::Null)
}

pub fn empty(key: &str, only: &str) -> Answer {
    if key != "trash" && key != "junk" {
        return Err("Only the bin and spam can be emptied.".into());
    }
    let accounts: Vec<String> = room().accounts.iter().filter(|a| a.on && (only.is_empty() || a.id == only)).map(|a| a.id.clone()).collect();
    for id in accounts {
        if let Some(path) = gather::role_path(&id, key) {
            send_job(&id, Job::Empty { path });
        }
    }
    Ok(Value::Null)
}

/// Off a mailing list: one press where the list allows it, a mail to it, or its page.
pub fn leave(acc: &str, thread: &str) -> Answer {
    let accounts = room().accounts.clone();
    let mine = is_mine(&accounts);
    let c = conv_in(acc, thread, "", "").ok_or("That conversation is no longer here.")?;
    let msg = c.all.iter().rev().find(|m| !m.unsub.is_empty() && !mine(&m.from.addr)).cloned().ok_or("This mail has no unsubscribe link.")?;
    let ways: Vec<&str> = msg.unsub.split_whitespace().collect();
    let https = ways.iter().find(|u| u.starts_with("https://"));
    let who = msg.from.full();
    if let (Some(url), true) = (https, msg.unsub_post) {
        return match crate::web::post_one_click(url)? {
            200..=299 => Ok(json!({ "said": format!("Unsubscribed from {who}. It can take a few days to stop.") })),
            code => Err(format!("The sender's site returned an error ({code}). Try the link in the mail.")),
        };
    }
    if let Some(to) = ways.iter().find(|u| u.starts_with("mailto:")) {
        let a = account(&msg.account).ok_or("That account no longer exists.")?;
        let d = gather::leaving(to, &a, &msg).ok_or("The unsubscribe address can't be read.")?;
        gather::leave(&d, &a)?;
        return Ok(json!({ "said": format!("Sent {who} an unsubscribe request.") }));
    }
    match https {
        Some(url) => Ok(json!({ "said": "", "page": url })),
        None => Err("This mail has no unsubscribe link.".into()),
    }
}

// ── writing ─────────────────────────────────────────────────────────────────

fn draft_of(v: &Value) -> Result<Draft, String> {
    serde_json::from_value(v.clone()).map_err(|_| "This draft can't be read.".to_string())
}

/// A draft for the composer, with what it shows about it.
fn written(d: &Draft, row: i64) -> Value {
    json!({ "draft": d, "row": row, "quote": d.quote.as_ref().map(gather::quote_line) })
}

/// The account a new mail goes from: the one you're looking at, or the first.
pub fn write(from: &str, to: &str) -> Answer {
    let a = {
        let r = room();
        r.accounts.iter().find(|a| a.on && a.id == from).or(r.accounts.iter().find(|a| a.on)).cloned()
    }
    .ok_or("Add a mail account first.")?;
    let mut d = Draft::blank(&a);
    d.plain = gather::prefs().plain_default;
    // "anna@example.org?subject=…&body=…", as links have it
    let (who, rest) = to.trim_start_matches("mailto:").split_once('?').unwrap_or((to.trim_start_matches("mailto:"), ""));
    let who = url::form_urlencoded::parse(format!("a={}", who.replace('+', "%2B")).as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or_default();
    d.to = compose::people_in(&who).into_iter().filter(|p| !p.addr.trim().is_empty()).collect();
    for (k, v) in url::form_urlencoded::parse(rest.replace('+', "%2B").as_bytes()) {
        match k.to_ascii_lowercase().as_str() {
            "subject" => d.subject = v.to_string(),
            "body" => d.text = v.to_string(),
            "to" => d.to.extend(compose::people_in(&v)),
            "cc" => d.cc.extend(compose::people_in(&v)),
            _ => {}
        }
    }
    Ok(written(&d, 0))
}

/// Where a conversation is by its mails' own names, which are the same on the computer.
pub fn place(ids: &Value) -> Value {
    let ids: Vec<&str> = ids.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let accounts = room().accounts.clone();
    store::with(|db| {
        ids.iter().find_map(|id| {
            accounts.iter().filter(|a| a.on).find_map(|a| {
                let t: String = db.query_row("SELECT thread FROM messages WHERE account = ?1 AND msgid = ?2 LIMIT 1", [a.id.as_str(), id], |r| r.get(0)).ok()?;
                Some(json!({ "account": a.id, "thread": t }))
            })
        })
    })
    .flatten()
    .unwrap_or(Value::Null)
}

/// A letter the Assistant wrote, as a draft: an answer where it answers one that's here.
pub fn letter(a: &Value) -> Answer {
    let at = place(&a["answers"]);
    let all = room().accounts.clone();
    let mine = is_mine(&all);
    let answered = store::with(|db| store::thread(db, s(&at, "account"), s(&at, "thread"), &[]).into_iter().rfind(|m| !m.flags.draft && !mine(&m.from.addr))).flatten();
    let mut v = match answered {
        Some(m) => answer(m.id, "reply")?,
        None => write("", "")?,
    };
    let to: Vec<parse::Person> = a["to"].as_array().into_iter().flatten().filter(|p| !s(p, "to").is_empty()).map(|p| parse::Person { name: s(p, "name").into(), addr: s(p, "to").into() }).collect();
    if !to.is_empty() {
        v["draft"]["to"] = json!(to);
    }
    if at.is_null() {
        v["draft"]["subject"] = s(a, "subject").into();
    }
    v["draft"]["text"] = s(a, "words").into();
    Ok(v)
}

pub fn answer(id: i64, how: &str) -> Answer {
    let (msg, raw) = store::with(|db| Some((store::msg(db, id)?, store::body(db, id)))).flatten().ok_or("That mail is no longer here.")?;
    let a = account(&msg.account).ok_or("That account no longer exists.")?;
    let p = gather::prefs();
    let mut d = match how {
        "forward" => compose::forward(&a, &msg, raw.as_deref()),
        "all" => compose::reply(&a, &msg, raw.as_deref(), true),
        _ => compose::reply(&a, &msg, raw.as_deref(), false),
    };
    if !p.quote && how != "forward" {
        d.quote = None;
    }
    d.plain = p.plain_default;
    Ok(written(&d, 0))
}

/// A draft kept here, one another program keeps on the server (`row`), or a mail out
/// of the outbox to go on with.
pub fn draft(id: &str, row: i64, out: i64) -> Answer {
    if out > 0 {
        let o = store::with(|db| {
            let o = store::out(db, out)?;
            if o.state != "sending" {
                store::unqueue(db, out);
            }
            Some(o)
        })
        .flatten()
        .ok_or("Already sent.")?;
        if o.state == "sending" {
            return Err("Too late. It's already being sent.".into());
        }
        tell(json!({ "what": "changed", "folders": true }));
        let d = match serde_json::from_str::<Draft>(&o.draft) {
            Ok(d) => d,
            Err(_) => gather::draft_from(&account(&o.account).ok_or("That account no longer exists.")?, &o.raw),
        };
        store::with(|db| store::put_draft(db, &d.id, &d.account, &serde_json::to_string(&d).unwrap_or_default()));
        return Ok(written(&d, 0));
    }
    if row > 0 {
        let (m, raw) = store::with(|db| Some((store::msg(db, row)?, store::body(db, row)))).flatten().ok_or("That draft is no longer here.")?;
        let Some(raw) = raw else {
            send_job(&m.account, Job::Body(row));
            return Err("This mail is still downloading. Try again in a moment.".into());
        };
        // the one this phone wrote is whole here, with its files
        let own = store::with(|db| {
            store::drafts(db).into_iter().filter(|d| d.1 == m.account).find_map(|d| {
                let (_, json, uid) = store::draft(db, &d.0)?;
                (uid > 0 && uid as u32 == m.uid).then(|| serde_json::from_str::<Draft>(&json).ok()).flatten()
            })
        })
        .flatten();
        let d = match own {
            Some(d) => d,
            None => gather::draft_from(&account(&m.account).ok_or("That account no longer exists.")?, &raw),
        };
        return Ok(written(&d, row));
    }
    let d = store::with(|db| store::draft(db, id)).flatten().and_then(|(_, j, _)| serde_json::from_str::<Draft>(&j).ok()).ok_or("That draft is no longer here.")?;
    Ok(written(&d, 0))
}

pub fn keep(v: &Value) -> Answer {
    let d = draft_of(v)?;
    if !d.is_empty() {
        store::with(|db| store::put_draft(db, &d.id, &d.account, &v.to_string()));
    }
    Ok(Value::Null)
}

/// The composer closes; what's worth keeping stays, here and among the server's drafts.
pub fn shut(v: &Value, row: i64) -> Answer {
    let d = draft_of(v)?;
    let server = (row > 0).then_some(row);
    if !d.worth_keeping() {
        gone(&d, server);
        return Ok(json!(false));
    }
    store::with(|db| store::put_draft(db, &d.id, &d.account, &v.to_string()));
    if gather::prefs().drafts_on_server {
        if let Some(a) = account(&d.account) {
            if let Some(job) = gather::copy_for_server(&d, &a) {
                send_job(&a.id, job);
            }
            if let Some(row) = server {
                send_job(&a.id, Job::Destroy { ids: vec![row] });
            }
        }
    }
    tell(json!({ "what": "changed", "folders": true }));
    Ok(json!(true))
}

/// A draft's copies go, and the files put with it.
fn gone(d: &Draft, server: Option<i64>) {
    let rows = gather::drop_copies(d, server);
    if !rows.is_empty() {
        send_job(&d.account, Job::Destroy { ids: rows });
    }
    tell(json!({ "what": "changed", "folders": true }));
}

pub fn discard(v: &Value, row: i64) -> Answer {
    gone(&draft_of(v)?, (row > 0).then_some(row));
    Ok(Value::Null)
}

/// A file Kotlin has copied into the room's folder, as part of a mail.
pub fn attach(path: &str, inline: bool) -> Answer {
    let mut f = compose::attach_file(std::path::Path::new(path))?;
    if inline {
        f.cid = format!("{}@tubcal", compose::new_id());
    }
    serde_json::to_value(f).map_err(|e| e.to_string())
}

pub fn send(v: &Value, row: i64, at: i64, sure: bool) -> Answer {
    let d = draft_of(v)?;
    let a = account(&d.account).ok_or("The sender account no longer exists. Pick another in From.")?;
    if d.everyone().is_empty() {
        return Err("Add a recipient.".into());
    }
    if let Some(bad) = d.everyone().into_iter().find(|r| !account::plausible(r)) {
        return Err(format!("\"{bad}\" isn't a valid address."));
    }
    if !sure && gather::misses_a_file(&d) {
        return Ok(json!({ "ask": "You mention an attachment, but nothing is attached." }));
    }
    let delay = if at > 0 { (at - fmt::now()).max(0) } else { gather::prefs().undo_send };
    let out = gather::queue(&d, &a, delay)?;
    gone(&d, (row > 0).then_some(row));
    let said = if at > 0 { format!("Will be sent {}.", gather::ahead(at)) } else if delay > 0 { format!("Sending in {delay} s.") } else { "Sending.".into() };
    Ok(json!({ "out": out, "said": said, "at": fmt::now() + delay }))
}

/// Not sent after all, and not lost: its words go back among the drafts.
pub fn unsend(out: i64) -> Answer {
    draft("", 0, out)
}

pub fn send_now(out: i64) -> Answer {
    store::with(|db| store::set_out_time(db, out, fmt::now()));
    work::poke_outbox();
    Ok(Value::Null)
}

// ── accounts ────────────────────────────────────────────────────────────────

/// A form to start from: an account that's here, or a kind and what the address tells.
pub fn form(id: &str, kind: &str, address: &str) -> Answer {
    use account::{Kind, Security, Server};
    if let Some(a) = account::load().into_iter().find(|a| a.id == id) {
        return Ok(json!({
            "id": a.id, "kind": a.kind.key(), "address": a.address, "name": a.name, "label": a.label, "login": if a.login == a.address { "" } else { &a.login },
            "imap_host": a.imap.host, "imap_port": a.imap.port.to_string(), "imap_sec": a.imap.security.key(),
            "smtp_host": a.smtp.host, "smtp_port": a.smtp.port.to_string(), "smtp_sec": a.smtp.security.key(),
            "save_sent": a.save_sent, "signature": a.signature, "aliases": gather::aliases_line(&a), "client_id": a.client_id, "note": gather::note_of(a.kind, &a.address),
            "has_password": secret::get(&a.id, "password").is_some(), "signed_in": a.oauth() && secret::get(&a.id, "refresh").is_some(),
        }));
    }
    let (kind, imap, smtp, sent, note) = match Kind::from_key(kind) {
        // the servers follow the address, and one of Gmail's or Outlook's is that kind
        Kind::Imap => {
            let p = account::preset(address);
            match gather::fixed_servers(p.kind) {
                Some((i, s, sent)) => (p.kind, i, s, sent, gather::note_of(p.kind, address)),
                None if address.contains('@') => (Kind::Imap, p.imap, p.smtp, p.save_sent, p.note.to_string()),
                None => (Kind::Imap, Server::new("", 993, Security::Tls), Server::new("", 465, Security::Tls), true, String::new()),
            }
        }
        k => {
            let (i, s, sent) = gather::fixed_servers(k).ok_or("Choose an account type.")?;
            (k, i, s, sent, gather::note_of(k, address))
        }
    };
    Ok(json!({
        "id": "", "kind": kind.key(), "address": address,
        "imap_host": imap.host, "imap_port": imap.port.to_string(), "imap_sec": imap.security.key(),
        "smtp_host": smtp.host, "smtp_port": smtp.port.to_string(), "smtp_sec": smtp.security.key(),
        "save_sent": sent, "note": note,
    }))
}

fn from_form(v: &Value) -> Result<(Account, Vec<Account>), String> {
    let f: gather::Form = serde_json::from_value(v["form"].clone()).map_err(|_| "The form can't be read.")?;
    let all = account::load();
    let existing = all.iter().find(|a| a.id == s(&v["form"], "id"));
    let pinned = room().pinned.clone();
    let a = gather::from_form(&f, existing, &pinned)?;
    Ok((a, all))
}

pub fn save(v: &Value) -> Answer {
    let (a, mut all) = from_form(v)?;
    if all.iter().any(|x| x.id != a.id && x.address.eq_ignore_ascii_case(&a.address)) {
        return Err("That account is already added.".into());
    }
    let pw = s(v, "password");
    if !pw.is_empty() && !a.oauth() {
        secret::set(&a.id, "password", pw)?;
    }
    if !a.oauth() && secret::get(&a.id, "password").is_none() {
        return Err("Enter the password.".into());
    }
    match all.iter_mut().find(|x| x.id == a.id) {
        Some(x) => *x = a.clone(),
        None => all.push(a.clone()),
    }
    account::save(&all);
    changed();
    Ok(json!({ "id": a.id, "sign_in": a.oauth() && secret::get(&a.id, "refresh").is_none() }))
}

/// Signs in with what the form says, before anything is kept.
pub fn check_form(v: &Value) -> Answer {
    let (a, _) = from_form(v)?;
    let typed = s(v, "password");
    let res = if typed.is_empty() || a.oauth() {
        gather::steps(&a)
    } else {
        // tried under a name of its own, then forgotten
        let mut t = a.clone();
        t.id = format!("{}-check", a.id);
        secret::set(&t.id, "password", typed)?;
        let r = gather::steps(&t);
        secret::forget(&t.id);
        r
    };
    match res {
        Ok(words) => Ok(json!({ "ok": true, "words": words })),
        Err((step, MailError { trouble: Trouble::Certificate { fingerprint, local: true }, words })) if !fingerprint.is_empty() => {
            Ok(json!({ "ok": false, "words": words, "step": step, "fingerprint": fingerprint, "shown": net::shown_fingerprint(&fingerprint) }))
        }
        Err((_, e)) => Err(e.words),
    }
}

/// Bridge's own certificate, trusted once: only for a server met at this phone's own
/// address, as the computer's Bridge is.
pub fn trust(v: &Value) -> Answer {
    let form = &v["form"];
    let fp = s(v, "fingerprint").to_string();
    let port = |k: &str| s(form, k).trim().parse::<u16>().unwrap_or(0);
    let mut some = false;
    for (host, port) in [(s(form, "imap_host").trim(), port("imap_port")), (s(form, "smtp_host").trim(), port("smtp_port"))] {
        if account::Server::new(host, port, account::Security::Tls).local() && !fp.is_empty() {
            room().pinned.push((host.to_string(), port, fp.clone()));
            some = true;
        }
    }
    if some { Ok(Value::Null) } else { Err("Only Bridge's certificate is trusted this way.".into()) }
}

/// Outlook, through the browser. Waits until it's done.
pub fn sign_in(id: &str) -> Answer {
    let a = account::load().into_iter().find(|a| a.id == id).ok_or("Save the account first.")?;
    oauth::sign_in(&a).map_err(|e| e.words)?;
    let hands = room().hands.remove(id);
    if let Some(h) = hands {
        h.stop();
    }
    changed();
    Ok(Value::Null)
}

pub fn remove(id: &str) -> Answer {
    let mut all = account::load();
    all.retain(|a| a.id != id);
    account::save(&all);
    secret::forget(id);
    oauth::forget(id);
    changed();
    Ok(Value::Null)
}

pub fn switch(id: &str, on: bool) -> Answer {
    let mut all = account::load();
    if let Some(a) = all.iter_mut().find(|a| a.id == id) {
        a.on = on;
    }
    account::save(&all);
    changed();
    Ok(Value::Null)
}

pub fn shift(id: &str, by: i32) -> Answer {
    let mut all = account::load();
    if let Some(i) = all.iter().position(|a| a.id == id) {
        let to = (i as i32 + by).clamp(0, all.len() as i32 - 1) as usize;
        let a = all.remove(i);
        all.insert(to, a);
        account::save(&all);
        changed();
    }
    Ok(Value::Null)
}

/// The copy on this phone goes, and is brought in again. Drafts and what waits to go stay.
pub fn forget_copy() -> Answer {
    let on = room().awake;
    awake(false)?;
    std::thread::sleep(Duration::from_millis(400));
    let db = store::open().map_err(|e| e.to_string())?;
    let kept: Vec<_> = store::drafts(&db);
    let out = store::outbox(&db);
    for a in account::load() {
        store::forget_account(&db, &a.id);
    }
    for (id, acc, json, _) in kept {
        store::put_draft(&db, &id, &acc, &json);
    }
    for o in out {
        let id = store::queue(&db, &o.account, o.at, &o.raw, &o.sender, &o.rcpt, &o.subject, &o.to_line, &o.draft, &o.reply);
        if o.state == "failed" {
            store::set_out_state(&db, id, &o.state, &o.error);
        }
    }
    let _ = db.execute_batch("VACUUM");
    {
        let mut r = room();
        r.asked.clear();
        r.lost.clear();
        r.status.clear();
    }
    awake(on)?;
    tell(json!({ "what": "changed", "folders": true }));
    Ok(Value::Null)
}

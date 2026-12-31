//! What's kept on this computer: `state/calendar/calendar.db` (SQLite, only your
//! account can read it). The accounts, the calendars, and everything in them, each
//! event as the iCalendar text it is on its server.
//!
//! Each thread opens its own connection; the interface keeps one. A change of
//! yours is written here first and goes out later (work.rs), so everything works
//! without a connection.

use super::event::{Answer, Event, Item};
use super::{merge, time};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Caldav,
    Google,
    Outlook,
    Notion,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub kind: Kind,
    /// Which preset it was made with: "icloud", "fastmail", "nextcloud".
    pub brand: String,
    pub name: String,
    /// What you sign in with.
    pub login: String,
    pub server: String,
    /// The addresses that are you, among an event's guests.
    pub mine: Vec<String>,
    /// The client ID a sign-in goes by.
    pub client: String,
    /// The server writes to an event's guests itself.
    pub sends: bool,
    pub trouble: String,
    /// It has to be signed in again.
    pub shut: bool,
    pub looked: i64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Cal {
    pub id: i64,
    /// Empty for one that's only here, or that's subscribed to.
    pub account: String,
    /// Its address or number on the server. One that's only here has a name of its own, the same
    /// on every device it's shared with (share.rs).
    pub remote: String,
    pub name: String,
    pub tint: u8,
    pub shown: bool,
    pub pos: i64,
    pub events: bool,
    pub tasks: bool,
    /// You can't change what's in it.
    pub fixed: bool,
    pub remind: bool,
    /// The reminders its server gives what has none of its own, in minutes before.
    pub usual: Vec<i64>,
    /// What you chose for something new instead: with an hour, and for whole days.
    pub bells: Option<[Vec<i64>; 2]>,
    /// Not synced: it's there on the server and stays there.
    pub off: bool,
    /// Where the last look left off.
    pub token: String,
    /// What it's called and coloured on the server: yours stay when you've chosen them.
    pub their_name: String,
    pub their_tint: u8,
    pub url: String,
    /// The address it belongs to, where one sign-in brings several people's (Notion).
    pub whose: String,
    pub trouble: String,
    pub looked: i64,
}

impl Cal {
    /// Only on this computer.
    pub fn own(&self) -> bool {
        self.account.is_empty() && self.url.is_empty()
    }
    pub fn feed(&self) -> bool {
        !self.url.is_empty()
    }
    pub fn takes(&self, task: bool) -> bool {
        !self.fixed && !self.off && if task { self.tasks } else { self.events }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sync {
    Same = 0,
    Changed = 1,
    Gone = 2,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Kept {
    pub id: i64,
    pub cal: i64,
    pub uid: String,
    pub task: bool,
    pub remote: String,
    pub etag: String,
    pub text: String,
    /// The text as the server last had it; empty for one it doesn't know.
    pub base: String,
    pub state: Sync,
    pub rev: i64,
    pub error: String,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS accounts (id TEXT PRIMARY KEY, pos INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS calendars (
    id INTEGER PRIMARY KEY, account TEXT NOT NULL DEFAULT '', remote TEXT NOT NULL DEFAULT '', name TEXT NOT NULL,
    tint INTEGER NOT NULL DEFAULT 1, shown INTEGER NOT NULL DEFAULT 1, pos INTEGER NOT NULL DEFAULT 0,
    events INTEGER NOT NULL DEFAULT 1, tasks INTEGER NOT NULL DEFAULT 1, fixed INTEGER NOT NULL DEFAULT 0,
    remind INTEGER NOT NULL DEFAULT 1, usual TEXT NOT NULL DEFAULT '[]', off INTEGER NOT NULL DEFAULT 0,
    token TEXT NOT NULL DEFAULT '', their_name TEXT NOT NULL DEFAULT '', their_tint INTEGER NOT NULL DEFAULT 0,
    url TEXT NOT NULL DEFAULT '', whose TEXT NOT NULL DEFAULT '', bells TEXT NOT NULL DEFAULT '', trouble TEXT NOT NULL DEFAULT '', looked INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS items (
    id INTEGER PRIMARY KEY, cal INTEGER NOT NULL, uid TEXT NOT NULL, task INTEGER NOT NULL DEFAULT 0,
    remote TEXT NOT NULL DEFAULT '', etag TEXT NOT NULL DEFAULT '', text TEXT NOT NULL, base TEXT NOT NULL DEFAULT '',
    state INTEGER NOT NULL DEFAULT 0, first INTEGER NOT NULL, last INTEGER NOT NULL, words TEXT NOT NULL DEFAULT '',
    done INTEGER NOT NULL DEFAULT 0, bells INTEGER NOT NULL DEFAULT 0, rev INTEGER NOT NULL DEFAULT 0,
    due INTEGER NOT NULL DEFAULT 0, tries INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '', seen INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS items_by_time ON items (cal, last, first);
CREATE INDEX IF NOT EXISTS items_by_uid ON items (uid);
CREATE INDEX IF NOT EXISTS items_by_remote ON items (cal, remote);
CREATE INDEX IF NOT EXISTS items_to_send ON items (state) WHERE state > 0;
CREATE TABLE IF NOT EXISTS rung (item INTEGER NOT NULL, day TEXT NOT NULL, mins INTEGER NOT NULL, at INTEGER NOT NULL, again INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (item, day, mins));
CREATE TABLE IF NOT EXISTS people (email TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', n INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS counter (one INTEGER PRIMARY KEY CHECK (one = 1), n INTEGER NOT NULL);
INSERT OR IGNORE INTO counter VALUES (1, 0);
"#;

pub fn dir() -> PathBuf {
    #[cfg(test)]
    if let Some(d) = TEST_DIR.with(|d| d.borrow().clone()) {
        return d;
    }
    crate::local::state_dir().join("calendar")
}

#[cfg(test)]
thread_local! {
    pub static TEST_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub fn open() -> rusqlite::Result<Connection> {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    let p = d.join("calendar.db");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
        // private from its first byte
        let _ = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&p);
    }
    let c = Connection::open(&p)?;
    c.busy_timeout(std::time::Duration::from_secs(8))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    c.execute_batch(SCHEMA)?;
    // one from before they had names of their own
    c.execute("UPDATE calendars SET remote=lower(hex(randomblob(16))) WHERE account='' AND url='' AND remote=''", [])?;
    Ok(c)
}

thread_local! {
    static UI: RefCell<Option<Connection>> = const { RefCell::new(None) };
    static READ: RefCell<HashMap<i64, (i64, Rc<Item>)>> = RefCell::default();
}

/// The interface's connection.
pub fn with<T>(f: impl FnOnce(&Connection) -> T) -> Option<T> {
    UI.with(|u| {
        let mut u = u.borrow_mut();
        if u.is_none() {
            *u = open().ok();
        }
        u.as_ref().map(f)
    })
}

fn next(c: &Connection) -> i64 {
    c.query_row("UPDATE counter SET n = n + 1 RETURNING n", [], |r| r.get(0)).unwrap_or(0)
}

// ── accounts ────────────────────────────────────────────────────────────────

pub fn accounts(c: &Connection) -> Vec<Account> {
    let Ok(mut q) = c.prepare("SELECT data FROM accounts ORDER BY pos, rowid") else { return vec![] };
    q.query_map([], |r| r.get::<_, String>(0)).map(|r| r.flatten().filter_map(|s| serde_json::from_str(&s).ok()).collect()).unwrap_or_default()
}

pub fn account(c: &Connection, id: &str) -> Option<Account> {
    c.query_row("SELECT data FROM accounts WHERE id=?", [id], |r| r.get::<_, String>(0)).ok().and_then(|s| serde_json::from_str(&s).ok())
}

pub fn put_account(c: &Connection, a: &Account) {
    let data = serde_json::to_string(a).unwrap_or_default();
    let _ = c.execute(
        "INSERT INTO accounts (id, pos, data) VALUES (?1, (SELECT ifnull(max(pos), 0) + 1 FROM accounts), ?2) ON CONFLICT (id) DO UPDATE SET data = ?2",
        params![a.id, data],
    );
}

/// Changes an account as it is now: another thread may have written it since you read it.
pub fn edit_account(c: &Connection, id: &str, f: impl FnOnce(&mut Account)) {
    if let Some(mut a) = account(c, id) {
        f(&mut a);
        put_account(c, &a);
    }
}

/// An account with the copies of its calendars.
pub fn forget_account(c: &Connection, id: &str) {
    for cal in calendars(c).iter().filter(|x| x.account == id) {
        forget_calendar(c, cal.id);
    }
    let _ = c.execute("DELETE FROM accounts WHERE id=?", [id]);
}

// ── calendars ───────────────────────────────────────────────────────────────

const CAL: &str = "id, account, remote, name, tint, shown, pos, events, tasks, fixed, remind, usual, off, token, their_name, their_tint, url, whose, trouble, looked, bells";

fn cal_of(r: &Row) -> rusqlite::Result<Cal> {
    Ok(Cal {
        id: r.get(0)?,
        account: r.get(1)?,
        remote: r.get(2)?,
        name: r.get(3)?,
        tint: r.get(4)?,
        shown: r.get(5)?,
        pos: r.get(6)?,
        events: r.get(7)?,
        tasks: r.get(8)?,
        fixed: r.get(9)?,
        remind: r.get(10)?,
        usual: serde_json::from_str(&r.get::<_, String>(11)?).unwrap_or_default(),
        off: r.get(12)?,
        token: r.get(13)?,
        their_name: r.get(14)?,
        their_tint: r.get(15)?,
        url: r.get(16)?,
        whose: r.get(17)?,
        trouble: r.get(18)?,
        looked: r.get(19)?,
        bells: serde_json::from_str(&r.get::<_, String>(20)?).ok(),
    })
}

pub fn calendars(c: &Connection) -> Vec<Cal> {
    let Ok(mut q) = c.prepare_cached(&format!("SELECT {CAL} FROM calendars ORDER BY pos, id")) else { return vec![] };
    q.query_map([], cal_of).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn calendar(c: &Connection, id: i64) -> Option<Cal> {
    c.query_row(&format!("SELECT {CAL} FROM calendars WHERE id=?"), [id], cal_of).ok()
}

/// Writes one down; a new one (id 0) gets its number and goes last.
pub fn put_calendar(c: &Connection, cal: &Cal) -> i64 {
    let usual = serde_json::to_string(&cal.usual).unwrap_or_else(|_| "[]".into());
    let bells = cal.bells.as_ref().and_then(|b| serde_json::to_string(b).ok()).unwrap_or_default();
    if cal.id == 0 {
        let remote = if cal.own() && cal.remote.is_empty() { super::event::new_uid() } else { cal.remote.clone() };
        let _ = c.execute(
            "INSERT INTO calendars (account, remote, name, tint, shown, pos, events, tasks, fixed, remind, usual, off, token, their_name, their_tint, url, whose, bells)
             VALUES (?,?,?,?,?,(SELECT ifnull(max(pos), 0) + 1 FROM calendars),?,?,?,?,?,?,?,?,?,?,?,?)",
            params![cal.account, remote, cal.name, cal.tint, cal.shown, cal.events, cal.tasks, cal.fixed, cal.remind, usual, cal.off, cal.token, cal.their_name, cal.their_tint, cal.url, cal.whose, bells],
        );
        return c.last_insert_rowid();
    }
    let _ = c.execute(
        "UPDATE calendars SET name=?, tint=?, shown=?, pos=?, events=?, tasks=?, fixed=?, remind=?, usual=?, off=?, their_name=?, their_tint=?, url=?, remote=?, bells=? WHERE id=?",
        params![cal.name, cal.tint, cal.shown, cal.pos, cal.events, cal.tasks, cal.fixed, cal.remind, usual, cal.off, cal.their_name, cal.their_tint, cal.url, cal.remote, bells, cal.id],
    );
    cal.id
}

pub fn show_calendar(c: &Connection, id: i64, on: bool) {
    let _ = c.execute("UPDATE calendars SET shown=? WHERE id=?", params![on, id]);
}

/// How a look went: where the next one starts, or what was in the way.
pub fn looked(c: &Connection, id: i64, token: Option<&str>, trouble: &str) {
    let _ = match token {
        Some(t) => c.execute("UPDATE calendars SET token=?, trouble=?, looked=? WHERE id=?", params![t, trouble, time::now(), id]),
        None => c.execute("UPDATE calendars SET trouble=? WHERE id=?", params![trouble, id]),
    };
}

pub fn forget_calendar(c: &Connection, id: i64) {
    let _ = c.execute("DELETE FROM rung WHERE item IN (SELECT id FROM items WHERE cal=?)", [id]);
    let _ = c.execute("DELETE FROM items WHERE cal=?", [id]);
    let _ = c.execute("DELETE FROM calendars WHERE id=?", [id]);
}

/// Everything in a calendar goes, to be fetched again; what you changed and hasn't
/// gone out yet stays.
pub fn empty(c: &Connection, id: i64) {
    let _ = c.execute("DELETE FROM items WHERE cal=? AND state=0", [id]);
    let _ = c.execute("UPDATE calendars SET token='' WHERE id=?", [id]);
}

/// The account's calendars as its server has them now: new ones come in, renamed
/// ones are renamed unless you named them, and those that are gone go.
pub fn set_calendars(c: &Connection, account: &str, theirs: &[Cal]) {
    let ours: Vec<Cal> = calendars(c).into_iter().filter(|x| x.account == account).collect();
    let mut taken: Vec<u8> = calendars(c).iter().map(|x| x.tint).collect();
    for t in theirs {
        match ours.iter().find(|o| o.remote == t.remote) {
            Some(o) => {
                let mut n = o.clone();
                if o.name == o.their_name {
                    n.name = t.name.clone();
                }
                if o.tint == o.their_tint && t.their_tint > 0 {
                    n.tint = t.their_tint;
                }
                (n.their_name, n.fixed, n.events, n.tasks) = (t.name.clone(), t.fixed, t.events, t.tasks);
                if t.their_tint > 0 {
                    n.their_tint = t.their_tint;
                }
                if n != *o {
                    put_calendar(c, &n);
                }
            }
            None => {
                let mut n = Cal { account: account.into(), their_name: t.name.clone(), ..t.clone() };
                // two calendars of one colour are hard to tell apart
                if n.their_tint == 0 || taken.contains(&n.their_tint) {
                    n.tint = super::tint::unused(&taken);
                } else {
                    n.tint = n.their_tint;
                }
                taken.push(n.tint);
                put_calendar(c, &n);
            }
        }
    }
    for o in ours {
        if !theirs.iter().any(|t| t.remote == o.remote) {
            // unless it holds something that never went out
            let waiting: i64 = c.query_row("SELECT count(*) FROM items WHERE cal=? AND state=1", [o.id], |r| r.get(0)).unwrap_or(0);
            if waiting == 0 {
                forget_calendar(c, o.id);
            } else {
                looked(c, o.id, None, "It's no longer on the server.");
            }
        }
    }
}

/// The same calendars by two ways would be there twice: the ones Notion brings are
/// switched off where their own account is here as well.
pub fn once_only(c: &Connection, new: &Account) {
    let all = accounts(c);
    let own: Vec<String> = all.iter().filter(|a| a.kind != Kind::Notion).flat_map(|a| a.mine.iter().cloned().chain([a.login.to_lowercase()])).collect();
    for mut k in calendars(c) {
        let notion = all.iter().any(|a| a.id == k.account && a.kind == Kind::Notion);
        if notion && !k.off && (new.kind != Kind::Notion || k.account == new.id) && own.iter().any(|m| m.eq_ignore_ascii_case(&k.whose)) {
            k.off = true;
            put_calendar(c, &k);
            empty(c, k.id);
        }
    }
}

/// A server that has no place for some of what you set here (a colour of its own,
/// reminders) gives the event back without it: it's kept from the copy that's here.
pub fn with_ours(c: &Connection, cal: i64, remote: &str, it: Item, alarms: bool) -> Item {
    match by_remote(c, cal, remote).and_then(|k| Item::read(&k.text)) {
        Some(old) => carry(&old, with_people(&old, it), alarms),
        None => it,
    }
}

/// The server's copy of something (`Item::copied`), with the people who are only known here.
pub fn with_people(old: &Item, it: Item) -> Item {
    let Some(name) = old.copied() else { return it };
    let mut new = it.as_copy(&name);
    for i in 0..it.events.len() {
        let day = |e: &Event| e.rid.as_ref().map(super::event::key);
        let Some(o) = old.events.iter().position(|o| day(o) == day(&it.events[i])).or_else(|| old.events.iter().position(|o| o.rid.is_none())) else { continue };
        let comp = new.comp_mut(i);
        comp.props.retain(|p| !PEOPLE.contains(&p.name.as_str()));
        comp.props.extend(old.comp(o).props.iter().filter(|p| PEOPLE.contains(&p.name.as_str())).cloned());
    }
    Item::of(new.tree).unwrap_or(it)
}

const PEOPLE: [&str; 3] = ["ORGANIZER", "ATTENDEE", "SEQUENCE"];

pub fn carry(old: &Item, it: Item, alarms: bool) -> Item {
    let mut new = it.clone();
    let mut any = false;
    for (i, e) in it.events.iter().enumerate() {
        let Some(o) = old.events.iter().find(|o| o.rid.as_ref().map(super::event::key) == e.rid.as_ref().map(super::event::key)) else { continue };
        let mut n = e.clone();
        n.tint = o.tint;
        if alarms {
            n.alarms = o.alarms.clone();
        }
        if n != *e {
            let stamps: Vec<_> = ["DTSTAMP", "LAST-MODIFIED"].into_iter().map(|s| (s, it.comp(i).prop(s).cloned())).collect();
            let comp = new.comp_mut(i);
            n.write(comp, Some(e));
            // the same each time, or every look would be a change
            for (s, p) in stamps {
                comp.drop(s);
                comp.props.extend(p);
            }
            any = true;
        }
    }
    if any { Item::of(new.tree).unwrap_or(it) } else { it }
}

// ── what's in them ──────────────────────────────────────────────────────────

const ITEM: &str = "id, cal, uid, task, remote, etag, text, base, state, rev, error";

fn item_of(r: &Row) -> rusqlite::Result<Kept> {
    Ok(Kept {
        id: r.get(0)?,
        cal: r.get(1)?,
        uid: r.get(2)?,
        task: r.get(3)?,
        remote: r.get(4)?,
        etag: r.get(5)?,
        text: r.get(6)?,
        base: r.get(7)?,
        state: match r.get::<_, i64>(8)? {
            1 => Sync::Changed,
            2 => Sync::Gone,
            _ => Sync::Same,
        },
        rev: r.get(9)?,
        error: r.get(10)?,
    })
}

pub fn kept(c: &Connection, id: i64) -> Option<Kept> {
    c.query_row(&format!("SELECT {ITEM} FROM items WHERE id=?"), [id], item_of).ok()
}

pub fn by_remote(c: &Connection, cal: i64, remote: &str) -> Option<Kept> {
    c.query_row(&format!("SELECT {ITEM} FROM items WHERE cal=? AND remote=? AND remote<>''"), params![cal, remote], item_of).ok()
}

/// The same event wherever it is, those in calendars that are shown first.
pub fn by_uid(c: &Connection, uid: &str) -> Vec<Kept> {
    let Ok(mut q) = c.prepare_cached(&format!("SELECT {} FROM items i JOIN calendars k ON k.id=i.cal WHERE uid=? AND state<2 AND k.off=0 ORDER BY k.fixed, k.shown DESC, k.pos", ITEM.split(", ").map(|n| format!("i.{n}")).collect::<Vec<_>>().join(", ")))
    else {
        return vec![];
    };
    let mut all: Vec<Kept> = q.query_map([uid], item_of).map(|r| r.flatten().collect()).unwrap_or_default();
    if all.is_empty() {
        // its server gave it another name (`Item::copied`)
        all = copies(c).into_iter().filter(|k| Item::read(&k.text).and_then(|i| i.copied()).as_deref() == Some(uid)).collect();
    }
    all
}

fn copies(c: &Connection) -> Vec<Kept> {
    let Ok(mut q) = c.prepare_cached(&format!("SELECT {ITEM} FROM items WHERE state<2 AND remote<>'' AND text LIKE '%X-TUBCAL-ID-COPY%'")) else { return vec![] };
    q.query_map([], item_of).map(|r| r.flatten().collect()).unwrap_or_default()
}

fn words_of(it: &Item) -> String {
    let mut s = String::new();
    for e in &it.events {
        for t in [&e.title, &e.place, &e.notes] {
            if !t.is_empty() && !s.contains(t.as_str()) {
                s.push_str(t);
                s.push('\n');
            }
        }
        for g in &e.guests {
            s.push_str(&format!("{} {}\n", g.name, g.email));
        }
    }
    crate::ask::fold(&s)
}

/// What the lists look for, worked out once when it's written.
struct Facts {
    first: i64,
    last: i64,
    words: String,
    done: bool,
    bells: bool,
}

fn facts(it: &Item) -> Facts {
    let (first, last) = it.span();
    Facts { first, last, words: words_of(it), done: it.task() && it.events[0].done > 0, bells: it.events.iter().any(|e| !e.alarms.is_empty()) }
}

/// As a server has it. What you changed meanwhile is laid over it again.
pub fn take(c: &Connection, cal: i64, remote: &str, etag: &str, it: &Item, seen: i64) -> i64 {
    let text = it.text();
    let was = by_remote(c, cal, remote).or_else(|| {
        // one of yours that has just arrived there, before its answer did
        c.query_row(&format!("SELECT {ITEM} FROM items WHERE cal=? AND uid=? AND task=? AND remote=''"), params![cal, it.uid(), it.task()], item_of).ok()
    });
    note_people(c, it);
    let Some(w) = was else {
        let f = facts(it);
        let _ = c.execute(
            "INSERT INTO items (cal, uid, task, remote, etag, text, base, state, first, last, words, done, bells, rev, seen) VALUES (?1,?2,?3,?4,?5,?6,?6,0,?7,?8,?9,?10,?11,?12,?13)",
            params![cal, it.uid(), it.task(), remote, etag, text, f.first, f.last, f.words, f.done, f.bells, next(c), seen],
        );
        return c.last_insert_rowid();
    };
    match w.state {
        Sync::Same => {
            if w.text != text || w.remote != remote || w.base != text {
                let f = facts(it);
                let _ = c.execute(
                    "UPDATE items SET uid=?1, remote=?2, etag=?3, text=?4, base=?4, first=?5, last=?6, words=?7, done=?8, bells=?9, rev=?10, seen=?11, error='' WHERE id=?12",
                    params![it.uid(), remote, etag, text, f.first, f.last, f.words, f.done, f.bells, next(c), seen, w.id],
                );
            } else {
                let _ = c.execute("UPDATE items SET etag=?, seen=? WHERE id=?", params![etag, seen, w.id]);
            }
        }
        Sync::Changed => {
            let mine = Item::read(&w.text);
            let base = Item::read(&w.base);
            let new = match (&mine, &base) {
                (Some(m), Some(b)) => merge::over(m, b, it),
                (Some(m), None) => m.clone(),
                _ => it.clone(),
            };
            let f = facts(&new);
            let _ = c.execute(
                "UPDATE items SET remote=?1, etag=?2, base=?3, text=?4, first=?5, last=?6, words=?7, done=?8, bells=?9, rev=?10, seen=?11 WHERE id=?12",
                params![remote, etag, text, new.text(), f.first, f.last, f.words, f.done, f.bells, next(c), seen, w.id],
            );
        }
        // you took it out; it goes there too
        Sync::Gone => {
            let _ = c.execute("UPDATE items SET remote=?, etag=?, base=?, seen=? WHERE id=?", params![remote, etag, text, seen, w.id]);
        }
    }
    w.id
}

/// Gone from the server. One you've changed since is yours to keep: it goes back there as new.
pub fn drop_remote(c: &Connection, cal: i64, remote: &str) {
    if let Some(k) = by_remote(c, cal, remote) {
        gone(c, &k);
    }
}

fn gone(c: &Connection, k: &Kept) {
    if k.state == Sync::Changed {
        let _ = c.execute("UPDATE items SET remote='', etag='', base='' WHERE id=?", [k.id]);
    } else {
        remove(c, k.id);
    }
}

pub fn remove(c: &Connection, id: i64) {
    let _ = c.execute("DELETE FROM items WHERE id=?", [id]);
    let _ = c.execute("DELETE FROM rung WHERE item=?", [id]);
}

/// After a whole look: what wasn't seen in it is gone from the server.
pub fn drop_unseen(c: &Connection, cal: i64, seen: i64) {
    let Ok(mut q) = c.prepare(&format!("SELECT {ITEM} FROM items WHERE cal=? AND seen<>? AND remote<>''")) else { return };
    let old: Vec<Kept> = q.query_map(params![cal, seen], item_of).map(|r| r.flatten().collect()).unwrap_or_default();
    for k in old {
        gone(c, &k);
    }
}

pub fn mark(c: &Connection) -> i64 {
    next(c)
}

/// What a server knows of a calendar here: address and tag.
pub fn tags(c: &Connection, cal: i64) -> HashMap<String, String> {
    let Ok(mut q) = c.prepare("SELECT remote, etag FROM items WHERE cal=? AND remote<>''") else { return HashMap::new() };
    q.query_map([cal], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()).unwrap_or_default()
}

fn note_people(c: &Connection, it: &Item) {
    for g in it.events.iter().take(3).flat_map(|e| e.guests.iter().chain(e.host.iter())).take(60) {
        if g.email.contains('@') && !g.email.contains("calendar.google.com") {
            let _ = c.execute(
                "INSERT INTO people (email, name, n) VALUES (lower(?1), ?2, 1) ON CONFLICT (email) DO UPDATE SET n=n+1, name=CASE WHEN ?2<>'' THEN ?2 ELSE name END",
                params![g.email, g.name],
            );
        }
    }
}

/// People you've met with, by the start of a name or an address.
pub fn people(c: &Connection, typed: &str, most: usize) -> Vec<(String, String)> {
    let like = format!("{}%", typed.trim().to_lowercase().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let Ok(mut q) = c.prepare_cached("SELECT name, email FROM people WHERE email LIKE ?1 ESCAPE '\\' OR lower(name) LIKE ?1 ESCAPE '\\' OR lower(name) LIKE '% ' || ?1 ESCAPE '\\' ORDER BY n DESC LIMIT ?2") else { return vec![] };
    q.query_map(params![like, most as i64], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()).unwrap_or_default()
}

// ── your own changes ────────────────────────────────────────────────────────

/// Changes go out once you've had time to take them back.
pub const HOLD: i64 = 9;

/// Puts something new in a calendar.
pub fn add(c: &Connection, cal: i64, it: &Item) -> i64 {
    let own = calendar(c, cal).is_none_or(|k| k.own());
    let f = facts(it);
    let _ = c.execute(
        "INSERT INTO items (cal, uid, task, text, base, state, first, last, words, done, bells, rev, due) VALUES (?,?,?,?,'',?,?,?,?,?,?,?,?)",
        params![cal, it.uid(), it.task(), it.text(), if own { 0 } else { 1 }, f.first, f.last, f.words, f.done, f.bells, next(c), time::now() + HOLD],
    );
    let id = c.last_insert_rowid();
    note_people(c, it);
    id
}

/// Writes a change of yours.
pub fn change(c: &Connection, id: i64, it: &Item) {
    let Some(k) = kept(c, id) else { return };
    let own = calendar(c, k.cal).is_none_or(|x| x.own());
    let f = facts(it);
    let text = it.text();
    // back as it was: nothing to send
    let state = if own || (!k.base.is_empty() && k.base == text) { 0 } else { 1 };
    let _ = c.execute(
        "UPDATE items SET text=?1, state=?2, first=?3, last=?4, words=?5, done=?6, bells=?7, rev=?8, due=?9, tries=0, error='' WHERE id=?10",
        params![text, state, f.first, f.last, f.words, f.done, f.bells, next(c), time::now() + HOLD, id],
    );
    note_people(c, it);
}

/// Takes something out. What its server knows waits until it's gone there too.
pub fn take_out(c: &Connection, id: i64) {
    let Some(k) = kept(c, id) else { return };
    if k.remote.is_empty() {
        remove(c, id);
    } else {
        let _ = c.execute("UPDATE items SET state=2, rev=?, due=?, tries=0, error='' WHERE id=?", params![next(c), time::now() + HOLD, id]);
    }
}

/// As it was before a change: for Undo.
pub fn put_back(c: &Connection, was: &Kept) {
    let Some(it) = Item::read(&was.text) else { return };
    match kept(c, was.id) {
        Some(_) => {
            change(c, was.id, &it);
            if was.state == Sync::Same {
                // it never left
                let _ = c.execute("UPDATE items SET state=0 WHERE id=? AND base=text", [was.id]);
            }
        }
        None => {
            let id = add(c, was.cal, &it);
            if !was.remote.is_empty() {
                // it's gone from the server by now: it goes there again as new, under another name
                let _ = c.execute("UPDATE items SET remote='', base='' WHERE id=?", [id]);
            }
        }
    }
}

/// What's to go out by now, the oldest change first.
pub fn waiting(c: &Connection, account: &str, now: i64) -> Vec<Kept> {
    let cols = ITEM.split(", ").map(|n| format!("i.{n}")).collect::<Vec<_>>().join(", ");
    let Ok(mut q) = c.prepare(&format!("SELECT {cols} FROM items i JOIN calendars k ON k.id=i.cal WHERE i.state>0 AND k.account=? AND i.due<=? ORDER BY i.rev")) else { return vec![] };
    q.query_map(params![account, now], item_of).map(|r| r.flatten().collect()).unwrap_or_default()
}

/// When the next change of an account's may go out; 0 for nothing.
pub fn next_out(c: &Connection, account: &str) -> i64 {
    c.query_row("SELECT ifnull(min(i.due), 0) FROM items i JOIN calendars k ON k.id=i.cal WHERE i.state>0 AND i.tries=0 AND k.account=?", [account], |r| r.get(0)).unwrap_or(0)
}

/// Goes up with everything that's written.
pub fn rev(c: &Connection) -> i64 {
    c.query_row("SELECT n FROM counter", [], |r| r.get(0)).unwrap_or(0)
}

pub fn waiting_at_all(c: &Connection, account: &str) -> i64 {
    c.query_row("SELECT count(*) FROM items i JOIN calendars k ON k.id=i.cal WHERE i.state>0 AND k.account=?", [account], |r| r.get(0)).unwrap_or(0)
}

/// It's on the server now, as `text` there. A change made meanwhile goes out next.
pub fn sent(c: &Connection, k: &Kept, remote: &str, etag: &str, it: &Item) {
    let text = it.text();
    let now = kept(c, k.id);
    // the server knew it already, and a look brought that one in meanwhile
    let _ = c.execute("DELETE FROM items WHERE cal=? AND remote=? AND remote<>'' AND id<>?", params![k.cal, remote, k.id]);
    if now.as_ref().is_some_and(|n| n.rev == k.rev) {
        let f = facts(it);
        let _ = c.execute(
            "UPDATE items SET remote=?1, etag=?2, text=?3, base=?3, state=0, first=?4, last=?5, words=?6, done=?7, bells=?8, rev=?9, uid=?10, tries=0, error='' WHERE id=?11",
            params![remote, etag, text, f.first, f.last, f.words, f.done, f.bells, next(c), it.uid(), k.id],
        );
    } else {
        let _ = c.execute("UPDATE items SET remote=?, etag=?, base=?, tries=0, error='' WHERE id=?", params![remote, etag, text, k.id]);
        if let Some((name, n)) = it.copied().zip(now.and_then(|n| Item::read(&n.text))) {
            let _ = c.execute("UPDATE items SET text=?, rev=? WHERE id=?", params![n.as_copy(&name).text(), next(c), k.id]);
        }
    }
}

/// It couldn't go out: tried again later, later each time. `lasting`: the server won't
/// have it, and says why.
pub fn unsent(c: &Connection, id: i64, why: &str, lasting: bool) {
    let tries: i64 = c.query_row("SELECT tries FROM items WHERE id=?", [id], |r| r.get(0)).unwrap_or(0);
    let wait = if lasting { 86_400 } else { (30 << tries.min(7)).min(3600) };
    let _ = c.execute("UPDATE items SET tries=tries+1, due=?, error=? WHERE id=?", params![time::now() + wait, if lasting { why } else { "" }, id]);
}

/// Back to what the server has.
pub fn give_up(c: &Connection, id: i64) {
    let Some(k) = kept(c, id) else { return };
    match Item::read(&k.base) {
        Some(it) => {
            change(c, id, &it);
            let _ = c.execute("UPDATE items SET state=0, error='' WHERE id=?", [id]);
        }
        None => remove(c, id),
    }
}

/// What the servers wouldn't have.
#[cfg(test)]
pub fn refused(c: &Connection) -> Vec<Kept> {
    let Ok(mut q) = c.prepare_cached(&format!("SELECT {ITEM} FROM items WHERE state>0 AND error<>''")) else { return vec![] };
    q.query_map([], item_of).map(|r| r.flatten().collect()).unwrap_or_default()
}

// ── reading ─────────────────────────────────────────────────────────────────

/// Read once, then kept in memory until it changes.
pub fn item(id: i64, rev: i64, text: &str) -> Option<Rc<Item>> {
    if let Some(it) = READ.with(|r| r.borrow().get(&id).filter(|(v, _)| *v == rev).map(|(_, it)| it.clone())) {
        return Some(it);
    }
    let it = Rc::new(Item::read(text)?);
    READ.with(|r| {
        let mut r = r.borrow_mut();
        if r.len() > 30_000 {
            r.clear();
        }
        r.insert(id, (rev, it.clone()));
    });
    Some(it)
}

pub struct Here {
    pub id: i64,
    pub cal: i64,
    pub error: bool,
    pub item: Rc<Item>,
}

/// Everything that touches a stretch of time, in the calendars given.
pub fn between(c: &Connection, cals: &[i64], from: i64, to: i64) -> Vec<Here> {
    let list = cals.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    let Ok(mut q) = c.prepare_cached(&format!("SELECT id, cal, rev, text, error<>'' FROM items WHERE cal IN ({list}) AND last>? AND first<? AND first<>0 AND state<2")) else { return vec![] };
    let rows = q.query_map(params![from, to], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, bool>(4)?)));
    rows.map(|r| r.flatten().filter_map(|(id, cal, rev, text, error)| item(id, rev, &text).map(|item| Here { id, cal, error, item })).collect()).unwrap_or_default()
}

/// The tasks: every one that's open, and those done since a moment.
pub fn tasks(c: &Connection, cals: &[i64]) -> Vec<Here> {
    let list = cals.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    let Ok(mut q) = c.prepare_cached(&format!("SELECT id, cal, rev, text, error<>'' FROM items WHERE cal IN ({list}) AND task=1 AND state<2 ORDER BY id DESC LIMIT 4000")) else { return vec![] };
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, bool>(4)?)));
    rows.map(|r| r.flatten().filter_map(|(id, cal, rev, text, error)| item(id, rev, &text).map(|item| Here { id, cal, error, item })).collect()).unwrap_or_default()
}

/// By words in the title, the place, the notes or among the guests: all of them.
pub fn search(c: &Connection, cals: &[i64], words: &str, most: usize) -> Vec<Here> {
    let words: Vec<String> = crate::ask::fold(words).split_whitespace().map(|w| format!("%{}%", w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))).take(12).collect();
    if words.is_empty() {
        return vec![];
    }
    let list = cals.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    let has = vec!["words LIKE ? ESCAPE '\\'"; words.len()].join(" AND ");
    let Ok(mut q) = c.prepare(&format!("SELECT id, cal, rev, text, error<>'' FROM items WHERE cal IN ({list}) AND state<2 AND {has} ORDER BY last DESC LIMIT {most}")) else { return vec![] };
    let rows = q.query_map(rusqlite::params_from_iter(words), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, bool>(4)?)));
    rows.map(|r| r.flatten().filter_map(|(id, cal, rev, text, error)| item(id, rev, &text).map(|item| Here { id, cal, error, item })).collect()).unwrap_or_default()
}

/// Everything in a calendar, to write it to a file.
pub fn all_in(c: &Connection, cal: i64) -> Vec<Item> {
    let Ok(mut q) = c.prepare("SELECT text FROM items WHERE cal=? AND state<2 ORDER BY first") else { return vec![] };
    q.query_map([cal], |r| r.get::<_, String>(0)).map(|r| r.flatten().filter_map(|t| Item::read(&t)).collect()).unwrap_or_default()
}

pub fn count(c: &Connection, cal: i64) -> i64 {
    c.query_row("SELECT count(*) FROM items WHERE cal=? AND state<2", [cal], |r| r.get(0)).unwrap_or(0)
}

/// Puts a file's events in a calendar. One that's there already is written over by
/// one that's newer; the rest are left. Gives how many came in, and how many were there.
pub fn import(c: &Connection, cal: i64, items: &[Item]) -> (usize, usize) {
    let (mut new, mut there) = (0, 0);
    let k = calendar(c, cal);
    let mut ours: HashMap<(String, bool), i64> = HashMap::new();
    if let Ok(mut q) = c.prepare("SELECT uid, task, id FROM items WHERE cal=? AND state<2")
        && let Ok(r) = q.query_map([cal], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))
    {
        ours.extend(r.flatten());
    }
    let Ok(tx) = c.unchecked_transaction() else { return (0, 0) };
    for it in items {
        if k.as_ref().is_some_and(|k| if it.task() { !k.tasks } else { !k.events }) {
            continue;
        }
        if let Some(id) = ours.get(&(it.uid().to_string(), it.task())) {
            there += 1;
            let old = kept(&tx, *id).and_then(|k| Item::read(&k.text));
            let at = |i: &Item| i.comp(0).prop("LAST-MODIFIED").and_then(|p| p.when()).map_or(0, |w| w.at());
            if old.is_some_and(|o| at(it) > at(&o) && o.events != it.events) {
                change(&tx, *id, it);
            }
            continue;
        }
        // what a server said about it elsewhere isn't true here
        let mut it = it.clone();
        for i in 0..it.events.len() {
            it.comp_mut(i).drop("X-TUBCAL-ID");
        }
        // nobody is asked anew because a file was read
        if k.as_ref().is_some_and(|k| !k.account.is_empty()) && it.events.iter().any(|e| !e.guests.is_empty()) {
            it = it.as_copy(&it.uid().to_string());
        }
        let id = add(&tx, cal, &it);
        ours.insert((it.uid().to_string(), it.task()), id);
        new += 1;
    }
    let _ = tx.commit();
    (new, there)
}

// ── reminders ───────────────────────────────────────────────────────────────

/// What has reminders and is on somewhere around then.
pub fn with_bells(c: &Connection, cals: &[i64], from: i64, to: i64) -> Vec<Here> {
    let list = cals.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    let Ok(mut q) = c.prepare_cached(&format!("SELECT id, cal, rev, text, 0 FROM items WHERE bells=1 AND done=0 AND cal IN ({list}) AND last>? AND first<? AND state<2")) else { return vec![] };
    let rows = q.query_map(params![from, to], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)));
    rows.map(|r| r.flatten().filter_map(|(id, cal, rev, text)| item(id, rev, &text).map(|item| Here { id, cal, error: false, item })).collect()).unwrap_or_default()
}

/// Whether a reminder has gone already; None when it hasn't, and when it comes again
/// if it was put off.
pub fn rung(c: &Connection, item: i64, day: &str, mins: i64) -> Option<i64> {
    c.query_row("SELECT again FROM rung WHERE item=? AND day=? AND mins=?", params![item, day, mins], |r| r.get(0)).optional().ok().flatten()
}

pub fn ring(c: &Connection, item: i64, day: &str, mins: i64, again: i64) {
    let _ = c.execute("INSERT OR REPLACE INTO rung (item, day, mins, at, again) VALUES (?,?,?,?,?)", params![item, day, mins, time::now(), again]);
}

/// Those put off until later.
pub fn put_off(c: &Connection) -> Vec<(i64, String, i64, i64)> {
    let Ok(mut q) = c.prepare_cached("SELECT item, day, mins, again FROM rung WHERE again>0") else { return vec![] };
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|r| r.flatten().collect()).unwrap_or_default()
}

/// What rang long ago, and what's left of things that are gone.
pub fn tidy(c: &Connection) {
    let _ = c.execute("DELETE FROM rung WHERE at<? AND again=0", [time::now() - 90 * 86_400]);
    let _ = c.execute("DELETE FROM rung WHERE item NOT IN (SELECT id FROM items)", []);
}

/// Your part in an event: whether you were asked, and what you said.
pub fn my_answer(e: &Event, mine: &[String]) -> Option<Answer> {
    e.guests.iter().find(|g| mine.iter().any(|m| g.is(m))).map(|g| g.answer)
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

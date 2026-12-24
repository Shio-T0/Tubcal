//! The copy of your mail on this computer: `state/mail/mail.db` (SQLite,
//! only your account can read it). Headers of the mail in reach, the whole
//! mail for as long as Settings says, a full-text index over it, and what's
//! only yours: snoozes, the outbox, drafts, the people you write to, your
//! choices per sender.
//!
//! Each thread opens its own connection (WAL, so reading never waits for a
//! sync). The interface thread keeps one.

use super::parse::{Head, Person};
use rusqlite::{Connection, OptionalExtension, params};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub fn path() -> PathBuf {
    super::account::dir().join("mail.db")
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS folders (
    account TEXT NOT NULL, path TEXT NOT NULL, name TEXT NOT NULL, role TEXT NOT NULL DEFAULT '',
    delim TEXT NOT NULL DEFAULT '/', depth INTEGER NOT NULL DEFAULT 0, selectable INTEGER NOT NULL DEFAULT 1,
    uidvalidity INTEGER NOT NULL DEFAULT 0, uidnext INTEGER NOT NULL DEFAULT 0,
    unseen INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0, synced INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, path)
);
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY,
    account TEXT NOT NULL, folder TEXT NOT NULL, uid INTEGER NOT NULL,
    msgid TEXT NOT NULL DEFAULT '', thread TEXT NOT NULL, in_reply TEXT NOT NULL DEFAULT '', refs TEXT NOT NULL DEFAULT '',
    subject TEXT NOT NULL DEFAULT '', from_name TEXT NOT NULL DEFAULT '', from_addr TEXT NOT NULL DEFAULT '',
    reply_to TEXT NOT NULL DEFAULT '[]', to_list TEXT NOT NULL DEFAULT '[]', cc_list TEXT NOT NULL DEFAULT '[]',
    date INTEGER NOT NULL DEFAULT 0, size INTEGER NOT NULL DEFAULT 0,
    seen INTEGER NOT NULL DEFAULT 0, flagged INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0,
    draft INTEGER NOT NULL DEFAULT 0, attach INTEGER NOT NULL DEFAULT 0, pile INTEGER NOT NULL DEFAULT 0,
    list_id TEXT NOT NULL DEFAULT '', unsub TEXT NOT NULL DEFAULT '', unsub_post INTEGER NOT NULL DEFAULT 0,
    snippet TEXT NOT NULL DEFAULT '', has_body INTEGER NOT NULL DEFAULT 0,
    UNIQUE (account, folder, uid)
);
CREATE INDEX IF NOT EXISTS messages_by_folder ON messages (account, folder, date);
CREATE INDEX IF NOT EXISTS messages_by_thread ON messages (account, thread);
CREATE INDEX IF NOT EXISTS messages_by_msgid ON messages (account, msgid);
CREATE TABLE IF NOT EXISTS bodies (id INTEGER PRIMARY KEY, raw BLOB NOT NULL, kept INTEGER NOT NULL DEFAULT 0);
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5 (subject, people, body, content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS contacts (addr TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', sent INTEGER NOT NULL DEFAULT 0, got INTEGER NOT NULL DEFAULT 0, last INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS senders (addr TEXT PRIMARY KEY, pile INTEGER, pictures INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS snoozed (account TEXT NOT NULL, thread TEXT NOT NULL, until INTEGER NOT NULL, PRIMARY KEY (account, thread));
CREATE TABLE IF NOT EXISTS woke (account TEXT NOT NULL, thread TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (account, thread));
CREATE TABLE IF NOT EXISTS outbox (
    id INTEGER PRIMARY KEY, account TEXT NOT NULL, at INTEGER NOT NULL, raw BLOB NOT NULL,
    sender TEXT NOT NULL, rcpt TEXT NOT NULL, subject TEXT NOT NULL DEFAULT '', to_line TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL DEFAULT 'waiting', error TEXT NOT NULL DEFAULT '', draft TEXT NOT NULL DEFAULT '',
    reply TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS drafts (id TEXT PRIMARY KEY, account TEXT NOT NULL, json TEXT NOT NULL, updated INTEGER NOT NULL, server_uid INTEGER NOT NULL DEFAULT 0);
"#;

pub fn open() -> rusqlite::Result<Connection> {
    super::account::ensure_dir();
    let p = path();
    let fresh = !p.exists();
    let c = Connection::open(&p)?;
    #[cfg(unix)]
    if fresh {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    let _ = fresh;
    c.busy_timeout(std::time::Duration::from_secs(8))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=OFF;")?;
    c.execute_batch(SCHEMA)?;
    Ok(c)
}

thread_local! {
    static UI: RefCell<Option<Connection>> = const { RefCell::new(None) };
}

/// The interface thread's connection.
pub fn with<T>(f: impl FnOnce(&Connection) -> T) -> Option<T> {
    UI.with(|u| {
        let mut u = u.borrow_mut();
        if u.is_none() {
            *u = open().ok();
        }
        u.as_ref().map(f)
    })
}

/// Close the interface thread's connection (before the file is removed).
pub fn close_ui() {
    UI.with(|u| *u.borrow_mut() = None);
}

fn people_json(p: &[Person]) -> String {
    serde_json::to_string(p).unwrap_or_else(|_| "[]".into())
}

pub fn people_of(s: &str) -> Vec<Person> {
    serde_json::from_str(s).unwrap_or_default()
}

// ── folders ─────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default)]
pub struct Folder {
    pub path: String,
    pub name: String,
    pub role: String,
    pub delim: String,
    pub depth: i64,
    pub selectable: bool,
    pub uidvalidity: i64,
    pub unseen: i64,
    pub synced: i64,
}

pub fn set_folders(c: &Connection, account: &str, list: &[Folder]) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    let keep: HashSet<&str> = list.iter().map(|f| f.path.as_str()).collect();
    let old: Vec<String> = {
        let mut st = tx.prepare("SELECT path FROM folders WHERE account = ?1")?;
        st.query_map([account], |r| r.get(0))?.filter_map(Result::ok).collect()
    };
    for p in old {
        if !keep.contains(p.as_str()) {
            tx.execute("DELETE FROM folders WHERE account = ?1 AND path = ?2", params![account, p])?;
            forget_folder_messages(&tx, account, &p)?;
        }
    }
    for f in list {
        tx.execute(
            "INSERT INTO folders (account, path, name, role, delim, depth, selectable) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (account, path) DO UPDATE SET name = excluded.name, role = excluded.role, delim = excluded.delim, depth = excluded.depth, selectable = excluded.selectable",
            params![account, f.path, f.name, f.role, f.delim, f.depth, f.selectable as i64],
        )?;
    }
    tx.commit()
}

fn folder_row(r: &rusqlite::Row) -> rusqlite::Result<Folder> {
    Ok(Folder {
        path: r.get(1)?,
        name: r.get(2)?,
        role: r.get(3)?,
        delim: r.get(4)?,
        depth: r.get(5)?,
        selectable: r.get::<_, i64>(6)? != 0,
        uidvalidity: r.get(7)?,
        unseen: r.get(9)?,
        synced: r.get(11)?,
    })
}

const FOLDER_COLS: &str = "account, path, name, role, delim, depth, selectable, uidvalidity, uidnext, unseen, total, synced";

pub fn folders(c: &Connection, account: &str) -> Vec<Folder> {
    let Ok(mut st) = c.prepare(&format!("SELECT {FOLDER_COLS} FROM folders WHERE account = ?1 ORDER BY path")) else { return Vec::new() };
    st.query_map([account], folder_row).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

pub fn folder(c: &Connection, account: &str, path: &str) -> Option<Folder> {
    c.query_row(&format!("SELECT {FOLDER_COLS} FROM folders WHERE account = ?1 AND path = ?2"), params![account, path], folder_row).optional().ok().flatten()
}

pub fn folder_by_role(c: &Connection, account: &str, role: &str) -> Option<Folder> {
    c.query_row(&format!("SELECT {FOLDER_COLS} FROM folders WHERE account = ?1 AND role = ?2 LIMIT 1"), params![account, role], folder_row).optional().ok().flatten()
}

pub fn set_folder_state(c: &Connection, account: &str, path: &str, uidvalidity: i64, uidnext: i64) {
    let _ = c.execute(
        "UPDATE folders SET uidvalidity = ?3, uidnext = ?4, synced = ?5 WHERE account = ?1 AND path = ?2",
        params![account, path, uidvalidity, uidnext, crate::fmt::now()],
    );
}

pub fn set_counts(c: &Connection, account: &str, path: &str, unseen: i64, total: i64) {
    let _ = c.execute("UPDATE folders SET unseen = ?3, total = ?4 WHERE account = ?1 AND path = ?2", params![account, path, unseen, total]);
}

/// Unread mail in a folder, counted from what's here (mail only the server
/// has is counted by `STATUS` into `unseen`).
pub fn unread_here(c: &Connection, account: &str, path: &str) -> i64 {
    c.query_row("SELECT COUNT(*) FROM messages WHERE account = ?1 AND folder = ?2 AND seen = 0", params![account, path], |r| r.get(0)).unwrap_or(0)
}

fn forget_folder_messages(c: &Connection, account: &str, path: &str) -> rusqlite::Result<()> {
    let ids: Vec<i64> = {
        let mut st = c.prepare("SELECT id FROM messages WHERE account = ?1 AND folder = ?2")?;
        st.query_map(params![account, path], |r| r.get(0))?.filter_map(Result::ok).collect()
    };
    for id in ids {
        forget_message(c, id)?;
    }
    Ok(())
}

fn forget_message(c: &Connection, id: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM messages WHERE id = ?1", [id])?;
    c.execute("DELETE FROM bodies WHERE id = ?1", [id])?;
    c.execute("DELETE FROM search WHERE rowid = ?1", [id])?;
    Ok(())
}

/// A folder's UIDs started over (UIDVALIDITY changed): what we had is gone.
pub fn wipe_folder(c: &Connection, account: &str, path: &str) {
    let _ = forget_folder_messages(c, account, path);
    let _ = c.execute("UPDATE folders SET uidnext = 0 WHERE account = ?1 AND path = ?2", params![account, path]);
}

pub fn forget_account(c: &Connection, account: &str) {
    let ids: Vec<i64> = c
        .prepare("SELECT id FROM messages WHERE account = ?1")
        .and_then(|mut st| st.query_map([account], |r| r.get(0)).map(|it| it.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    let _ = c.execute_batch("BEGIN");
    for id in ids {
        let _ = forget_message(c, id);
    }
    for t in ["folders", "snoozed", "woke", "outbox", "drafts"] {
        let _ = c.execute(&format!("DELETE FROM {t} WHERE account = ?1"), [account]);
    }
    let _ = c.execute_batch("COMMIT");
}

// ── messages ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub draft: bool,
}

/// The conversation a mail belongs to: the one its References start from,
/// else the one the mail it answers is in, else its own.
fn thread_for(c: &Connection, account: &str, h: &Head, fallback: &str) -> String {
    let known = |id: &str| -> Option<String> {
        if id.is_empty() {
            return None;
        }
        c.query_row("SELECT thread FROM messages WHERE account = ?1 AND msgid = ?2 LIMIT 1", params![account, id], |r| r.get(0)).optional().ok().flatten()
    };
    for id in h.refs.iter().chain(std::iter::once(&h.in_reply)) {
        if let Some(t) = known(id) {
            return t;
        }
    }
    if let Some(root) = h.refs.first().filter(|r| !r.is_empty()) {
        return root.clone();
    }
    if !h.in_reply.is_empty() {
        return h.in_reply.clone();
    }
    if let Some(t) = known(&h.msgid) {
        return t;
    }
    if !h.msgid.is_empty() {
        return h.msgid.clone();
    }
    fallback.to_string()
}

#[allow(clippy::too_many_arguments)]
pub fn insert(c: &Connection, account: &str, folder: &str, uid: u32, flags: Flags, size: i64, attach: bool, h: &Head, pile: i64) -> rusqlite::Result<i64> {
    let fallback = format!("local:{folder}:{uid}");
    let thread = thread_for(c, account, h, &fallback);
    c.execute(
        "INSERT INTO messages (account, folder, uid, msgid, thread, in_reply, refs, subject, from_name, from_addr, reply_to, to_list, cc_list, date, size,
            seen, flagged, answered, draft, attach, pile, list_id, unsub, unsub_post)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
         ON CONFLICT (account, folder, uid) DO NOTHING",
        params![
            account,
            folder,
            uid,
            h.msgid,
            thread,
            h.in_reply,
            h.refs.join(" "),
            h.subject,
            h.from.name,
            h.from.addr.to_ascii_lowercase(),
            people_json(&h.reply_to),
            people_json(&h.to),
            people_json(&h.cc),
            h.date,
            size,
            flags.seen as i64,
            flags.flagged as i64,
            flags.answered as i64,
            flags.draft as i64,
            attach as i64,
            pile,
            h.list_id,
            h.unsub.join(" "),
            h.unsub_post as i64
        ],
    )?;
    let id = c.last_insert_rowid();
    // mail that came before the one it answers joins it now
    if !h.msgid.is_empty() && thread != h.msgid {
        c.execute("UPDATE messages SET thread = ?3 WHERE account = ?1 AND thread = ?2", params![account, h.msgid, thread])?;
    }
    Ok(id)
}

/// What's here of a folder, by UID: the row and its flags.
pub fn known(c: &Connection, account: &str, folder: &str) -> HashMap<u32, (i64, Flags)> {
    let mut out = HashMap::new();
    if let Ok(mut st) = c.prepare("SELECT uid, id, seen, flagged, answered, draft FROM messages WHERE account = ?1 AND folder = ?2") {
        if let Ok(rows) = st.query_map(params![account, folder], |r| {
            Ok((
                r.get::<_, u32>(0)?,
                r.get::<_, i64>(1)?,
                Flags { seen: r.get::<_, i64>(2)? != 0, flagged: r.get::<_, i64>(3)? != 0, answered: r.get::<_, i64>(4)? != 0, draft: r.get::<_, i64>(5)? != 0 },
            ))
        }) {
            for (uid, id, f) in rows.flatten() {
                out.insert(uid, (id, f));
            }
        }
    }
    out
}

pub fn set_flags(c: &Connection, id: i64, f: Flags) {
    let _ = c.execute(
        "UPDATE messages SET seen = ?2, flagged = ?3, answered = ?4, draft = ?5 WHERE id = ?1",
        params![id, f.seen as i64, f.flagged as i64, f.answered as i64, f.draft as i64],
    );
}

pub fn remove(c: &Connection, ids: &[i64]) {
    let _ = c.execute_batch("BEGIN");
    for id in ids {
        let _ = forget_message(c, *id);
    }
    let _ = c.execute_batch("COMMIT");
}

/// A mail moved on the server: here it moves too, under its new UID if
/// the server said it (else it's dropped and comes back at the next look).
pub fn moved(c: &Connection, id: i64, folder: &str, uid: Option<u32>) {
    match uid {
        Some(u) => {
            if c.execute("UPDATE messages SET folder = ?2, uid = ?3 WHERE id = ?1", params![id, folder, u]).is_err() {
                let _ = forget_message(c, id);
            }
        }
        None => {
            let _ = forget_message(c, id);
        }
    }
}

pub fn put_body(c: &Connection, id: i64, raw: &[u8], snippet: &str, subject: &str, people: &str, text: &str) {
    let _ = c.execute("INSERT OR REPLACE INTO bodies (id, raw, kept) VALUES (?1, ?2, ?3)", params![id, raw, crate::fmt::now()]);
    let _ = c.execute("UPDATE messages SET has_body = 1, snippet = ?2 WHERE id = ?1", params![id, snippet]);
    let _ = c.execute("DELETE FROM search WHERE rowid = ?1", [id]);
    let _ = c.execute("INSERT INTO search (rowid, subject, people, body) VALUES (?1, ?2, ?3, ?4)", params![id, subject, people, text]);
}

pub fn body(c: &Connection, id: i64) -> Option<Vec<u8>> {
    c.query_row("SELECT raw FROM bodies WHERE id = ?1", [id], |r| r.get(0)).optional().ok().flatten()
}

/// Mail in a folder whose words aren't here yet, newest first, from `since`.
pub fn wanting_bodies(c: &Connection, account: &str, folder: &str, since: i64, limit: usize) -> Vec<(i64, u32, i64)> {
    let Ok(mut st) = c.prepare("SELECT id, uid, size FROM messages WHERE account = ?1 AND folder = ?2 AND has_body = 0 AND date >= ?3 ORDER BY date DESC LIMIT ?4") else {
        return Vec::new();
    };
    st.query_map(params![account, folder, since, limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

/// The words of mail older than `before` go (its headers stay, and it's
/// fetched again when opened). The search index forgets them too.
pub fn drop_bodies_before(c: &Connection, before: i64) -> usize {
    let ids: Vec<i64> = c
        .prepare("SELECT m.id FROM messages m JOIN bodies b ON b.id = m.id WHERE m.date < ?1 AND m.flagged = 0")
        .and_then(|mut st| st.query_map([before], |r| r.get(0)).map(|it| it.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    let _ = c.execute_batch("BEGIN");
    for id in &ids {
        let _ = c.execute("DELETE FROM bodies WHERE id = ?1", [id]);
        let _ = c.execute("DELETE FROM search WHERE rowid = ?1", [id]);
        let _ = c.execute("UPDATE messages SET has_body = 0 WHERE id = ?1", [id]);
    }
    let _ = c.execute_batch("COMMIT");
    ids.len()
}

/// Headers of mail older than `before` go too, in folders other than the
/// inbox's own window (it's all still on the server).
pub fn drop_messages_before(c: &Connection, before: i64) {
    let ids: Vec<i64> = c
        .prepare("SELECT id FROM messages WHERE date < ?1 AND flagged = 0")
        .and_then(|mut st| st.query_map([before], |r| r.get(0)).map(|it| it.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    remove(c, &ids);
}

#[derive(Clone, Debug, Default)]
pub struct Msg {
    pub id: i64,
    pub account: String,
    pub folder: String,
    pub uid: u32,
    pub msgid: String,
    pub thread: String,
    pub refs: String,
    pub subject: String,
    pub from: Person,
    pub reply_to: Vec<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub date: i64,
    pub flags: Flags,
    pub attach: bool,
    pub pile: i64,
    pub list_id: String,
    pub unsub: String,
    pub unsub_post: bool,
    pub snippet: String,
    pub has_body: bool,
}

const MSG_COLS: &str = "id, account, folder, uid, msgid, thread, in_reply, refs, subject, from_name, from_addr, reply_to, to_list, cc_list, date, size,
    seen, flagged, answered, draft, attach, pile, list_id, unsub, unsub_post, snippet, has_body";

fn msg_row(r: &rusqlite::Row) -> rusqlite::Result<Msg> {
    Ok(Msg {
        id: r.get(0)?,
        account: r.get(1)?,
        folder: r.get(2)?,
        uid: r.get(3)?,
        msgid: r.get(4)?,
        thread: r.get(5)?,
        refs: r.get(7)?,
        subject: r.get(8)?,
        from: Person { name: r.get(9)?, addr: r.get(10)? },
        reply_to: people_of(&r.get::<_, String>(11)?),
        to: people_of(&r.get::<_, String>(12)?),
        cc: people_of(&r.get::<_, String>(13)?),
        date: r.get(14)?,
        flags: Flags { seen: r.get::<_, i64>(16)? != 0, flagged: r.get::<_, i64>(17)? != 0, answered: r.get::<_, i64>(18)? != 0, draft: r.get::<_, i64>(19)? != 0 },
        attach: r.get::<_, i64>(20)? != 0,
        pile: r.get(21)?,
        list_id: r.get(22)?,
        unsub: r.get(23)?,
        unsub_post: r.get::<_, i64>(24)? != 0,
        snippet: r.get(25)?,
        has_body: r.get::<_, i64>(26)? != 0,
    })
}

pub fn msg(c: &Connection, id: i64) -> Option<Msg> {
    c.query_row(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"), [id], msg_row).optional().ok().flatten()
}

pub fn msgs(c: &Connection, ids: &[i64]) -> Vec<Msg> {
    ids.iter().filter_map(|i| msg(c, *i)).collect()
}

/// Every mail of a conversation in an account, oldest first, one copy of
/// each (a mail in two folders, as Gmail's labels make, once).
pub fn thread(c: &Connection, account: &str, thread: &str, skip_folders: &[String]) -> Vec<Msg> {
    let Ok(mut st) = c.prepare(&format!("SELECT {MSG_COLS} FROM messages WHERE account = ?1 AND thread = ?2 ORDER BY date, id")) else { return Vec::new() };
    let all: Vec<Msg> = st.query_map(params![account, thread], msg_row).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default();
    dedupe(all.into_iter().filter(|m| !skip_folders.contains(&m.folder)).collect())
}

fn dedupe(all: Vec<Msg>) -> Vec<Msg> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Msg> = Vec::new();
    for m in all {
        if !m.msgid.is_empty() {
            if let Some(&at) = seen.get(&m.msgid) {
                // keep the copy that has its words, and the flags of both
                let o = &mut out[at];
                o.flags.seen |= m.flags.seen;
                o.flags.flagged |= m.flags.flagged;
                if !o.has_body && m.has_body {
                    let flags = o.flags;
                    *o = m;
                    o.flags = flags;
                }
                continue;
            }
            seen.insert(m.msgid.clone(), out.len());
        }
        out.push(m);
    }
    out
}

// ── conversations ───────────────────────────────────────────────────────────

/// Where a list looks: folders (by account), and what to keep.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    pub folders: Vec<(String, String)>,
    pub starred: bool,
    pub unread_only: bool,
    /// Full-text words: only mail that matches.
    pub query: String,
    /// Folders a conversation's other mail isn't gathered from (the bin,
    /// junk), per account.
    pub skip: HashMap<String, Vec<String>>,
    /// Conversations snoozed now, by account: left out.
    pub hide_snoozed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Conv {
    pub account: String,
    pub thread: String,
    pub subject: String,
    /// The mail in the list's folders, newest first.
    pub here: Vec<Msg>,
    /// The whole conversation, oldest first.
    pub all: Vec<Msg>,
    pub latest: i64,
}

fn fts_query(q: &str) -> String {
    // each word as a prefix, quoted so nothing in it is FTS syntax
    q.split_whitespace()
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"*", w.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn conversations(c: &Connection, scope: &Scope, limit: usize) -> Vec<Conv> {
    if scope.folders.is_empty() {
        return Vec::new();
    }
    let mut sql = format!("SELECT {MSG_COLS} FROM messages WHERE (");
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    for (i, (a, f)) in scope.folders.iter().enumerate() {
        if i > 0 {
            sql.push_str(" OR ");
        }
        sql.push_str(&format!("(account = ?{} AND folder = ?{})", args.len() + 1, args.len() + 2));
        args.push(a.clone().into());
        args.push(f.clone().into());
    }
    sql.push(')');
    if scope.starred {
        sql.push_str(" AND flagged = 1");
    }
    if scope.unread_only {
        sql.push_str(" AND seen = 0");
    }
    if !scope.query.trim().is_empty() {
        sql.push_str(&format!(
            " AND (id IN (SELECT rowid FROM search WHERE search MATCH ?{n}) OR subject LIKE ?{m} OR from_name LIKE ?{m} OR from_addr LIKE ?{m})",
            n = args.len() + 1,
            m = args.len() + 2
        ));
        args.push(fts_query(&scope.query).into());
        args.push(format!("%{}%", scope.query.trim()).into());
    }
    sql.push_str(&format!(" ORDER BY date DESC LIMIT {}", limit * 6 + 60));
    let Ok(mut st) = c.prepare(&sql) else { return Vec::new() };
    let rows: Vec<Msg> = st.query_map(rusqlite::params_from_iter(args), msg_row).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default();
    let snoozed: HashSet<(String, String)> = if scope.hide_snoozed { snoozed_now(c) } else { HashSet::new() };
    let mut order: Vec<(String, String)> = Vec::new();
    let mut groups: HashMap<(String, String), Vec<Msg>> = HashMap::new();
    for m in rows {
        let key = (m.account.clone(), m.thread.clone());
        if snoozed.contains(&key) {
            continue;
        }
        if !groups.contains_key(&key) {
            if order.len() >= limit {
                continue;
            }
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(m);
    }
    let woke = woke_times(c);
    let mut out: Vec<Conv> = order
        .into_iter()
        .map(|key| {
            let here = dedupe(groups.remove(&key).unwrap_or_default());
            let skip = scope.skip.get(&key.0).cloned().unwrap_or_default();
            let mut all = thread(c, &key.0, &key.1, &skip);
            if all.is_empty() {
                all = here.iter().rev().cloned().collect();
            }
            // when it last moved: your answer counts (it's in Sent), a
            // draft doesn't
            let latest = here
                .iter()
                .chain(all.iter().filter(|m| !m.flags.draft))
                .map(|m| m.date)
                .max()
                .unwrap_or(0)
                .max(woke.get(&key).copied().unwrap_or(0));
            let subject = all.iter().find(|m| !m.subject.is_empty()).map(|m| m.subject.clone()).unwrap_or_default();
            Conv { account: key.0, thread: key.1, subject, here, all, latest }
        })
        .collect();
    out.sort_by(|a, b| b.latest.cmp(&a.latest));
    out
}

/// One conversation, as `conversations` makes them.
pub fn conversation(c: &Connection, account: &str, thread_key: &str, skip: &[String]) -> Option<Conv> {
    let all = thread(c, account, thread_key, skip);
    if all.is_empty() {
        return None;
    }
    let latest = all.iter().map(|m| m.date).max().unwrap_or(0);
    let subject = all.iter().find(|m| !m.subject.is_empty()).map(|m| m.subject.clone()).unwrap_or_default();
    let here = all.iter().rev().cloned().collect();
    Some(Conv { account: account.to_string(), thread: thread_key.to_string(), subject, here, all, latest })
}

/// Counts for the sidebar and the piles: unread conversations in folders.
pub fn unread_threads(c: &Connection, folders: &[(String, String)], pile: Option<i64>) -> i64 {
    let mut n = 0;
    let snoozed = snoozed_now(c);
    for (a, f) in folders {
        let sql = match pile {
            Some(_) => "SELECT DISTINCT thread FROM messages WHERE account = ?1 AND folder = ?2 AND seen = 0 AND pile = ?3",
            None => "SELECT DISTINCT thread FROM messages WHERE account = ?1 AND folder = ?2 AND seen = 0 AND ?3 = ?3",
        };
        if let Ok(mut st) = c.prepare(sql) {
            if let Ok(rows) = st.query_map(params![a, f, pile.unwrap_or(0)], |r| r.get::<_, String>(0)) {
                n += rows.flatten().filter(|t| !snoozed.contains(&(a.clone(), t.clone()))).count() as i64;
            }
        }
    }
    n
}

// ── contacts ────────────────────────────────────────────────────────────────

pub fn note_people(c: &Connection, from: &Person, to: &[Person], sent_by_me: bool, at: i64) {
    let up = |p: &Person, sent: i64, got: i64| {
        let addr = p.addr.trim().to_ascii_lowercase();
        if !super::account::plausible(&addr) {
            return;
        }
        let _ = c.execute(
            "INSERT INTO contacts (addr, name, sent, got, last) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (addr) DO UPDATE SET name = CASE WHEN excluded.name != '' THEN excluded.name ELSE contacts.name END,
                sent = contacts.sent + excluded.sent, got = contacts.got + excluded.got, last = MAX(contacts.last, excluded.last)",
            params![addr, p.name.trim(), sent, got, at],
        );
    };
    if sent_by_me {
        for p in to {
            up(p, 1, 0);
        }
    } else {
        up(from, 0, 1);
    }
}

#[derive(Clone, Debug)]
pub struct Contact {
    pub addr: String,
    pub name: String,
    pub sent: i64,
}

/// People matching what's typed, those you write to most first.
pub fn find_people(c: &Connection, typed: &str, limit: usize) -> Vec<Contact> {
    let t = typed.trim().to_lowercase();
    if t.is_empty() {
        return Vec::new();
    }
    let like = format!("%{}%", t.replace(['%', '_'], ""));
    let Ok(mut st) = c.prepare(
        "SELECT addr, name, sent FROM contacts WHERE (addr LIKE ?1 OR lower(name) LIKE ?1) AND addr NOT LIKE '%noreply%' AND addr NOT LIKE '%no-reply%'
         ORDER BY (sent > 0) DESC, sent * 4 + got DESC, last DESC LIMIT ?2",
    ) else {
        return Vec::new();
    };
    st.query_map(params![like, limit as i64], |r| Ok(Contact { addr: r.get(0)?, name: r.get(1)?, sent: r.get(2)? })).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

/// The names of the people you write to and hear from, those you write to first.
pub fn people_known(c: &Connection, limit: usize) -> Vec<String> {
    let Ok(mut st) = c.prepare("SELECT name FROM contacts WHERE name <> '' AND addr NOT LIKE '%noreply%' AND addr NOT LIKE '%no-reply%' ORDER BY (sent > 0) DESC, sent * 4 + got DESC, last DESC LIMIT ?1") else { return Vec::new() };
    st.query_map([limit as i64], |r| r.get(0)).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

pub fn written_to(c: &Connection, addr: &str) -> bool {
    c.query_row("SELECT sent FROM contacts WHERE addr = ?1", [addr.to_ascii_lowercase()], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(false)
}

// ── your choices per sender ─────────────────────────────────────────────────

pub fn set_sender_pile(c: &Connection, addr: &str, pile: i64) {
    let addr = addr.to_ascii_lowercase();
    let _ = c.execute("INSERT INTO senders (addr, pile) VALUES (?1, ?2) ON CONFLICT (addr) DO UPDATE SET pile = excluded.pile", params![addr, pile]);
    let _ = c.execute("UPDATE messages SET pile = ?2 WHERE from_addr = ?1", params![addr, pile]);
}

pub fn sender_pictures(c: &Connection, addr: &str) -> bool {
    c.query_row("SELECT pictures FROM senders WHERE addr = ?1", [addr.to_ascii_lowercase()], |r| r.get::<_, i64>(0)).map(|n| n != 0).unwrap_or(false)
}

pub fn set_sender_pictures(c: &Connection, addr: &str, on: bool) {
    let _ = c.execute(
        "INSERT INTO senders (addr, pictures) VALUES (?1, ?2) ON CONFLICT (addr) DO UPDATE SET pictures = excluded.pictures",
        params![addr.to_ascii_lowercase(), on as i64],
    );
}

pub fn pile_overrides(c: &Connection) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    if let Ok(mut st) = c.prepare("SELECT addr, pile FROM senders WHERE pile IS NOT NULL") {
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
            out.extend(rows.flatten());
        }
    }
    out
}

// ── snoozes ─────────────────────────────────────────────────────────────────

pub fn snooze(c: &Connection, account: &str, thread: &str, until: i64) {
    let _ = c.execute("INSERT OR REPLACE INTO snoozed (account, thread, until) VALUES (?1, ?2, ?3)", params![account, thread, until]);
}

pub fn unsnooze(c: &Connection, account: &str, thread: &str) {
    let _ = c.execute("DELETE FROM snoozed WHERE account = ?1 AND thread = ?2", params![account, thread]);
}

fn snoozed_now(c: &Connection) -> HashSet<(String, String)> {
    let now = crate::fmt::now();
    let mut out = HashSet::new();
    if let Ok(mut st) = c.prepare("SELECT account, thread FROM snoozed WHERE until > ?1") {
        if let Ok(rows) = st.query_map([now], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            out.extend(rows.flatten());
        }
    }
    out
}

/// Snoozed conversations, soonest back first.
pub fn snoozed(c: &Connection) -> Vec<(String, String, i64)> {
    let now = crate::fmt::now();
    let Ok(mut st) = c.prepare("SELECT account, thread, until FROM snoozed WHERE until > ?1 ORDER BY until") else { return Vec::new() };
    st.query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

/// Snoozes that have run out: they come back to the top of the inbox.
pub fn wake_due(c: &Connection) -> Vec<(String, String)> {
    let now = crate::fmt::now();
    let due: Vec<(String, String)> = c
        .prepare("SELECT account, thread FROM snoozed WHERE until <= ?1")
        .and_then(|mut st| st.query_map([now], |r| Ok((r.get(0)?, r.get(1)?))).map(|it| it.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    for (a, t) in &due {
        let _ = c.execute("DELETE FROM snoozed WHERE account = ?1 AND thread = ?2", params![a, t]);
        let _ = c.execute("INSERT OR REPLACE INTO woke (account, thread, at) VALUES (?1, ?2, ?3)", params![a, t, now]);
    }
    let _ = c.execute("DELETE FROM woke WHERE at < ?1", [now - 7 * 86400]);
    due
}

fn woke_times(c: &Connection) -> HashMap<(String, String), i64> {
    let mut out = HashMap::new();
    if let Ok(mut st) = c.prepare("SELECT account, thread, at FROM woke") {
        if let Ok(rows) = st.query_map([], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?), r.get::<_, i64>(2)?))) {
            out.extend(rows.flatten());
        }
    }
    out
}

// ── the outbox ──────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub id: i64,
    pub account: String,
    pub at: i64,
    pub raw: Vec<u8>,
    pub sender: String,
    pub rcpt: Vec<String>,
    pub subject: String,
    pub to_line: String,
    pub state: String,
    pub error: String,
    pub draft: String,
    /// The mail this answers (account/folder/uid), to mark answered.
    pub reply: String,
}

#[allow(clippy::too_many_arguments)]
pub fn queue(c: &Connection, account: &str, at: i64, raw: &[u8], sender: &str, rcpt: &[String], subject: &str, to_line: &str, draft: &str, reply: &str) -> i64 {
    let _ = c.execute(
        "INSERT INTO outbox (account, at, raw, sender, rcpt, subject, to_line, draft, reply) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![account, at, raw, sender, rcpt.join("\n"), subject, to_line, draft, reply],
    );
    c.last_insert_rowid()
}

fn out_row(r: &rusqlite::Row) -> rusqlite::Result<Out> {
    Ok(Out {
        id: r.get(0)?,
        account: r.get(1)?,
        at: r.get(2)?,
        raw: r.get(3)?,
        sender: r.get(4)?,
        rcpt: r.get::<_, String>(5)?.lines().map(str::to_string).collect(),
        subject: r.get(6)?,
        to_line: r.get(7)?,
        state: r.get(8)?,
        error: r.get(9)?,
        draft: r.get(10)?,
        reply: r.get(11)?,
    })
}

const OUT_COLS: &str = "id, account, at, raw, sender, rcpt, subject, to_line, state, error, draft, reply";

pub fn outbox(c: &Connection) -> Vec<Out> {
    let Ok(mut st) = c.prepare(&format!("SELECT {OUT_COLS} FROM outbox ORDER BY at")) else { return Vec::new() };
    st.query_map([], out_row).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

pub fn out(c: &Connection, id: i64) -> Option<Out> {
    c.query_row(&format!("SELECT {OUT_COLS} FROM outbox WHERE id = ?1"), [id], out_row).optional().ok().flatten()
}

pub fn set_out_state(c: &Connection, id: i64, state: &str, error: &str) {
    let _ = c.execute("UPDATE outbox SET state = ?2, error = ?3 WHERE id = ?1", params![id, state, error]);
}

pub fn set_out_time(c: &Connection, id: i64, at: i64) {
    let _ = c.execute("UPDATE outbox SET at = ?2, state = 'waiting', error = '' WHERE id = ?1", params![id, at]);
}

pub fn unqueue(c: &Connection, id: i64) {
    let _ = c.execute("DELETE FROM outbox WHERE id = ?1", [id]);
}

// ── drafts ──────────────────────────────────────────────────────────────────

pub fn put_draft(c: &Connection, id: &str, account: &str, json: &str) {
    let _ = c.execute(
        "INSERT INTO drafts (id, account, json, updated) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET account = excluded.account, json = excluded.json, updated = excluded.updated",
        params![id, account, json, crate::fmt::now()],
    );
}

pub fn draft(c: &Connection, id: &str) -> Option<(String, String, i64)> {
    c.query_row("SELECT account, json, server_uid FROM drafts WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().ok().flatten()
}

pub fn drafts(c: &Connection) -> Vec<(String, String, String, i64)> {
    let Ok(mut st) = c.prepare("SELECT id, account, json, updated FROM drafts ORDER BY updated DESC") else { return Vec::new() };
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

pub fn set_draft_uid(c: &Connection, id: &str, uid: i64) {
    let _ = c.execute("UPDATE drafts SET server_uid = ?2 WHERE id = ?1", params![id, uid]);
}

pub fn drop_draft(c: &Connection, id: &str) {
    let _ = c.execute("DELETE FROM drafts WHERE id = ?1", [id]);
}

/// How big the copy is, for Settings.
pub fn size_on_disk() -> u64 {
    let p = path();
    let wal = p.with_extension("db-wal");
    std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0) + std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0)
}

pub fn counts(c: &Connection) -> (i64, i64) {
    let m = c.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap_or(0);
    let b = c.query_row("SELECT COUNT(*) FROM bodies", [], |r| r.get(0)).unwrap_or(0);
    (m, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        c
    }

    fn head(id: &str, refs: &[&str], reply: &str, date: i64) -> Head {
        Head {
            msgid: id.into(),
            refs: refs.iter().map(|s| s.to_string()).collect(),
            in_reply: reply.into(),
            subject: "Lunch".into(),
            from: Person { name: "Anna".into(), addr: "anna@x.org".into() },
            date,
            ..Default::default()
        }
    }

    #[test]
    fn threads_gather_replies_even_out_of_order() {
        let c = mem();
        let f = Flags::default();
        // the reply to a reply arrives first, without References
        insert(&c, "a", "INBOX", 3, f, 0, false, &head("c@x", &[], "b@x", 30), 0).unwrap();
        insert(&c, "a", "INBOX", 1, f, 0, false, &head("r@x", &[], "", 10), 0).unwrap();
        insert(&c, "a", "Sent", 2, f, 0, false, &head("b@x", &["r@x"], "r@x", 20), 0).unwrap();
        let t = thread(&c, "a", "r@x", &[]);
        assert_eq!(t.iter().map(|m| m.msgid.as_str()).collect::<Vec<_>>(), vec!["r@x", "b@x", "c@x"]);
        let scope = Scope { folders: vec![("a".into(), "INBOX".into())], ..Default::default() };
        let convs = conversations(&c, &scope, 10);
        assert_eq!(convs.len(), 1);
        assert_eq!(convs[0].all.len(), 3);
        assert_eq!(convs[0].here.len(), 2);
    }

    #[test]
    fn copies_in_two_folders_show_once() {
        let c = mem();
        let mut f = Flags::default();
        insert(&c, "a", "INBOX", 1, f, 0, false, &head("m@x", &[], "", 10), 0).unwrap();
        f.flagged = true;
        insert(&c, "a", "[Gmail]/All Mail", 9, f, 0, false, &head("m@x", &[], "", 10), 0).unwrap();
        let t = thread(&c, "a", "m@x", &[]);
        assert_eq!(t.len(), 1);
        assert!(t[0].flags.flagged);
    }

    #[test]
    fn search_finds_words_and_snoozes_hide() {
        let c = mem();
        let id = insert(&c, "a", "INBOX", 1, Flags::default(), 0, false, &head("m@x", &[], "", 10), 0).unwrap();
        put_body(&c, id, b"raw", "snip", "Lunch", "Anna anna@x.org", "Shall we try the ramen place on Friday?");
        let mut scope = Scope { folders: vec![("a".into(), "INBOX".into())], query: "ram".into(), hide_snoozed: true, ..Default::default() };
        assert_eq!(conversations(&c, &scope, 10).len(), 1);
        scope.query = "sushi".into();
        assert_eq!(conversations(&c, &scope, 10).len(), 0);
        scope.query.clear();
        snooze(&c, "a", "m@x", crate::fmt::now() + 3600);
        assert_eq!(conversations(&c, &scope, 10).len(), 0);
        unsnooze(&c, "a", "m@x");
        assert_eq!(conversations(&c, &scope, 10).len(), 1);
        remove(&c, &[id]);
        scope.query = "ramen".into();
        assert_eq!(conversations(&c, &scope, 10).len(), 0);
    }

    #[test]
    fn people_you_write_to_come_first() {
        let c = mem();
        let me = Person { name: "Me".into(), addr: "me@x.org".into() };
        note_people(&c, &Person { name: "Annabel Noise".into(), addr: "annabel@shop.example".into() }, &[], false, 5);
        note_people(&c, &me, &[Person { name: "Anna Sato".into(), addr: "anna@x.org".into() }], true, 1);
        let found = find_people(&c, "ann", 5);
        assert_eq!(found[0].addr, "anna@x.org");
        assert!(written_to(&c, "ANNA@x.org"));
    }
}

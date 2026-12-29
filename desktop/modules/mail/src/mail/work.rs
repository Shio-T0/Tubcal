//! The mail's comings and goings, off the interface thread. Each account has
//! three connections, each on a thread of its own:
//!
//! - the look: lists the folders and brings the copy up to date, every few
//!   minutes and whenever the listener hears of new mail;
//! - the hands: what you do (open a mail whose words aren't here yet, mark,
//!   move, delete, keep a sent copy or a draft), so nothing waits behind a
//!   long look;
//! - the listener: waits on the inbox (IDLE) and wakes the look.
//!
//! Sending is a fourth thread for all accounts: the outbox, which holds a
//! mail for its undo-send pause (or until its time) and sends it then.

use super::account::Account;
use super::imap::{self, Imap};
use super::net::{MailError, Trouble};
use super::store;
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub enum Job {
    /// Bring the copy up to date: every kept folder, or these.
    Look { only: Option<Vec<String>> },
    /// The whole words of a mail (it's being opened).
    Body(i64),
    Flag { ids: Vec<i64>, flag: &'static str, on: bool },
    Move { ids: Vec<i64>, to: String },
    Destroy { ids: Vec<i64> },
    /// Keep a mail in a folder (a sent copy, a draft). `replace` is a draft's
    /// earlier copy, to take away.
    Append { path: String, raw: Vec<u8>, draft: Option<String>, replace: Option<u32> },
    Empty { path: String },
}

pub enum Event {
    /// The copy changed: the list and the open conversation again.
    Changed { account: String, folders: bool },
    Busy { account: String, words: String },
    Fine { account: String },
    Trouble { account: String, err: MailError },
    /// New unread mail, for a notice.
    Fresh { account: String, ids: Vec<i64> },
    /// A mail went (or didn't).
    Sent { out: i64, ok: bool, words: String },
    /// A reply went: the mail it answers ("account\u{1f}row") is answered.
    Answered { reply: String },
    /// A body couldn't be had.
    NoBody { id: i64, words: String },
}

#[cfg(phone)]
fn emit(ev: Event) {
    super::on_event(ev);
}

#[cfg(not(phone))]
fn emit(ev: Event) {
    let _ = slint::invoke_from_event_loop(move || super::on_event(ev));
}

/// The choices the threads follow, set by the interface.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Mail older than this many days isn't brought in (0: all of it).
    pub days: i64,
    /// Whole mail kept for what's brought in (else only what you open).
    pub bodies: bool,
    /// Minutes between looks.
    pub every: u64,
    pub push: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { days: 92, bodies: true, every: 10, push: true }
    }
}

fn plan_lock() -> &'static Mutex<Plan> {
    static P: OnceLock<Mutex<Plan>> = OnceLock::new();
    P.get_or_init(Default::default)
}

pub fn set_plan(p: Plan) {
    *plan_lock().lock().unwrap() = p;
}

pub fn plan() -> Plan {
    plan_lock().lock().unwrap().clone()
}

fn since(p: &Plan) -> Option<i64> {
    (p.days > 0).then(|| crate::fmt::now() - p.days * 86400)
}

// ── the threads of each account ─────────────────────────────────────────────

pub struct Hands {
    pub look: Sender<Job>,
    pub act: Sender<Job>,
    stop: Arc<AtomicBool>,
    /// The listener's connection, to hang up on it.
    waits: Line,
}

type Line = Arc<Mutex<Option<std::net::TcpStream>>>;

impl Hands {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // a waiting thread wakes to find it stopped
        let _ = self.look.send(Job::Look { only: Some(Vec::new()) });
        let _ = self.act.send(Job::Look { only: Some(Vec::new()) });
        if let Some(t) = self.waits.lock().unwrap().take() {
            let _ = t.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// One look at the inbox on a connection of its own, with no threads kept.
#[cfg(phone)]
pub fn look_once(a: &Account) -> Result<(), MailError> {
    let db = store::open().map_err(|_| MailError::server("The mail kept here can't be opened."))?;
    let mut s = imap::connect(a)?;
    let known = !store::folders(&db, &a.id).is_empty();
    let done = one_look(a, &db, &mut s, &plan(), known.then(|| vec!["INBOX".to_string()]).as_deref(), &mut None);
    s.logout();
    done
}

pub fn start(a: Account) -> Hands {
    let stop = Arc::new(AtomicBool::new(false));
    let waits = Line::default();
    let (look_tx, look_rx) = mpsc::channel();
    let (act_tx, act_rx) = mpsc::channel();
    {
        let (a, stop, wake, waits) = (a.clone(), stop.clone(), look_tx.clone(), waits.clone());
        std::thread::Builder::new().name(format!("mail-look-{}", a.id)).spawn(move || look_loop(a, look_rx, stop, wake, waits)).ok();
    }
    {
        let (a, stop) = (a.clone(), stop.clone());
        std::thread::Builder::new().name(format!("mail-act-{}", a.id)).spawn(move || act_loop(a, act_rx, stop)).ok();
    }
    Hands { look: look_tx, act: act_tx, stop, waits }
}

fn connect(a: &Account, sess: &mut Option<Imap>) -> Result<(), MailError> {
    if sess.is_none() {
        *sess = Some(imap::connect(a)?);
    }
    Ok(())
}

fn look_loop(a: Account, rx: Receiver<Job>, stop: Arc<AtomicBool>, wake: Sender<Job>, waits: Line) {
    let Ok(db) = store::open() else {
        emit(Event::Trouble { account: a.id.clone(), err: MailError::server("The mail kept here can't be opened.") });
        return;
    };
    let mut sess: Option<Imap> = None;
    let mut next = Instant::now();
    let mut backoff = 30u64;
    let mut listed: Option<Instant> = None;
    let mut listener: Option<Arc<AtomicBool>> = None;
    loop {
        if stop.load(Ordering::SeqCst) {
            if let Some(s) = sess.take() {
                s.logout();
            }
            if let Some(l) = listener {
                l.store(true, Ordering::SeqCst);
            }
            return;
        }
        let wait = next.saturating_duration_since(Instant::now());
        let mut only: Option<Vec<String>> = None;
        let mut asked = false;
        match rx.recv_timeout(wait) {
            Ok(Job::Look { only: o }) => {
                asked = true;
                only = o;
                // looks asked for while one was running are one look
                while let Ok(Job::Look { only: more }) = rx.try_recv() {
                    only = match (only, more) {
                        (Some(mut a), Some(b)) => {
                            a.extend(b);
                            Some(a)
                        }
                        _ => None,
                    };
                }
            }
            Ok(_) => continue,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if stop.load(Ordering::SeqCst) {
            continue;
        }
        if only.as_ref().is_some_and(|v| v.is_empty()) {
            continue;
        }
        let p = plan();
        let mut tries = 0;
        let res = loop {
            tries += 1;
            let r = connect(&a, &mut sess).and_then(|_| one_look(&a, &db, sess.as_mut().unwrap(), &p, only.as_deref(), &mut listed));
            match r {
                Err(e) if e.trouble == Trouble::Network && tries < 2 && sess.is_some() => {
                    // a connection that went stale while it waited: once more, fresh
                    sess = None;
                    continue;
                }
                other => break other,
            }
        };
        match res {
            Ok(()) => {
                backoff = 30;
                emit(Event::Fine { account: a.id.clone() });
                let every = if p.push { p.every.max(15) } else { p.every.max(1) };
                next = Instant::now() + Duration::from_secs(every * 60);
                // the listener, once the first look is done
                if p.push && listener.is_none() {
                    listener = Some(listen(a.clone(), wake.clone(), stop.clone(), waits.clone()));
                }
            }
            Err(e) => {
                sess = None;
                let quiet = e.trouble == Trouble::Network && !asked;
                emit(Event::Trouble { account: a.id.clone(), err: e.clone() });
                let _ = quiet;
                next = Instant::now() + Duration::from_secs(backoff);
                backoff = (backoff * 2).min(15 * 60);
            }
        }
    }
}

fn one_look(a: &Account, db: &Connection, s: &mut Imap, p: &Plan, only: Option<&[String]>, listed: &mut Option<Instant>) -> Result<(), MailError> {
    let mut folders_changed = false;
    let stale = listed.is_none_or(|t| t.elapsed() > Duration::from_secs(6 * 3600)) || store::folders(db, &a.id).is_empty();
    if stale && only.is_none() {
        emit(Event::Busy { account: a.id.clone(), words: "Looking at your folders…".into() });
        let list = s.folders()?;
        store::set_folders(db, &a.id, &list).map_err(|e| MailError::server(format!("The folder list couldn't be kept ({e}).")))?;
        *listed = Some(Instant::now());
        folders_changed = true;
    }
    let folders = store::folders(db, &a.id);
    let opened_since = crate::fmt::now() - 30 * 86400;
    let mut order: Vec<&store::Folder> = folders
        .iter()
        .filter(|f| match only {
            Some(o) => o.iter().any(|x| x == &f.path) && f.selectable,
            None => imap::kept(f, &folders, opened_since),
        })
        .collect();
    order.sort_by_key(|f| imap::role_order(&f.role));
    let since_t = since(p);
    let mut fresh = Vec::new();
    for f in &order {
        let mut shown = 0usize;
        let name = if f.role == "inbox" { "your inbox".to_string() } else { imap::shown_path(&f.path, &f.delim) };
        let first = f.synced == 0;
        let acc = a.id.clone();
        let mut progress = || {
            shown += 1;
            if first || shown % 3 == 0 {
                emit(Event::Busy { account: acc.clone(), words: format!("Bringing in {name}…") });
                emit(Event::Changed { account: acc.clone(), folders: false });
            }
        };
        let added = s.sync(db, a, f, since_t, &mut fresh, &mut progress)?;
        if added > 0 || first {
            emit(Event::Changed { account: a.id.clone(), folders: first });
        }
    }
    if !fresh.is_empty() {
        emit(Event::Fresh { account: a.id.clone(), ids: fresh });
    }
    // the words of what came in, newest first, a bounded number a look
    if p.bodies {
        let mut budget = 240usize;
        for f in &order {
            if budget == 0 {
                break;
            }
            let want: Vec<(i64, u32)> = store::wanting_bodies(db, &a.id, &f.path, since_t.unwrap_or(0), budget)
                .into_iter()
                .filter(|(_, _, size)| *size < 2_000_000)
                .map(|(id, uid, _)| (id, uid))
                .collect();
            if want.is_empty() {
                continue;
            }
            budget = budget.saturating_sub(want.len());
            for chunk in want.chunks(20) {
                s.bodies(db, a, &f.path, chunk)?;
                emit(Event::Changed { account: a.id.clone(), folders: false });
            }
        }
    }
    // counts for the folders that aren't kept here
    if only.is_none() {
        let kept: Vec<&str> = order.iter().map(|f| f.path.as_str()).collect();
        for f in folders.iter().filter(|f| f.selectable && !kept.contains(&f.path.as_str())).take(60) {
            if let Ok((unseen, total)) = s.status(&f.path) {
                store::set_counts(db, &a.id, &f.path, unseen, total);
            }
        }
    }
    if folders_changed || only.is_none() {
        emit(Event::Changed { account: a.id.clone(), folders: true });
    }
    Ok(())
}

/// Waits on the inbox; wakes the look when something happens there. Gives
/// up on a server without IDLE (the look's timer is enough there).
fn listen(a: Account, wake: Sender<Job>, stop: Arc<AtomicBool>, waits: Line) -> Arc<AtomicBool> {
    let mine = Arc::new(AtomicBool::new(false));
    let quit = mine.clone();
    std::thread::Builder::new()
        .name(format!("mail-idle-{}", a.id))
        .spawn(move || {
            let mut fails = 0u32;
            while !stop.load(Ordering::SeqCst) && !quit.load(Ordering::SeqCst) {
                let mut s = match imap::connect(&a) {
                    Ok(s) => s,
                    Err(_) => {
                        fails += 1;
                        std::thread::sleep(Duration::from_secs((60 * fails as u64).min(900)));
                        continue;
                    }
                };
                if !s.idle {
                    s.logout();
                    return;
                }
                fails = 0;
                *waits.lock().unwrap() = s.line();
                // IDLE is renewed well inside the servers' 29 minutes
                loop {
                    if stop.load(Ordering::SeqCst) || quit.load(Ordering::SeqCst) {
                        s.logout();
                        return;
                    }
                    match s.wait("INBOX", Duration::from_secs(9 * 60)) {
                        Ok(true) => {
                            // a moment, so a burst of changes is one look
                            std::thread::sleep(Duration::from_millis(700));
                            if wake.send(Job::Look { only: Some(vec!["INBOX".into()]) }).is_err() {
                                return;
                            }
                        }
                        Ok(false) => {}
                        Err(_) => break,
                    }
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        })
        .ok();
    mine
}

fn act_loop(a: Account, rx: Receiver<Job>, stop: Arc<AtomicBool>) {
    let Ok(db) = store::open() else { return };
    let mut sess: Option<Imap> = None;
    let mut last = Instant::now();
    loop {
        // an idle connection is let go after a few minutes
        let job = match rx.recv_timeout(Duration::from_secs(180)) {
            Ok(j) => j,
            Err(RecvTimeoutError::Timeout) => {
                if let Some(s) = sess.take() {
                    s.logout();
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if stop.load(Ordering::SeqCst) {
            if let Some(s) = sess.take() {
                s.logout();
            }
            return;
        }
        if matches!(job, Job::Look { .. }) {
            continue;
        }
        if last.elapsed() > Duration::from_secs(120) {
            // a quiet connection may have been dropped by the server: check
            if let Some(s) = sess.as_mut() {
                if s.noop().is_err() {
                    sess = None;
                }
            }
        }
        last = Instant::now();
        let mut tries = 0;
        let res = loop {
            tries += 1;
            let r = connect(&a, &mut sess).and_then(|_| do_job(&a, &db, sess.as_mut().unwrap(), &job));
            match r {
                Err(e) if e.trouble == Trouble::Network && tries < 2 => {
                    sess = None;
                    continue;
                }
                other => break other,
            }
        };
        match res {
            Ok(folders) => emit(Event::Changed { account: a.id.clone(), folders }),
            Err(e) => {
                if e.trouble == Trouble::Network {
                    sess = None;
                }
                if let Job::Body(id) = job {
                    emit(Event::NoBody { id, words: e.words.clone() });
                } else {
                    emit(Event::Trouble { account: a.id.clone(), err: e });
                }
                // what was shown as done here comes back as the server has it
                emit(Event::Changed { account: a.id.clone(), folders: false });
            }
        }
    }
}

/// Rows by folder, with their UIDs.
fn by_folder(db: &Connection, ids: &[i64]) -> HashMap<String, Vec<(i64, u32)>> {
    let mut out: HashMap<String, Vec<(i64, u32)>> = HashMap::new();
    for m in store::msgs(db, ids) {
        out.entry(m.folder.clone()).or_default().push((m.id, m.uid));
    }
    out
}

fn do_job(a: &Account, db: &Connection, s: &mut Imap, job: &Job) -> Result<bool, MailError> {
    match job {
        Job::Body(id) => {
            let Some(m) = store::msg(db, *id) else { return Ok(false) };
            if store::body(db, *id).is_some() {
                return Ok(false);
            }
            match s.body(&m.folder, m.uid)? {
                Some(raw) => imap::keep_body(db, *id, &raw),
                None => return Err(MailError::server("The server no longer has this mail.")),
            }
            Ok(false)
        }
        Job::Flag { ids, flag, on } => {
            for (path, rows) in by_folder(db, ids) {
                let uids: Vec<u32> = rows.iter().map(|(_, u)| *u).collect();
                s.flag(&path, &uids, flag, *on)?;
            }
            Ok(false)
        }
        Job::Move { ids, to } => {
            for (path, rows) in by_folder(db, ids) {
                if path == *to {
                    continue;
                }
                let uids: Vec<u32> = rows.iter().map(|(_, u)| *u).collect();
                let new = s.move_to(&path, &uids, to)?;
                for (id, uid) in rows {
                    store::moved(db, id, to, new.get(&uid).copied());
                }
            }
            Ok(true)
        }
        Job::Destroy { ids } => {
            for (path, rows) in by_folder(db, ids) {
                let uids: Vec<u32> = rows.iter().map(|(_, u)| *u).collect();
                s.destroy(&path, &uids)?;
                store::remove(db, &rows.iter().map(|(id, _)| *id).collect::<Vec<_>>());
            }
            Ok(true)
        }
        Job::Append { path, raw, draft, replace } => {
            let uid = s.append(path, raw, draft.is_some())?;
            if let Some(old) = replace {
                let _ = s.destroy(path, &[*old]);
            }
            if let (Some(d), Some(u)) = (draft, uid) {
                store::set_draft_uid(db, d, u as i64);
            }
            Ok(false)
        }
        Job::Empty { path } => {
            let known = store::known(db, &a.id, path);
            let uids: Vec<u32> = known.keys().copied().collect();
            for chunk in uids.chunks(500) {
                s.destroy(path, chunk)?;
            }
            store::remove(db, &known.values().map(|(id, _)| *id).collect::<Vec<_>>());
            Ok(true)
        }
        Job::Look { .. } => Ok(false),
    }
}

// ── the outbox ──────────────────────────────────────────────────────────────

fn outbox_wake() -> &'static Mutex<Option<Sender<()>>> {
    static W: OnceLock<Mutex<Option<Sender<()>>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

/// Look at the outbox now (something was queued, or its time changed).
pub fn poke_outbox() {
    if let Some(tx) = outbox_wake().lock().unwrap().as_ref() {
        let _ = tx.send(());
    }
}

/// What the outbox thread needs to finish a sent mail: the account, and
/// where its sent copy goes.
pub type Finish = Box<dyn Fn(&store::Out) -> Option<(Account, Option<String>)> + Send>;

pub fn start_outbox(find: Finish) {
    let (tx, rx) = mpsc::channel::<()>();
    *outbox_wake().lock().unwrap() = Some(tx);
    std::thread::Builder::new()
        .name("mail-outbox".into())
        .spawn(move || {
            let Ok(db) = store::open() else { return };
            let mut tries: HashMap<i64, u32> = HashMap::new();
            loop {
                let now = crate::fmt::now();
                let all = store::outbox(&db);
                let mut next_at: Option<i64> = None;
                for o in all {
                    if o.state == "failed" || o.state == "held" {
                        continue;
                    }
                    if o.at > now {
                        next_at = Some(next_at.map_or(o.at, |n| n.min(o.at)));
                        continue;
                    }
                    let Some((acct, sent_path)) = find(&o) else {
                        store::set_out_state(&db, o.id, "failed", "The account it was to go from is gone.");
                        emit(Event::Sent { out: o.id, ok: false, words: "The account it was to go from is gone.".into() });
                        continue;
                    };
                    store::set_out_state(&db, o.id, "sending", "");
                    match super::smtp::send(&acct, &o.sender, &o.rcpt, &o.raw) {
                        Ok(()) => {
                            tries.remove(&o.id);
                            // the sent copy, where the provider doesn't keep one itself
                            if acct.save_sent {
                                if let Some(p) = sent_path {
                                    if let Ok(mut s) = imap::connect(&acct) {
                                        let _ = s.append(&p, &o.raw, false);
                                        s.logout();
                                    }
                                }
                            }
                            store::unqueue(&db, o.id);
                            emit(Event::Sent { out: o.id, ok: true, words: o.subject.clone() });
                            if !o.reply.is_empty() {
                                emit(Event::Answered { reply: o.reply.clone() });
                            }
                        }
                        Err(e) if e.trouble == Trouble::Network => {
                            let n = tries.entry(o.id).or_insert(0);
                            *n += 1;
                            let later = now + 60 * (*n as i64).min(15);
                            store::set_out_time(&db, o.id, later);
                            store::set_out_state(&db, o.id, "waiting", &e.words);
                            next_at = Some(next_at.map_or(later, |x| x.min(later)));
                            emit(Event::Sent { out: o.id, ok: false, words: format!("Not sent yet: {} It goes again in a minute or so.", e.words) });
                        }
                        Err(e) => {
                            store::set_out_state(&db, o.id, "failed", &e.words);
                            emit(Event::Sent { out: o.id, ok: false, words: e.words });
                        }
                    }
                }
                let wait = next_at.map(|t| (t - crate::fmt::now()).clamp(1, 3600) as u64).unwrap_or(3600);
                match rx.recv_timeout(Duration::from_secs(wait)) {
                    Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                // several pokes are one look
                while rx.try_recv().is_ok() {}
            }
        })
        .ok();
}

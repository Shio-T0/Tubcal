//! Mail: your mail accounts (Proton through Bridge, Gmail, Outlook and
//! Hotmail, any IMAP server), read and written here.
//!
//! Like News, Films and Read, the room's backend is here in the app: it talks
//! to your mail servers itself (`imap`, `smtp`, over `net`), keeps a copy of
//! your mail on this computer (`store`, SQLite with a full-text index), and
//! never sends any of it to the Tubcal server. The server is asked only for
//! pictures from the web in a mail you've let them load (`/api/img`, which
//! fetches anonymously and only from the open internet).
//!
//! The room: the sidebar lists the boxes (every account's inbox as one,
//! starred, snoozed, drafts, sent, the outbox, archive, spam, the bin) and
//! your own folders; the list in the middle shows conversations (the inbox
//! split into People, Newsletters and Notifications by the mails' own
//! headers); the open conversation reads on the right. Narrow, it's the list
//! or the conversation.
//!
//! Route: `mail`.

pub mod account;
pub mod compose;
pub mod imap;
pub mod net;
pub mod oauth;
pub mod parse;
pub mod prefs;
pub mod secret;
pub mod smtp;
pub mod store;
pub mod work;
pub mod writer;

use crate::images::{self, Size};
use crate::blocks::Block;
use crate::{Choice, MailBox, MailFile, MailLetter, MailRow, NewsBlock, actions, fmt, local, nav, toast, ui};
use account::Account;
use parse::Person;
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use store::{Conv, Msg, Scope};

pub(crate) fn m() -> crate::Mail<'static> {
    ui().global::<crate::Mail>()
}

pub(crate) fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

pub(crate) fn vm<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(v)))
}

/// Conversations shown at first, and added by "more".
const PAGE: usize = 80;

// ── your choices ────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct Prefs {
    /// What's kept here: 3m | 1y | all | open (only what you open).
    pub keep: String,
    /// push | 5 | 15 | 60
    pub check: String,
    /// Pictures from the web in a mail: ask | always.
    pub pictures: String,
    /// Show mail as it was laid out (HTML), else its plain words.
    pub formatted: bool,
    /// The inbox in three: People, Newsletters, Notifications.
    pub piles: bool,
    pub mark_read: bool,
    /// After archiving or deleting: next | list.
    pub after: String,
    pub undo_send: i64,
    pub quote: bool,
    pub plain_default: bool,
    pub drafts_on_server: bool,
    /// people | all | none
    pub notify: String,
    pub notify_words: bool,
    pub text_size: i32,
}

pub fn prefs() -> Prefs {
    let v = local::get("mail");
    let s = |k: &str, ok: &[&str], d: &str| v.get(k).and_then(Value::as_str).filter(|x| ok.contains(x)).unwrap_or(d).to_string();
    let b = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
    Prefs {
        keep: s("keep", &["3m", "1y", "all", "open"], "3m"),
        check: s("check", &["push", "5", "15", "60"], "push"),
        pictures: s("pictures", &["ask", "always"], "ask"),
        formatted: b("formatted", true),
        piles: b("piles", true),
        mark_read: b("mark_read", true),
        after: s("after", &["next", "list"], "next"),
        undo_send: v.get("undo_send").and_then(Value::as_i64).filter(|n| [0, 5, 10, 20, 30].contains(n)).unwrap_or(10),
        quote: b("quote", true),
        plain_default: b("plain_default", false),
        drafts_on_server: b("drafts_on_server", true),
        notify: s("notify", &["people", "all", "none"], "people"),
        notify_words: b("notify_words", true),
        text_size: v.get("text_size").and_then(Value::as_i64).map(|n| n.clamp(0, 2) as i32).unwrap_or(1),
    }
}

pub fn set_pref(key: &str, value: Value) {
    let mut v = local::get("mail");
    if !v.is_object() {
        v = json!({});
    }
    v[key] = value;
    local::set("mail", v);
    work::set_plan(plan_of(&prefs()));
}

fn plan_of(p: &Prefs) -> work::Plan {
    let days = match p.keep.as_str() {
        "1y" => 366,
        "all" => 0,
        _ => 92,
    };
    let (every, push) = match p.check.as_str() {
        "push" => (15, true),
        n => (n.parse().unwrap_or(10), false),
    };
    work::Plan { days, bodies: p.keep != "open", every, push }
}

// ── what the room keeps ─────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Conv(String, String),
    Draft(String),
    Out(i64),
}

impl Line {
    fn key(&self) -> String {
        match self {
            Line::Conv(a, t) => format!("c\u{1f}{a}\u{1f}{t}"),
            Line::Draft(d) => format!("d\u{1f}{d}"),
            Line::Out(o) => format!("o\u{1f}{o}"),
        }
    }
}

#[derive(Default, Clone)]
struct Status {
    busy: String,
    trouble: Option<net::MailError>,
    fine_at: i64,
}

/// A mail as the reader shows it, worked out once.
struct Shown {
    formatted: bool,
    pictures: bool,
    words: parse::Words,
    letter: parse::Letter,
}

#[derive(Default, Clone)]
struct Fold {
    open: bool,
    earlier: bool,
    details: bool,
    signature: bool,
    pictures: bool,
}

#[derive(Default)]
struct State {
    accounts: Vec<Account>,
    hands: HashMap<String, work::Hands>,
    status: HashMap<String, Status>,
    box_key: String,
    pile: i64,
    account: String,
    query: String,
    limit: usize,
    lines: Vec<Line>,
    convs: HashMap<String, Conv>,
    cursor: i32,
    picked: HashSet<String>,
    anchor: Option<usize>,
    open: Option<Line>,
    folds: HashMap<i64, Fold>,
    shown: HashMap<i64, Shown>,
    asked: HashSet<i64>,
    body_trouble: HashMap<i64, String>,
    /// Rows being moved or deleted: kept out of sight until the server says.
    hidden: HashSet<i64>,
    list_sig: u64,
    started: bool,
    /// The bin pressed once in the bin: a second press deletes for good.
    destroy_armed: Option<std::time::Instant>,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State { box_key: "inbox".into(), limit: PAGE, cursor: -1, ..Default::default() });
    static DEBOUNCE: slint::Timer = slint::Timer::default();
    static FOLDERS_DUE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    ST.with(|s| f(&mut s.borrow_mut()))
}

pub fn accounts() -> Vec<Account> {
    with(|s| s.accounts.clone())
}

pub fn account(id: &str) -> Option<Account> {
    with(|s| s.accounts.iter().find(|a| a.id == id).cloned())
}

fn tint_of(s: &str) -> i32 {
    let mut h: u32 = 2166136261;
    for b in s.to_ascii_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    (h % 8) as i32
}

fn initial(p: &Person) -> String {
    p.full().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "·".into())
}

fn is_mine(addr: &str) -> bool {
    with(|s| s.accounts.iter().any(|a| a.is_mine(addr)))
}

// ── starting ────────────────────────────────────────────────────────────────

pub fn init() {
    let mm = m();
    snooze_choices();
    mm.on_go_box(|k| go_box(&k));
    mm.on_pick_pile(|p| {
        let n = match p.as_str() {
            "news" => parse::NEWS,
            "notices" => parse::NOTICES,
            _ => parse::PEOPLE,
        };
        with(|s| {
            s.pile = n;
            s.limit = PAGE;
            s.cursor = -1;
        });
        relist(true);
    });
    mm.on_pick_account(|a| {
        with(|s| {
            s.account = a.to_string();
            s.limit = PAGE;
            s.cursor = -1;
        });
        boxes();
        relist(true);
    });
    mm.on_search(|q| {
        with(|s| {
            s.query = q.trim().to_string();
            s.limit = PAGE;
            s.cursor = -1;
        });
        relist(true);
    });
    mm.on_open_row(|i| open_index(i as usize, true));
    mm.on_pick_row(|i, run| pick(i as usize, run));
    mm.on_clear_picked(|| {
        with(|s| s.picked.clear());
        relist(false);
    });
    mm.on_more_rows(|| {
        with(|s| s.limit += PAGE);
        relist(false);
    });
    mm.on_compose(|| writer::new_mail(None));
    mm.on_reply(|id, how| reply(id as i64, &how));
    mm.on_archive(|| act_archive());
    mm.on_bin(|| act_bin());
    mm.on_spam(|| act_spam());
    mm.on_restore(|| act_restore());
    mm.on_toggle_star(|| act_star());
    mm.on_toggle_unread(|| act_unread());
    mm.on_snooze(|w| act_snooze(&w));
    mm.on_move(|to| act_move(&to));
    mm.on_set_pile(|p| act_set_pile(p as i64));
    mm.on_unsubscribe_now(|| act_unsubscribe());
    mm.on_toggle_letter(|id| toggle_fold(id as i64, |f| f.open = !f.open));
    mm.on_toggle_earlier(|id| toggle_fold(id as i64, |f| f.earlier = !f.earlier));
    mm.on_toggle_details(|id| toggle_fold(id as i64, |f| f.details = !f.details));
    mm.on_toggle_signature(|id| toggle_fold(id as i64, |f| f.signature = !f.signature));
    mm.on_show_pictures(|id, always| show_pictures(id as i64, always));
    mm.on_open_file(|id, part| file(id as i64, part as usize, false));
    mm.on_save_file(|id, part| file(id as i64, part as usize, true));
    mm.on_link(|l| link(&l));
    mm.on_write_to(|a| {
        let p = compose::people_in(&a);
        writer::new_mail(Some(p));
    });
    mm.on_copy(|t| {
        actions::copy(&t);
        toast::say("Copied");
    });
    mm.on_refresh(|| look_now());
    mm.on_close_open(|| close_open());
    mm.on_open_settings(|| nav::go("settings:mail"));
    mm.on_show_source(|id| show_source(id as i64));
    mm.on_close_source(|| {
        m().set_source(ss(""));
    });
    mm.on_set_text_size(|n| {
        set_pref("text_size", json!(n.clamp(0, 2)));
        m().set_text_size(n.clamp(0, 2));
    });
    mm.on_edit_draft(|| edit_open_draft());
    mm.on_send_now(|| send_open_now());
    mm.on_empty_folder(|| empty_folder());
    m().set_text_size(prefs().text_size);
    work::set_plan(plan_of(&prefs()));
    writer::init();
    prefs::init();
}

/// The room's threads: once the app is up.
pub fn start() {
    if with(|s| std::mem::replace(&mut s.started, true)) {
        return;
    }
    let accounts = account::load();
    with(|s| s.accounts = accounts.clone());
    for a in accounts.iter().filter(|a| a.on) {
        let h = work::start(a.clone());
        with(|s| s.hands.insert(a.id.clone(), h));
    }
    work::start_outbox(Box::new(|o: &store::Out| {
        let accounts = account::load();
        let a = accounts.into_iter().find(|a| a.id == o.account)?;
        let db = store::open().ok()?;
        let sent = store::folder_by_role(&db, &a.id, "sent").map(|f| f.path);
        Some((a, sent))
    }));
    // what didn't go before the app closed goes now
    work::poke_outbox();
    // the copy's words beyond what's kept go, once a day at most
    crate::pool::spawn(|| {
        if let Ok(db) = store::open() {
            let p = plan();
            if p.days > 0 {
                let before = fmt::now() - p.days * 86400;
                store::drop_bodies_before(&db, before - 30 * 86400);
                store::drop_messages_before(&db, before - 60 * 86400);
            }
        }
    });
    boxes();
    relist(true);
    prefs::refresh();
}

fn plan() -> work::Plan {
    work::plan()
}

/// The accounts changed (Settings): threads for the new ones, none for the
/// ones gone or off.
pub fn accounts_changed() {
    let accounts = account::load();
    let old = with(|s| std::mem::replace(&mut s.accounts, accounts.clone()));
    for a in &old {
        let now = accounts.iter().find(|x| x.id == a.id);
        let same = now.is_some_and(|n| n.on && serde_json::to_string(n).ok() == serde_json::to_string(a).ok());
        if !same {
            if let Some(h) = with(|s| s.hands.remove(&a.id)) {
                h.stop();
            }
        }
        if now.is_none() {
            let id = a.id.clone();
            crate::pool::spawn(move || {
                if let Ok(db) = store::open() {
                    store::forget_account(&db, &id);
                }
            });
            with(|s| s.status.remove(&a.id));
        }
    }
    if with(|s| s.started) {
        for a in accounts.iter().filter(|a| a.on) {
            if !with(|s| s.hands.contains_key(&a.id)) {
                let h = work::start(a.clone());
                with(|s| s.hands.insert(a.id.clone(), h));
            }
        }
    }
    with(|s| {
        if !s.account.is_empty() && !s.accounts.iter().any(|a| a.id == s.account) {
            s.account.clear();
        }
    });
    boxes();
    relist(true);
}

/// What Settings says about an account: when it was last checked, or what's
/// wrong. True when something is.
pub fn account_state(id: &str) -> (String, bool) {
    with(|s| match s.status.get(id) {
        Some(st) if st.trouble.is_some() => (st.trouble.as_ref().map(|t| t.words.clone()).unwrap_or_default(), true),
        Some(st) if !st.busy.is_empty() => (st.busy.clone(), false),
        Some(st) if st.fine_at > 0 => (format!("Checked {}", fmt::short_ago(st.fine_at)), false),
        _ if s.hands.contains_key(id) => ("Signing in…".into(), false),
        _ => ("Not checked yet".into(), false),
    })
}

/// Forgets the copy on this computer (Settings): the threads stop, the
/// file goes, and everything is brought in again.
pub fn forget_copy() {
    let hands: Vec<work::Hands> = with(|s| s.hands.drain().map(|(_, h)| h).collect());
    for h in &hands {
        h.stop();
    }
    store::close_ui();
    let path = store::path();
    for suffix in ["", "-wal", "-shm"] {
        let mut p = path.clone().into_os_string();
        p.push(suffix);
        let _ = std::fs::remove_file(std::path::PathBuf::from(p));
    }
    with(|s| {
        s.shown.clear();
        s.asked.clear();
        s.status.clear();
        s.lines.clear();
        s.convs.clear();
        s.list_sig = 0;
    });
    close_open();
    let accounts = with(|s| s.accounts.clone());
    for a in accounts.iter().filter(|a| a.on) {
        let h = work::start(a.clone());
        with(|s| s.hands.insert(a.id.clone(), h));
    }
    boxes();
    relist(true);
    toast::say("The copy here is gone. Your mail is being brought in again.");
}

pub fn show(_route: &str, again: bool) {
    if !with(|s| s.started) {
        start();
    }
    if again {
        with(|s| {
            s.cursor = -1;
        });
        close_open();
        m().set_list_tick(m().get_list_tick() + 1);
    }
    boxes();
    relist(false);
}

/// The passwords and sign-ins, wherever this computer keeps them.
pub fn forget_passwords() {
    for a in account::load() {
        secret::forget(&a.id);
    }
}

pub fn left() {
    m().set_menu(ss(""));
}

/// Every minute: snoozes that have run out come back, and the times in the
/// list move on.
pub fn minute() {
    snooze_choices();
    if !with(|s| s.started) {
        return;
    }
    let woke = store::with(store::wake_due).unwrap_or_default();
    if !woke.is_empty() {
        toast::say(&if woke.len() == 1 { "A snoozed conversation is back in your inbox.".to_string() } else { format!("{} snoozed conversations are back in your inbox.", woke.len()) });
    }
    with(|s| s.list_sig = 0);
    relist(false);
    boxes();
}

pub fn look_now() {
    let any = with(|s| {
        for h in s.hands.values() {
            let _ = h.look.send(work::Job::Look { only: None });
        }
        !s.hands.is_empty()
    });
    if any {
        m().set_busy(ss("Looking for new mail…"));
    } else if with(|s| s.accounts.is_empty()) {
        nav::go("settings:mail");
    }
    work::poke_outbox();
}

pub(crate) fn send_job(account: &str, job: work::Job) {
    with(|s| {
        if let Some(h) = s.hands.get(account) {
            let _ = h.act.send(job);
        }
    });
}

// ── what the threads say ────────────────────────────────────────────────────

pub(crate) fn on_event(ev: work::Event) {
    match ev {
        work::Event::Changed { account, folders } => {
            let _ = account;
            if folders {
                FOLDERS_DUE.with(|f| f.set(true));
            }
            soon();
        }
        work::Event::Busy { account, words } => {
            with(|s| s.status.entry(account).or_default().busy = words);
            status_line();
        }
        work::Event::Fine { account } => {
            with(|s| {
                let st = s.status.entry(account).or_default();
                st.busy.clear();
                st.trouble = None;
                st.fine_at = fmt::now();
            });
            status_line();
            prefs::refresh();
        }
        work::Event::Trouble { account, err } => {
            with(|s| {
                let st = s.status.entry(account.clone()).or_default();
                st.busy.clear();
                st.trouble = Some(err.clone());
            });
            status_line();
            prefs::refresh();
        }
        work::Event::Fresh { account, ids } => notify(&account, &ids),
        work::Event::Sent { out, ok, words } => {
            if ok {
                let s = if words.trim().is_empty() { "Sent.".to_string() } else { format!("Sent: {}", words.trim()) };
                toast::say(&s);
                with(|s| s.list_sig = 0);
            } else {
                toast::bad(&words);
            }
            let _ = out;
            soon();
            boxes();
        }
        work::Event::Answered { reply } => {
            if let Some((account, row)) = reply.split_once('\u{1f}') {
                if let Ok(row) = row.parse::<i64>() {
                    set_flag(account, &[row], "\\Answered", true);
                }
            }
        }
        work::Event::NoBody { id, words } => {
            with(|s| {
                s.body_trouble.insert(id, words);
                s.asked.remove(&id);
            });
            letters();
        }
    }
}

/// Changes come in bursts: the list again once they settle.
fn soon() {
    DEBOUNCE.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(180), || {
            with(|s| s.hidden.clear());
            if FOLDERS_DUE.with(|f| f.replace(false)) {
                boxes();
            } else {
                counts();
            }
            relist(false);
            letters();
        })
    });
}

fn status_line() {
    let (busy, trouble, trouble_account, fine) = with(|s| {
        let busy = s.status.values().map(|x| x.busy.clone()).find(|b| !b.is_empty()).unwrap_or_default();
        let bad = s.accounts.iter().filter(|a| a.on).find_map(|a| s.status.get(&a.id).and_then(|x| x.trouble.clone()).map(|t| (a.clone(), t)));
        let fine = s.status.values().map(|x| x.fine_at).max().unwrap_or(0);
        match bad {
            Some((a, t)) => {
                let words = if s.accounts.len() > 1 { format!("{}: {}", a.shown_name(), t.words) } else { t.words.clone() };
                (busy, words, a.id.clone(), fine)
            }
            None => (busy, String::new(), String::new(), fine),
        }
    });
    let mm = m();
    mm.set_busy(ss(&busy));
    mm.set_trouble(ss(&trouble));
    mm.set_trouble_account(ss(&trouble_account));
    let _ = fine;
    line();
}

fn line() {
    let (fine, n) = with(|s| (s.status.values().map(|x| x.fine_at).max().unwrap_or(0), s.lines.len()));
    let _ = n;
    let checked = if fine > 0 { format!("Checked {}", fmt::short_ago(fine)) } else { String::new() };
    let unread = m().get_unread();
    let box_key = with(|s| s.box_key.clone());
    let words = if box_key == "inbox" && unread > 0 {
        let u = format!("{unread} unread");
        if checked.is_empty() { u } else { format!("{u} · {checked}") }
    } else {
        checked
    };
    m().set_line(ss(words));
}

// ── the sidebar ─────────────────────────────────────────────────────────────

fn scope_accounts(s: &State) -> Vec<Account> {
    s.accounts.iter().filter(|a| a.on && (s.account.is_empty() || s.account == a.id)).cloned().collect()
}

/// The folders a box stands for, account by account.
fn box_folders(db: &rusqlite::Connection, accounts: &[Account], key: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(rest) = key.strip_prefix("folder:") {
        if let Some((a, p)) = rest.split_once('\u{1f}') {
            if accounts.iter().any(|x| x.id == a) {
                out.push((a.to_string(), p.to_string()));
            }
        }
        return out;
    }
    for a in accounts {
        let fs = store::folders(db, &a.id);
        let pick = |role: &str| fs.iter().find(|f| f.role == role).map(|f| f.path.clone());
        let path = match key {
            "inbox" => pick("inbox").or_else(|| Some("INBOX".into())),
            "sent" => pick("sent"),
            "drafts" => pick("drafts"),
            "archive" => pick("archive").or_else(|| pick("all")),
            "junk" => pick("junk"),
            "trash" => pick("trash"),
            "starred" => {
                for f in fs.iter().filter(|f| f.selectable && !matches!(f.role.as_str(), "junk" | "trash" | "flagged" | "important")) {
                    out.push((a.id.clone(), f.path.clone()));
                }
                None
            }
            _ => None,
        };
        if let Some(p) = path {
            out.push((a.id.clone(), p));
        }
    }
    out
}

fn skip_for(db: &rusqlite::Connection, accounts: &[Account], key: &str) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    for a in accounts {
        let fs = store::folders(db, &a.id);
        let mut skip: Vec<String> = Vec::new();
        for f in &fs {
            let role = f.role.as_str();
            let keep = (key == "trash" && role == "trash") || (key == "junk" && role == "junk");
            if (role == "trash" || role == "junk") && !keep {
                skip.push(f.path.clone());
            }
        }
        out.insert(a.id.clone(), skip);
    }
    out
}

pub(crate) fn boxes() {
    let (accounts, all_accounts, box_key, account_filter) = with(|s| (scope_accounts(s), s.accounts.clone(), s.box_key.clone(), s.account.clone()));
    let mm = m();
    mm.set_no_accounts(all_accounts.is_empty());
    let Some(out) = store::with(|db| {
        let count = |key: &str, unread: bool| -> i32 {
            let folders = box_folders(db, &accounts, key);
            if unread { store::unread_threads(db, &folders, None) as i32 } else { 0 }
        };
        let inbox_folders = box_folders(db, &accounts, "inbox");
        let p = prefs();
        let inbox_unread = if p.piles { store::unread_threads(db, &inbox_folders, Some(parse::PEOPLE)) } else { store::unread_threads(db, &inbox_folders, None) } as i32;
        let drafts = store::drafts(db).into_iter().filter(|d| account_filter.is_empty() || d.1 == account_filter).count() as i32;
        let outbox = store::outbox(db).into_iter().filter(|o| account_filter.is_empty() || o.account == account_filter).count() as i32;
        let snoozed = store::snoozed(db).into_iter().filter(|x| account_filter.is_empty() || x.0 == account_filter).count() as i32;
        let has = |role: &str| accounts.iter().any(|a| store::folders(db, &a.id).iter().any(|f| f.role == role || (role == "archive" && f.role == "all")));
        let gmail_only = !accounts.is_empty() && accounts.iter().all(|a| a.kind == account::Kind::Gmail);
        let mut rows = vec![
            MailBox { key: ss("inbox"), label: ss("Inbox"), count: inbox_unread, loud: true, ..Default::default() },
            MailBox { key: ss("starred"), label: ss("Starred"), ..Default::default() },
        ];
        if snoozed > 0 {
            rows.push(MailBox { key: ss("snoozed"), label: ss("Snoozed"), count: snoozed, ..Default::default() });
        }
        rows.push(MailBox { key: ss("drafts"), label: ss("Drafts"), count: drafts, ..Default::default() });
        rows.push(MailBox { key: ss("sent"), label: ss("Sent"), ..Default::default() });
        if outbox > 0 {
            rows.push(MailBox { key: ss("outbox"), label: ss("Outbox"), count: outbox, loud: true, ..Default::default() });
        }
        if has("archive") || accounts.is_empty() {
            rows.push(MailBox { key: ss("archive"), label: ss(if gmail_only { "All mail" } else { "Archive" }), ..Default::default() });
        }
        rows.push(MailBox { key: ss("junk"), label: ss("Spam"), count: count("junk", true), ..Default::default() });
        rows.push(MailBox { key: ss("trash"), label: ss("Bin"), ..Default::default() });
        // your own folders
        let mut folders = Vec::new();
        for a in &accounts {
            let fs: Vec<store::Folder> = store::folders(db, &a.id).into_iter().filter(|f| f.role.is_empty() && !imap::hidden_role(&f.role)).collect();
            if fs.is_empty() {
                continue;
            }
            if accounts.len() > 1 || all_accounts.len() > 1 {
                folders.push(MailBox { head: ss(a.shown_name()), ..Default::default() });
            }
            for f in fs {
                let key = format!("folder:{}\u{1f}{}", a.id, f.path);
                let unread = if f.synced > 0 { store::unread_here(db, &a.id, &f.path) } else { f.unseen };
                folders.push(MailBox {
                    key: ss(&key),
                    label: ss(&f.name),
                    count: unread as i32,
                    loud: false,
                    depth: f.depth as i32,
                    head: ss(""),
                });
            }
        }
        (rows, folders, inbox_unread)
    }) else {
        return;
    };
    let (rows, folders, unread) = out;
    mm.set_boxes(vm(rows));
    mm.set_folders(vm(folders));
    mm.set_box(ss(&box_key));
    mm.set_unread(unread);
    let list: Vec<(String, String)> = std::iter::once(("".to_string(), "All accounts".to_string())).chain(all_accounts.iter().filter(|a| a.on).map(|a| (a.id.clone(), a.shown_name()))).collect();
    if all_accounts.iter().filter(|a| a.on).count() > 1 {
        mm.set_accounts(vm(list.iter().map(|(k, l)| Choice { key: ss(k), label: ss(l), ..Default::default() }).collect()));
    } else {
        mm.set_accounts(vm(Vec::new()));
    }
    mm.set_account(ss(&account_filter));
    mm.set_account_label(ss(list.iter().find(|(k, _)| *k == account_filter).map(|(_, l)| l.clone()).unwrap_or_else(|| "All accounts".into())));
    line();
}

/// Only the counts (a burst of changes).
fn counts() {
    boxes();
}

fn go_box(key: &str) {
    with(|s| {
        s.box_key = key.to_string();
        s.limit = PAGE;
        s.cursor = -1;
        s.picked.clear();
        s.query.clear();
    });
    m().set_query(ss(""));
    close_open();
    if nav::current() != "mail" {
        nav::go("mail");
    }
    // a folder of your own is kept up to date from now on
    if let Some(rest) = key.strip_prefix("folder:") {
        if let Some((a, p)) = rest.split_once('\u{1f}') {
            with(|s| {
                if let Some(h) = s.hands.get(a) {
                    let _ = h.look.send(work::Job::Look { only: Some(vec![p.to_string()]) });
                }
            });
        }
    }
    boxes();
    relist(true);
    m().set_list_tick(m().get_list_tick() + 1);
}

// ── the list ────────────────────────────────────────────────────────────────

fn title_of(key: &str) -> String {
    match key {
        "inbox" => "Inbox".into(),
        "starred" => "Starred".into(),
        "snoozed" => "Snoozed".into(),
        "drafts" => "Drafts".into(),
        "sent" => "Sent".into(),
        "outbox" => "Outbox".into(),
        "archive" => {
            let gmail = with(|s| !s.accounts.is_empty() && s.accounts.iter().all(|a| a.kind == account::Kind::Gmail));
            if gmail { "All mail".into() } else { "Archive".into() }
        }
        "junk" => "Spam".into(),
        "trash" => "Bin".into(),
        k => k.strip_prefix("folder:").and_then(|r| r.split_once('\u{1f}')).map(|(_, p)| p.rsplit(['/', '.']).next().unwrap_or(p).to_string()).map(|p| imap::utf7_decode(&p)).unwrap_or_else(|| "Mail".into()),
    }
}

fn when_short(t: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let now = Local::now();
    let days = (now.date_naive() - d.date_naive()).num_days();
    if days <= 0 {
        d.format("%H:%M").to_string()
    } else if days < 7 {
        d.format("%a").to_string()
    } else if d.year() == now.year() {
        d.format("%-d %b").to_string()
    } else {
        d.format("%-d %b %Y").to_string()
    }
}

fn day_heading(t: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return "Undated".into() };
    let now = Local::now();
    let days = (now.date_naive() - d.date_naive()).num_days();
    if days <= 0 {
        "Today".into()
    } else if days == 1 {
        "Yesterday".into()
    } else if days < 7 {
        "This week".into()
    } else if d.year() == now.year() && d.month() == now.month() {
        "Earlier this month".into()
    } else if d.year() == now.year() {
        d.format("%B").to_string()
    } else {
        d.format("%B %Y").to_string()
    }
}

fn who_line(c: &Conv, sent_box: bool) -> (String, Person) {
    if sent_box {
        let latest = c.here.first().or(c.all.last());
        let to: Vec<String> = latest.map(|m| m.to.iter().chain(m.cc.iter()).map(|p| p.short()).collect()).unwrap_or_default();
        let first = latest.and_then(|m| m.to.first().cloned()).unwrap_or_default();
        return (if to.is_empty() { "To no one yet".into() } else { format!("To {}", to.join(", ")) }, first);
    }
    let mut names: Vec<String> = Vec::new();
    let mut face = Person::default();
    for m in &c.all {
        let n = if is_mine(&m.from.addr) { "me".to_string() } else { m.from.short() };
        if !is_mine(&m.from.addr) {
            face = m.from.clone();
        }
        names.retain(|x| x != &n);
        names.push(n);
    }
    if face.addr.is_empty() {
        face = c.all.last().map(|m| m.from.clone()).unwrap_or_default();
    }
    // one sender: the whole name, as the reader shows it
    if names.len() == 1 && names[0] != "me" {
        return (face.full(), face);
    }
    // newest last reads oddly: the first sender, then the latest ones
    let shown = if names.len() > 3 { format!("{} … {}", names[0], names[names.len() - 2..].join(", ")) } else { names.join(", ") };
    (shown, face)
}

fn conv_row(c: &Conv, s: &State, multi: bool) -> MailRow {
    let sent_box = s.box_key == "sent" || s.box_key == "drafts" || s.box_key == "outbox";
    let (who, face) = who_line(c, sent_box);
    let latest = c.here.first().or(c.all.last());
    let snippet = c.all.iter().rev().find(|m| !m.snippet.is_empty()).map(|m| m.snippet.clone()).unwrap_or_default();
    let acct = s.accounts.iter().find(|a| a.id == c.account);
    let key = Line::Conv(c.account.clone(), c.thread.clone()).key();
    MailRow {
        key: ss(&key),
        who: ss(who),
        count: if c.all.len() > 1 { c.all.len() as i32 } else { 0 },
        initial: ss(initial(&face)),
        tint: tint_of(&face.addr),
        subject: ss(if c.subject.trim().is_empty() { "(no subject)" } else { c.subject.trim() }),
        snippet: ss(snippet),
        when: ss(when_short(c.latest)),
        day: ss(""),
        unread: c.here.iter().any(|m| !m.flags.seen),
        starred: c.all.iter().any(|m| m.flags.flagged),
        files: c.all.iter().any(|m| m.attach),
        answered: latest.is_some_and(|m| m.flags.answered),
        account: ss(if multi { acct.map(|a| a.shown_name()).unwrap_or_default() } else { String::new() }),
        account_tint: acct.map(|a| a.tint as i32).unwrap_or(0),
        note: ss(""),
        note_bad: false,
        picked: s.picked.contains(&key),
    }
}

/// The list again. `top`: a new list (the cursor and the reader start over).
pub(crate) fn relist(top: bool) {
    let (box_key, pile, query, limit, accounts, all_count, hidden) = with(|s| (s.box_key.clone(), s.pile, s.query.clone(), s.limit, scope_accounts(s), s.accounts.iter().filter(|a| a.on).count(), s.hidden.clone()));
    let p = prefs();
    let multi = all_count > 1;
    let piled = box_key == "inbox" && p.piles && query.is_empty();
    let got = store::with(|db| {
        let mut lines: Vec<Line> = Vec::new();
        let mut convs: HashMap<String, Conv> = HashMap::new();
        let mut rows: Vec<MailRow> = Vec::new();
        let mut piles = [0i64; 3];
        let mut more = false;
        let st = ST.with(|s| s.borrow().picked.clone());
        let pseudo = State { accounts: with(|s| s.accounts.clone()), box_key: box_key.clone(), picked: st, ..Default::default() };
        match box_key.as_str() {
            "outbox" => {
                for o in store::outbox(db).into_iter().filter(|o| accounts.iter().any(|a| a.id == o.account)) {
                    let line = Line::Out(o.id);
                    let failed = o.state == "failed";
                    let note = if failed {
                        format!("Not sent: {}", o.error)
                    } else if o.state == "sending" {
                        "Sending now".into()
                    } else if !o.error.is_empty() {
                        format!("Waiting: {}", o.error)
                    } else {
                        format!("Goes {}", if o.at - fmt::now() < 120 { "in a moment".to_string() } else { ahead(o.at) })
                    };
                    rows.push(MailRow {
                        key: ss(line.key()),
                        who: ss(format!("To {}", o.to_line)),
                        initial: ss("→"),
                        tint: tint_of(&o.to_line),
                        subject: ss(if o.subject.is_empty() { "(no subject)" } else { &o.subject }),
                        when: ss(when_short(o.at)),
                        note: ss(note),
                        note_bad: failed,
                        ..Default::default()
                    });
                    lines.push(line);
                }
            }
            "snoozed" => {
                for (a, t, until) in store::snoozed(db).into_iter().filter(|x| accounts.iter().any(|a| a.id == x.0)) {
                    let skip = skip_for(db, &accounts, "snoozed").remove(&a).unwrap_or_default();
                    if let Some(c) = store::conversation(db, &a, &t, &skip) {
                        let mut r = conv_row(&c, &pseudo, multi);
                        r.note = ss(format!("Back {}", fmt::until(until)));
                        r.when = ss(when_short(until));
                        let line = Line::Conv(a, t);
                        convs.insert(line.key(), c);
                        rows.push(r);
                        lines.push(line);
                    }
                }
            }
            key => {
                if key == "drafts" {
                    for (id, acct, json, updated) in store::drafts(db).into_iter().filter(|d| accounts.iter().any(|a| a.id == d.1)) {
                        let Ok(d) = serde_json::from_str::<compose::Draft>(&json) else { continue };
                        if d.is_empty() {
                            continue;
                        }
                        let line = Line::Draft(id);
                        rows.push(MailRow {
                            key: ss(line.key()),
                            who: ss(if d.to_line().is_empty() { "To no one yet".to_string() } else { format!("To {}", d.to_line()) }),
                            initial: ss("✎"),
                            tint: tint_of(&acct),
                            subject: ss(if d.subject.trim().is_empty() { "(no subject)" } else { d.subject.trim() }),
                            snippet: ss(compose::plain_of(&d.text).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect::<String>()),
                            when: ss(when_short(updated)),
                            note: ss("Draft"),
                            files: !d.files.is_empty(),
                            ..Default::default()
                        });
                        lines.push(line);
                    }
                }
                // a search looks through every folder (spam and the bin only
                // when you search in them)
                let folders = if !query.is_empty() && !matches!(key, "junk" | "trash") && !key.starts_with("folder:") { box_folders(db, &accounts, "starred") } else { box_folders(db, &accounts, key) };
                let scope = Scope {
                    folders: folders.clone(),
                    starred: key == "starred",
                    unread_only: false,
                    query: query.clone(),
                    skip: skip_for(db, &accounts, key),
                    hide_snoozed: key == "inbox",
                };
                let want = if piled { limit * 3 + 60 } else { limit + 1 };
                let all = store::conversations(db, &scope, want);
                for c in all {
                    let here: Vec<Msg> = c.here.iter().filter(|m| !hidden.contains(&m.id)).cloned().collect();
                    if here.is_empty() {
                        continue;
                    }
                    let mut c = c;
                    c.here = here;
                    c.all.retain(|m| !hidden.contains(&m.id));
                    if piled {
                        let pl = c.here.first().map(|m| m.pile).unwrap_or(0).clamp(0, 2);
                        if c.here.iter().any(|m| !m.flags.seen) {
                            piles[pl as usize] += 1;
                        }
                        if pl != pile {
                            continue;
                        }
                    }
                    if rows.len() >= limit + if key == "drafts" { 1000 } else { 0 } {
                        more = true;
                        continue;
                    }
                    let line = Line::Conv(c.account.clone(), c.thread.clone());
                    let mut r = conv_row(&c, &pseudo, multi);
                    if key == "drafts" {
                        r.note = ss("Draft");
                    }
                    rows.push(r);
                    convs.insert(line.key(), c);
                    lines.push(line);
                }
                if piled {
                    // counts of each pile, unread
                    let fs = folders;
                    for (i, n) in piles.iter_mut().enumerate() {
                        *n = store::unread_threads(db, &fs, Some(i as i64));
                    }
                }
            }
        }
        // day headings
        let mut last = String::new();
        let keyed_time = |r: &MailRow| r.when.to_string();
        let _ = keyed_time;
        for (i, l) in lines.iter().enumerate() {
            let t = match l {
                Line::Conv(..) => convs.get(&l.key()).map(|c| c.latest).unwrap_or(0),
                _ => 0,
            };
            if t > 0 && box_key != "snoozed" {
                let h = day_heading(t);
                if h != last {
                    rows[i].day = ss(&h);
                    last = h;
                }
            }
        }
        (lines, convs, rows, piles, more)
    });
    let Some((lines, convs, rows, piles, more)) = got else { return };
    // nothing changed: leave the list alone (it keeps its scroll and hover)
    let sig = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for r in &rows {
            (r.key.as_str(), r.unread, r.starred, r.snippet.as_str(), r.when.as_str(), r.count, r.note.as_str(), r.picked, r.day.as_str(), r.who.as_str(), r.subject.as_str()).hash(&mut h);
        }
        (piles, more, box_key.as_str()).hash(&mut h);
        h.finish()
    };
    let changed = with(|s| {
        let changed = s.list_sig != sig || top;
        s.list_sig = sig;
        s.lines = lines;
        s.convs = convs;
        if top {
            s.cursor = -1;
            s.anchor = None;
        }
        // the open conversation's place, by key
        let open_key = s.open.as_ref().map(|o| o.key());
        if let Some(k) = open_key {
            if let Some(i) = s.lines.iter().position(|l| l.key() == k) {
                s.cursor = i as i32;
            }
        }
        if s.cursor >= s.lines.len() as i32 {
            s.cursor = s.lines.len() as i32 - 1;
        }
        let keys: HashSet<String> = s.lines.iter().map(|l| l.key()).collect();
        s.picked.retain(|k| keys.contains(k));
        changed
    });
    let mm = m();
    if changed {
        mm.set_rows(vm(rows));
    }
    mm.set_more(more);
    mm.set_cursor(with(|s| s.cursor));
    mm.set_picked(with(|s| s.picked.len() as i32));
    if changed {
        show_cursor();
    }
    mm.set_title(ss(if !query.is_empty() && !matches!(box_key.as_str(), "junk" | "trash") && !box_key.starts_with("folder:") { "All mail".to_string() } else { title_of(&box_key) }));
    mm.set_piled(piled);
    mm.set_pile(ss(match pile {
        parse::NEWS => "news",
        parse::NOTICES => "notices",
        _ => "people",
    }));
    let label = |n: i64, w: &str| if n > 0 { format!("{w} {n}") } else { w.to_string() };
    let _ = label;
    mm.set_piles(vm(vec![
        Choice { key: ss("people"), label: ss("People"), note: ss(if piles[0] > 0 { piles[0].to_string() } else { String::new() }), icon: Default::default() },
        Choice { key: ss("news"), label: ss("Newsletters"), note: ss(if piles[1] > 0 { piles[1].to_string() } else { String::new() }), icon: Default::default() },
        Choice { key: ss("notices"), label: ss("Notifications"), note: ss(if piles[2] > 0 { piles[2].to_string() } else { String::new() }), icon: Default::default() },
    ]));
    let (empty, empty_line) = empty_words(&box_key, pile, piled, &query);
    mm.set_empty(ss(empty));
    mm.set_empty_line(ss(empty_line));
    mm.set_ready(true);
    // a conversation that left the list (archived elsewhere) stays open:
    // it's still worth reading; the reader is updated by letters()
    line();
}

fn empty_words(box_key: &str, pile: i64, piled: bool, query: &str) -> (String, String) {
    if !query.is_empty() {
        return (format!("Nothing here for \"{query}\""), "Search looks at what's kept on this computer: subjects, people and the words of the mail.".into());
    }
    if with(|s| s.accounts.is_empty()) {
        return ("No mail accounts yet".into(), "Add Proton (through Bridge), Gmail, Outlook or any other in Settings → Mail.".into());
    }
    if with(|s| s.status.values().all(|x| x.fine_at == 0) && !s.status.is_empty()) {
        return ("Bringing in your mail".into(), "The first look takes a little while.".into());
    }
    match box_key {
        "inbox" if piled && pile == parse::NEWS => ("No newsletters".into(), "Mail sent to many at once (with an unsubscribe link) waits here.".into()),
        "inbox" if piled && pile == parse::NOTICES => ("No notifications".into(), "Receipts, alerts and other mail written by machines wait here.".into()),
        "inbox" => ("Nothing in your inbox".into(), "All read and put away.".into()),
        "starred" => ("Nothing starred".into(), "Star a conversation (s) to keep it here.".into()),
        "snoozed" => ("Nothing snoozed".into(), "A snoozed conversation leaves the inbox and comes back when you said.".into()),
        "drafts" => ("No drafts".into(), String::new()),
        "outbox" => ("The outbox is empty".into(), String::new()),
        "junk" => ("No spam".into(), String::new()),
        "trash" => ("The bin is empty".into(), String::new()),
        _ => ("Nothing here".into(), String::new()),
    }
}

fn pick(i: usize, run: bool) {
    with(|s| {
        let Some(l) = s.lines.get(i) else { return };
        let key = l.key();
        if run {
            if let Some(a) = s.anchor {
                let (lo, hi) = (a.min(i), a.max(i));
                let keys: Vec<String> = s.lines[lo..=hi].iter().map(|l| l.key()).collect();
                s.picked.extend(keys);
                return;
            }
        }
        if !s.picked.remove(&key) {
            s.picked.insert(key);
        }
        s.anchor = Some(i);
    });
    with(|s| s.list_sig = 0);
    relist(false);
}

// ── the open conversation ───────────────────────────────────────────────────

fn open_index(i: usize, from_list: bool) {
    let Some(line) = with(|s| s.lines.get(i).cloned()) else { return };
    with(|s| s.cursor = i as i32);
    m().set_cursor(i as i32);
    match &line {
        Line::Draft(id) => {
            writer::open_draft(id);
            return;
        }
        Line::Out(_) => {}
        Line::Conv(..) => {}
    }
    let same = with(|s| s.open.as_ref() == Some(&line));
    if !same {
        with(|s| {
            s.open = Some(line.clone());
            s.folds.clear();
            s.destroy_armed = None;
        });
        m().set_reader_tick(m().get_reader_tick() + 1);
        m().set_menu(ss(""));
    }
    if let Line::Conv(a, _) = &line {
        if from_list && prefs().mark_read {
            let unread: Vec<i64> = with(|s| s.convs.get(&line.key()).map(|c| c.all.iter().filter(|m| !m.flags.seen).map(|m| m.id).collect()).unwrap_or_default());
            if !unread.is_empty() {
                set_flag(a, &unread, "\\Seen", true);
            }
        }
    }
    letters();
}

fn close_open() {
    with(|s| {
        s.open = None;
        s.folds.clear();
    });
    let mm = m();
    mm.set_open(ss(""));
    mm.set_letters(vm(Vec::new()));
    mm.set_subject(ss(""));
    mm.set_menu(ss(""));
}

fn open_conv() -> Option<Conv> {
    let line = with(|s| s.open.clone())?;
    let Line::Conv(a, t) = &line else { return None };
    if let Some(c) = with(|s| s.convs.get(&line.key()).cloned()) {
        return Some(c);
    }
    let accounts = with(|s| s.accounts.clone());
    let key = with(|s| s.box_key.clone());
    store::with(|db| {
        let skip = skip_for(db, &accounts, &key).remove(a).unwrap_or_default();
        store::conversation(db, a, t, &skip)
    })
    .flatten()
}

fn file_kind(mime: &str, name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if mime.starts_with("image/") {
        "Picture"
    } else if mime == "application/pdf" {
        "PDF"
    } else if mime == "text/calendar" || low.ends_with(".ics") {
        "Calendar"
    } else if mime.starts_with("audio/") {
        "Sound"
    } else if mime.starts_with("video/") {
        "Video"
    } else if mime == "message/rfc822" {
        "Mail"
    } else if mime.contains("zip") || mime.contains("compressed") || mime.contains("tar") {
        "Archive"
    } else if mime.contains("word") || mime.contains("opendocument.text") || low.ends_with(".doc") || low.ends_with(".docx") || low.ends_with(".odt") {
        "Document"
    } else if mime.contains("sheet") || mime.contains("excel") || low.ends_with(".csv") {
        "Spreadsheet"
    } else if mime.contains("presentation") || mime.contains("powerpoint") {
        "Slides"
    } else {
        "File"
    }
}

pub fn size_words(n: u64) -> String {
    if n < 1000 {
        format!("{n} B")
    } else if n < 1_000_000 {
        format!("{} KB", (n as f64 / 1000.0).round() as u64)
    } else {
        format!("{:.1} MB", n as f64 / 1_000_000.0)
    }
}

fn people_words(list: &[Person], me_first: bool) -> String {
    let names: Vec<String> = list.iter().map(|p| if is_mine(&p.addr) { "you".to_string() } else { p.short() }).collect();
    let mut names = names;
    if me_first {
        if let Some(i) = names.iter().position(|n| n == "you") {
            let you = names.remove(i);
            names.insert(0, you);
        }
    }
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{} and {}", names[0], names[1]),
        3 => format!("{}, {} and {}", names[0], names[1], names[2]),
        n => format!("{}, {} and {} others", names[0], names[1], n - 2),
    }
}

fn header_lines(m: &Msg, l: Option<&parse::Letter>) -> String {
    let list = |v: &[Person]| v.iter().map(|p| p.header()).collect::<Vec<_>>().join(", ");
    let mut out = vec![format!("From: {}", m.from.header())];
    if !m.reply_to.is_empty() && m.reply_to.iter().any(|r| !r.addr.eq_ignore_ascii_case(&m.from.addr)) {
        out.push(format!("Reply to: {}", list(&m.reply_to)));
    }
    if !m.to.is_empty() {
        out.push(format!("To: {}", list(&m.to)));
    }
    if !m.cc.is_empty() {
        out.push(format!("Cc: {}", list(&m.cc)));
    }
    out.push(format!("Date: {}", long_when(m.date)));
    out.push(format!("Subject: {}", m.subject));
    if !m.list_id.is_empty() {
        out.push(format!("List: {}", m.list_id));
    }
    if let Some(l) = l {
        let _ = l;
    }
    let folder = imap::utf7_decode(&m.folder);
    out.push(format!("Kept in: {folder}"));
    out.join("\n")
}

/// A time ahead, by the clock: "today at 13:00", "tomorrow at 08:00",
/// "Monday 21 December at 08:00".
pub(crate) fn ahead(t: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let today = Local::now().date_naive();
    let day = d.date_naive();
    let clock = d.format("%H:%M");
    if day == today {
        format!("today at {clock}")
    } else if Some(day) == today.succ_opt() {
        format!("tomorrow at {clock}")
    } else {
        format!("{} at {clock}", d.format("%A %-d %B"))
    }
}

pub(crate) fn long_when(t: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(d) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let rel = if t > fmt::now() { fmt::until(t) } else { fmt::short_ago(t) };
    format!("{} ({rel})", d.format("%A %-d %B %Y, %H:%M"))
}

fn folder_word(m: &Msg, s: &State) -> String {
    let (db_role, delim) = store::with(|db| store::folder(db, &m.account, &m.folder).map(|f| (f.role, f.delim))).flatten().unwrap_or_default();
    let here = match s.box_key.as_str() {
        "inbox" => db_role == "inbox",
        "sent" => db_role == "sent",
        "archive" => db_role == "archive" || db_role == "all",
        "junk" => db_role == "junk",
        "trash" => db_role == "trash",
        "drafts" => db_role == "drafts",
        "starred" | "snoozed" => true,
        k => k.ends_with(&format!("\u{1f}{}", m.folder)),
    };
    // a search shows where each mail is
    let here = here && s.query.is_empty();
    // a draft says so itself; Sent shows as the tag of your own mail
    if here || db_role == "drafts" {
        return String::new();
    }
    match db_role.as_str() {
        "inbox" => "Inbox".into(),
        "sent" => "Sent".into(),
        "archive" => "Archive".into(),
        "all" => "All mail".into(),
        "junk" => "Spam".into(),
        "trash" => "Bin".into(),
        "drafts" => "Drafts".into(),
        _ => {
            let p = imap::shown_path(&m.folder, &delim);
            if delim.is_empty() { p } else { p.replace(delim.as_str(), " / ") }
        }
    }
}

fn cid_map(id: i64, l: &parse::Letter) -> HashMap<String, String> {
    l.files.iter().filter(|f| !f.cid.is_empty()).map(|f| (f.cid.clone(), format!("mail-part:{id}:{}", f.part))).collect()
}

/// Works out (once) what a mail shows.
fn shown_for(m: &Msg, formatted: bool, pictures: bool) -> Option<()> {
    let have = with(|s| s.shown.get(&m.id).is_some_and(|x| x.formatted == formatted && x.pictures == pictures));
    if have {
        return Some(());
    }
    let raw = store::with(|db| store::body(db, m.id)).flatten()?;
    let letter = parse::letter(&raw);
    let words = parse::words(&letter, cid_map(m.id, &letter), formatted);
    with(|s| {
        if s.shown.len() > 120 {
            s.shown.clear();
        }
        s.shown.insert(m.id, Shown { formatted, pictures, words, letter });
    });
    Some(())
}

fn block_rows(blocks: &[Block], pictures: bool) -> (Vec<NewsBlock>, Vec<String>) {
    let mut out = Vec::new();
    let mut want = Vec::new();
    for b in blocks {
        match b {
            Block::Picture { url, caption } if url.starts_with("http") && !pictures => {
                out.push(NewsBlock { kind: ss("held"), plain: ss(caption), picture_url: ss(url), ..Default::default() });
            }
            Block::Picture { url, .. } => {
                let mut row = crate::blocks::block_row(b);
                if url.starts_with("mail-part:") || url.starts_with("http") {
                    row.picture = images::get(url, Size::Large);
                    want.push(url.clone());
                }
                out.push(row);
            }
            other => out.push(crate::blocks::block_row(other)),
        }
    }
    (out, want)
}

/// The open conversation's letters again (folds kept).
pub(crate) fn letters() {
    let Some(line) = with(|s| s.open.clone()) else { return };
    let mm = m();
    match &line {
        Line::Out(id) => {
            let o = store::with(|db| store::out(db, *id)).flatten();
            let Some(o) = o else {
                close_open();
                return;
            };
            let l = parse::letter(&o.raw);
            let w = parse::words(&l, HashMap::new(), true);
            let (blocks, _) = block_rows(&w.blocks, true);
            let state = if o.state == "failed" {
                format!("Not sent: {}", o.error)
            } else if !o.error.is_empty() {
                format!("Waiting to go: {}", o.error)
            } else {
                format!("Goes {}", if o.at - fmt::now() < 120 { "in a moment".to_string() } else { ahead(o.at) })
            };
            mm.set_open(ss(line.key()));
            mm.set_subject(ss(if o.subject.is_empty() { "(no subject)" } else { &o.subject }));
            mm.set_conv_line(ss(state));
            mm.set_outgoing(true);
            mm.set_unsubscribe(ss(""));
            mm.set_conv_pile(-1);
            let me = l.head.from.clone();
            mm.set_letters(vm(vec![MailLetter {
                id: -1,
                from: ss(me.full()),
                addr: ss(&me.addr),
                initial: ss(initial(&me)),
                tint: tint_of(&me.addr),
                to: ss(format!("to {}", people_words(&l.head.to, false))),
                when: ss(when_short(o.at)),
                open: true,
                blocks: vm(blocks),
                mine: true,
                files: vm(l.files.iter().filter(|f| !f.inline).map(|f| MailFile { id: -1, part: f.part as i32, name: ss(&f.name), size: ss(size_words(f.size as u64)), kind: ss(file_kind(&f.mime, &f.name)), ..Default::default() }).collect()),
                ..Default::default()
            }]));
            return;
        }
        Line::Draft(_) => return,
        Line::Conv(..) => {}
    }
    let Some(c) = open_conv() else {
        close_open();
        return;
    };
    let p = prefs();
    let latest_id = c.all.last().map(|m| m.id).unwrap_or(0);
    // folds: unread and the latest open, the rest a line each
    with(|s| {
        for msg in &c.all {
            s.folds.entry(msg.id).or_insert_with(|| Fold { open: !msg.flags.seen || msg.id == latest_id || msg.flags.draft, ..Default::default() });
        }
    });
    let mut rows = Vec::new();
    let mut want_pics: Vec<String> = Vec::new();
    let mut unsub = String::new();
    for msg in &c.all {
        let fold = with(|s| s.folds.get(&msg.id).cloned().unwrap_or_default());
        let allowed = p.pictures == "always" || fold.pictures || store::with(|db| store::sender_pictures(db, &msg.from.addr)).unwrap_or(false) || is_mine(&msg.from.addr);
        let mine = is_mine(&msg.from.addr);
        let mut row = MailLetter {
            id: msg.id as i32,
            from: ss(if mine { "You".to_string() } else { msg.from.full() }),
            addr: ss(&msg.from.addr),
            initial: ss(initial(&msg.from)),
            tint: tint_of(&msg.from.addr),
            to: ss({
                let mut all = msg.to.clone();
                all.extend(msg.cc.iter().cloned());
                let w = people_words(&all, true);
                if w.is_empty() { String::new() } else { format!("to {w}") }
            }),
            when: ss(when_short(msg.date)),
            long_when: ss(long_when(msg.date)),
            open: fold.open,
            snippet: ss(&msg.snippet),
            show_earlier: fold.earlier,
            show_signature: fold.signature,
            show_details: fold.details,
            unread: !msg.flags.seen,
            starred: msg.flags.flagged,
            mine,
            folder: ss(with(|s| folder_word(msg, s))),
            draft: msg.flags.draft,
            ..Default::default()
        };
        if !msg.unsub.is_empty() && !mine {
            unsub = msg.from.full();
        }
        if fold.open || fold.details {
            let got = shown_for(msg, p.formatted, allowed);
            if got.is_none() {
                row.loading = true;
                let trouble = with(|s| s.body_trouble.get(&msg.id).cloned());
                if let Some(t) = trouble {
                    row.loading = false;
                    row.trouble = ss(t);
                } else if with(|s| s.asked.insert(msg.id)) {
                    send_job(&msg.account, work::Job::Body(msg.id));
                }
                row.details = ss(header_lines(msg, None));
            } else {
                with(|s| {
                    let sh = &s.shown[&msg.id];
                    let (blocks, w1) = block_rows(&sh.words.blocks, allowed);
                    let (earlier, w2) = if fold.earlier { block_rows(&sh.words.earlier, allowed) } else { (Vec::new(), Vec::new()) };
                    want_pics.extend(w1);
                    want_pics.extend(w2);
                    row.blocks = vm(blocks);
                    row.earlier = vm(earlier);
                    row.signature = ss(&sh.words.signature);
                    row.remote = if allowed { 0 } else { sh.words.remote as i32 };
                    if sh.words.earlier.is_empty() {
                        row.show_earlier = false;
                    }
                    let has_earlier = !sh.words.earlier.is_empty();
                    // "show earlier" needs to know there is some: one hidden block stands for it
                    if has_earlier && !fold.earlier {
                        row.earlier = vm(vec![NewsBlock { kind: ss("folded"), ..Default::default() }]);
                    }
                    let files: Vec<MailFile> = sh
                        .letter
                        .files
                        .iter()
                        .filter(|f| !f.inline)
                        .map(|f| {
                            let pic = if f.mime.starts_with("image/") && !f.mime.contains("svg") { format!("mail-part:{}:{}", msg.id, f.part) } else { String::new() };
                            if !pic.is_empty() {
                                want_pics.push(pic.clone());
                            }
                            MailFile {
                                id: msg.id as i32,
                                part: f.part as i32,
                                name: ss(&f.name),
                                size: ss(size_words(f.size as u64)),
                                kind: ss(file_kind(&f.mime, &f.name)),
                                picture: if pic.is_empty() { Default::default() } else { images::get(&pic, Size::Thumb) },
                                picture_url: ss(&pic),
                            }
                        })
                        .collect();
                    row.files = vm(files);
                    if let Some(inv) = &sh.letter.invite {
                        let mut bits = vec![if inv.summary.is_empty() { "An invitation".to_string() } else { inv.summary.clone() }];
                        if inv.when > 0 {
                            bits.push(long_when(inv.when).split(" (").next().unwrap_or("").to_string());
                        }
                        if !inv.place.is_empty() {
                            bits.push(inv.place.clone());
                        }
                        row.invite = ss(bits.join(" · "));
                    }
                    row.details = ss(header_lines(msg, Some(&sh.letter)));
                });
            }
        }
        rows.push(row);
    }
    // pictures that arrive after: the letters again
    for u in want_pics {
        if images::cached(&u).is_none() {
            images::when(&u, if u.starts_with("mail-part:") { Size::Large } else { Size::Large }, |_| refresh_letters_soon());
        }
    }
    let starred = c.all.iter().any(|m| m.flags.flagged);
    let unread = c.here.iter().any(|m| !m.flags.seen);
    let box_key = with(|s| s.box_key.clone());
    let accounts = with(|s| s.accounts.clone());
    let places = store::with(|db| {
        let mut out = Vec::new();
        let fs = store::folders(db, &c.account);
        for f in fs.iter().filter(|f| f.selectable && !imap::hidden_role(&f.role)) {
            if c.here.iter().any(|m| m.folder == f.path) {
                continue;
            }
            let label = match f.role.as_str() {
                "inbox" => "Inbox".to_string(),
                "sent" => "Sent".to_string(),
                "drafts" => continue,
                "archive" => "Archive".to_string(),
                "all" => "All mail".to_string(),
                "junk" => "Spam".to_string(),
                "trash" => "Bin".to_string(),
                _ => imap::shown_path(&f.path, &f.delim),
            };
            out.push(Choice { key: ss(&f.path), label: ss(label), ..Default::default() });
        }
        out
    })
    .unwrap_or_default();
    let roles: Vec<String> = store::with(|db| c.here.iter().filter_map(|m| store::folder(db, &m.account, &m.folder)).map(|f| f.role).collect()).unwrap_or_default();
    let in_inbox = roles.iter().any(|r| r == "inbox");
    let snoozed = store::with(|db| store::snoozed(db).into_iter().find(|x| x.0 == c.account && x.1 == c.thread).map(|x| x.2)).flatten();
    let multi = accounts.iter().filter(|a| a.on).count() > 1;
    let acct_name = accounts.iter().find(|a| a.id == c.account).map(|a| a.shown_name()).unwrap_or_default();
    let n = c.all.len();
    let mut bits = vec![if n == 1 { "1 mail".to_string() } else { format!("{n} mails") }];
    let people: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for m in &c.all {
            let w = if is_mine(&m.from.addr) { "you".to_string() } else { m.from.short() };
            if !v.contains(&w) {
                v.push(w);
            }
        }
        v
    };
    bits.push(people.join(", "));
    if multi {
        bits.push(acct_name);
    }
    mm.set_open(ss(line.key()));
    mm.set_subject(ss(if c.subject.trim().is_empty() { "(no subject)" } else { c.subject.trim() }));
    mm.set_conv_line(ss(bits.join(" · ")));
    mm.set_letters(vm(rows));
    mm.set_starred(starred);
    mm.set_conv_unread(unread);
    mm.set_snoozed(ss(snoozed.map(|t| format!("Snoozed until {}", ahead(t))).unwrap_or_default()));
    mm.set_unsubscribe(ss(if unsub.is_empty() { String::new() } else { format!("Unsubscribe from {unsub}") }));
    mm.set_conv_pile(if in_inbox && prefs().piles { c.here.first().map(|m| m.pile as i32).unwrap_or(0) } else { -1 });
    mm.set_places(vm(places));
    mm.set_in_bin(roles.iter().any(|r| r == "trash") || box_key == "trash");
    mm.set_in_junk(roles.iter().any(|r| r == "junk") || box_key == "junk");
    mm.set_outgoing(false);
}

fn refresh_letters_soon() {
    thread_local! { static T: slint::Timer = slint::Timer::default(); }
    T.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(120), letters));
}

fn toggle_fold(id: i64, f: impl FnOnce(&mut Fold)) {
    with(|s| f(s.folds.entry(id).or_default()));
    letters();
}

fn show_pictures(id: i64, always: bool) {
    with(|s| s.folds.entry(id).or_default().pictures = true);
    if always {
        let from = store::with(|db| store::msg(db, id).map(|m| m.from.addr)).flatten();
        if let Some(addr) = from {
            store::with(|db| store::set_sender_pictures(db, &addr, true));
            toast::say(&format!("Pictures from {addr} will show from now on."));
        }
    }
    letters();
}

// ── doing things ────────────────────────────────────────────────────────────

/// The conversations an action is for: the ones chosen, else the open one,
/// else the one under the cursor.
fn targets() -> Vec<(String, Vec<Msg>, Vec<Msg>)> {
    with(|s| {
        let keys: Vec<String> = if !s.picked.is_empty() {
            s.lines.iter().map(|l| l.key()).filter(|k| s.picked.contains(k)).collect()
        } else if let Some(o) = &s.open {
            vec![o.key()]
        } else if let Some(l) = s.lines.get(s.cursor.max(0) as usize) {
            if s.cursor >= 0 { vec![l.key()] } else { Vec::new() }
        } else {
            Vec::new()
        };
        keys.iter()
            .filter_map(|k| s.convs.get(k).map(|c| (c.account.clone(), c.here.clone(), c.all.clone())))
            .collect()
    })
}

pub(crate) fn set_flag(account: &str, ids: &[i64], flag: &'static str, on: bool) {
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
    send_job(account, work::Job::Flag { ids: ids.to_vec(), flag, on });
    with(|s| s.list_sig = 0);
    relist(false);
    letters();
    boxes();
}

fn act_star() {
    let t = targets();
    if t.is_empty() {
        return;
    }
    let on = !t.iter().all(|(_, _, all)| all.iter().any(|m| m.flags.flagged));
    for (a, here, all) in t {
        // a star goes on the latest mail; taken off, it leaves every one
        let ids: Vec<i64> = if on { here.first().or(all.last()).map(|m| vec![m.id]).unwrap_or_default() } else { all.iter().filter(|m| m.flags.flagged).map(|m| m.id).collect() };
        set_flag(&a, &ids, "\\Flagged", on);
    }
}

fn act_unread() {
    let t = targets();
    if t.is_empty() {
        return;
    }
    let unread_now = t.iter().any(|(_, here, _)| here.iter().any(|m| !m.flags.seen));
    for (a, here, all) in t {
        if unread_now {
            let ids: Vec<i64> = all.iter().filter(|m| !m.flags.seen).map(|m| m.id).collect();
            set_flag(&a, &ids, "\\Seen", true);
        } else {
            // the latest mail unread again, and the conversation closed
            let ids: Vec<i64> = here.first().map(|m| vec![m.id]).unwrap_or_default();
            set_flag(&a, &ids, "\\Seen", false);
        }
    }
    if !unread_now && with(|s| s.picked.is_empty()) {
        close_open();
    }
}

fn role_path(account: &str, role: &str) -> Option<String> {
    store::with(|db| {
        let fs = store::folders(db, account);
        fs.iter().find(|f| f.role == role).map(|f| f.path.clone()).or_else(|| if role == "archive" { fs.iter().find(|f| f.role == "all").map(|f| f.path.clone()) } else { None })
    })
    .flatten()
}

/// Moves the targets' mail (in the list's folders) to a role's folder, out of
/// sight at once, with an undo.
fn move_targets(role: &str, done_words: &str) {
    let t = targets();
    if t.is_empty() {
        return;
    }
    let mut back: Vec<(String, String, Vec<i64>)> = Vec::new();
    let mut missing = false;
    for (a, here, _) in &t {
        let Some(to) = (if role.starts_with('/') { Some(role[1..].to_string()) } else { role_path(a, role) }) else {
            missing = true;
            continue;
        };
        let mut by: HashMap<String, Vec<i64>> = HashMap::new();
        for msg in here {
            if msg.folder != to {
                by.entry(msg.folder.clone()).or_default().push(msg.id);
            }
        }
        let ids: Vec<i64> = by.values().flatten().copied().collect();
        if ids.is_empty() {
            continue;
        }
        with(|s| s.hidden.extend(ids.iter().copied()));
        send_job(a, work::Job::Move { ids: ids.clone(), to: to.clone() });
        for (from, ids) in by {
            back.push((a.clone(), from, ids));
        }
    }
    if missing {
        toast::bad(&format!("This account has no {} folder.", match role {
            "archive" => "archive",
            "junk" => "spam",
            "trash" => "bin",
            r => r,
        }));
    }
    after_away();
    if !back.is_empty() {
        let n = t.len();
        let words = if n == 1 { done_words.to_string() } else { format!("{done_words}: {n} conversations") };
        toast::offer(&words, "Undo", move || {
            for (a, from, ids) in back {
                send_job(&a, work::Job::Move { ids, to: from });
            }
            toast::say("Put back.");
        });
    }
}

/// After a conversation went away: the next one, or the list.
fn after_away() {
    let next = with(|s| {
        s.picked.clear();
        s.open.is_some()
    });
    with(|s| s.list_sig = 0);
    let cursor = with(|s| s.cursor.max(0) as usize);
    close_open();
    relist(false);
    if next && prefs().after == "next" && !with(|s| m().get_two_panes() && false || s.lines.is_empty()) {
        let n = with(|s| s.lines.len());
        if n > 0 {
            let i = cursor.min(n - 1);
            // don't open the next one in two panes: you were reading, now the list
            if !m().get_two_panes() {
                open_index(i, true);
            } else {
                with(|s| s.cursor = i as i32);
                m().set_cursor(i as i32);
            }
        }
    }
    boxes();
}

fn act_archive() {
    if outgoing_open() {
        return;
    }
    // archiving from the bin or spam puts it back in the archive too
    move_targets("archive", "Archived");
}

fn act_spam() {
    if outgoing_open() {
        return;
    }
    let in_junk = m().get_in_junk();
    if in_junk {
        move_targets("inbox", "Not spam: back in the inbox");
        // and its sender isn't spam
    } else {
        move_targets("junk", "Moved to spam");
    }
}

fn act_restore() {
    move_targets("inbox", "Back in the inbox");
}

fn act_bin() {
    if let Some(Line::Out(id)) = with(|s| s.open.clone()) {
        // not sent, and not lost: its words go back to Drafts
        let kept = store::with(|db| {
            let o = store::out(db, id)?;
            if o.state == "sending" {
                return Some(false);
            }
            store::unqueue(db, id);
            let d: compose::Draft = serde_json::from_str(&o.draft).ok()?;
            store::put_draft(db, &d.id, &d.account, &o.draft);
            Some(true)
        })
        .flatten();
        match kept {
            Some(false) => toast::bad("Too late: it's on its way."),
            Some(true) => toast::say("Taken out of the outbox. It's in Drafts."),
            None => toast::say("Taken out of the outbox. It won't be sent."),
        }
        close_open();
        relist(true);
        boxes();
        return;
    }
    if m().get_in_bin() {
        let armed = with(|s| s.destroy_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(5)));
        if !armed {
            with(|s| s.destroy_armed = Some(std::time::Instant::now()));
            toast::say("Press delete again to delete it for good.");
            return;
        }
        with(|s| s.destroy_armed = None);
        for (a, here, _) in targets() {
            let ids: Vec<i64> = here.iter().map(|m| m.id).collect();
            with(|s| s.hidden.extend(ids.iter().copied()));
            send_job(&a, work::Job::Destroy { ids });
        }
        toast::say("Deleted for good.");
        after_away();
        return;
    }
    move_targets("trash", "Moved to the bin");
}

fn act_move(to: &str) {
    m().set_menu(ss(""));
    move_targets(&format!("/{to}"), &format!("Moved to {}", imap::shown_path(to, "/")));
}

/// When each snooze choice brings a conversation back, from now.
fn snooze_time(when: &str) -> Option<i64> {
    use chrono::{Datelike, Duration as D, Local, TimeZone, Timelike, Weekday};
    let now = Local::now();
    let at = |d: chrono::NaiveDate, h: u32| Local.from_local_datetime(&d.and_hms_opt(h, 0, 0).unwrap()).single().map(|x| x.timestamp()).unwrap_or(0);
    let today = now.date_naive();
    let next = |wd: Weekday| {
        let mut d = today + D::days(1);
        while d.weekday() != wd {
            d += D::days(1);
        }
        d
    };
    Some(match when {
        "later" => (now + D::hours(3)).with_minute(0).and_then(|x| x.with_second(0)).map(|x| x.timestamp()).unwrap_or(0),
        "evening" => {
            if now.hour() >= 17 { at(today + D::days(1), 18) } else { at(today, 18) }
        }
        "tomorrow" => at(today + D::days(1), 8),
        "weekend" => at(next(Weekday::Sat), 9),
        "week" => at(next(Weekday::Mon), 8),
        "off" => 0,
        _ => return None,
    })
}

/// The snooze menu, worded for the time it is: no "this evening" once it's
/// evening, no "later today" when later is tomorrow.
fn snooze_choices() {
    use chrono::{Datelike, Local, TimeZone, Timelike, Weekday};
    let now = Local::now();
    let clock = |t: i64| Local.timestamp_opt(t, 0).single().map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
    let day = |t: i64| Local.timestamp_opt(t, 0).single().map(|d| d.format("%a %H:%M").to_string()).unwrap_or_default();
    let c = |key: &str, label: &str, note: String| crate::Choice { key: ss(key), label: ss(label), note: ss(note), ..Default::default() };
    let mut v = Vec::new();
    if now.hour() < 20 {
        if let Some(t) = snooze_time("later") {
            v.push(c("later", "Later today", clock(t)));
        }
    }
    if now.hour() < 15 {
        v.push(c("evening", "This evening", "18:00".into()));
    } else {
        v.push(c("evening", "Tomorrow evening", "18:00".into()));
    }
    v.push(c("tomorrow", "Tomorrow morning", "08:00".into()));
    let weekend_now = matches!(now.weekday(), Weekday::Sat | Weekday::Sun) || (now.weekday() == Weekday::Fri && now.hour() >= 17);
    if let Some(t) = snooze_time("weekend") {
        v.push(c("weekend", if weekend_now { "Next weekend" } else { "At the weekend" }, day(t)));
    }
    if let Some(t) = snooze_time("week") {
        v.push(c("week", "Next week", day(t)));
    }
    let mm = m();
    mm.set_snooze_options(vm(v.clone()));
    v.push(c("off", "Not snoozed", String::new()));
    mm.set_snooze_options_off(vm(v));
}

fn act_snooze(when: &str) {
    m().set_menu(ss(""));
    let Some(until) = snooze_time(when) else { return };
    let t = targets();
    if t.is_empty() {
        return;
    }
    let keys: Vec<(String, String)> = with(|s| {
        if !s.picked.is_empty() {
            s.lines.iter().filter(|l| s.picked.contains(&l.key())).filter_map(|l| if let Line::Conv(a, t) = l { Some((a.clone(), t.clone())) } else { None }).collect()
        } else if let Some(Line::Conv(a, t)) = &s.open {
            vec![(a.clone(), t.clone())]
        } else if let Some(Line::Conv(a, t)) = s.lines.get(s.cursor.max(0) as usize) {
            vec![(a.clone(), t.clone())]
        } else {
            Vec::new()
        }
    });
    store::with(|db| {
        for (a, t) in &keys {
            if until == 0 {
                store::unsnooze(db, a, t);
            } else {
                store::snooze(db, a, t, until);
            }
        }
    });
    if until == 0 {
        toast::say("Not snoozed any more.");
    } else {
        let back = keys.clone();
        toast::offer(&format!("Snoozed until {}", ahead(until)), "Undo", move || {
            store::with(|db| {
                for (a, t) in &back {
                    store::unsnooze(db, a, t);
                }
            });
            with(|s| s.list_sig = 0);
            relist(false);
            boxes();
        });
    }
    after_away();
}

fn act_set_pile(pile: i64) {
    m().set_menu(ss(""));
    let Some(c) = open_conv() else { return };
    let Some(from) = c.here.first().map(|m| m.from.addr.clone()) else { return };
    store::with(|db| store::set_sender_pile(db, &from, pile));
    let name = match pile {
        parse::NEWS => "Newsletters",
        parse::NOTICES => "Notifications",
        _ => "People",
    };
    toast::say(&format!("Mail from {from} goes to {name} from now on."));
    with(|s| s.list_sig = 0);
    relist(false);
    letters();
}

fn outgoing_open() -> bool {
    matches!(with(|s| s.open.clone()), Some(Line::Out(_)) | Some(Line::Draft(_)))
}

fn act_unsubscribe() {
    let Some(c) = open_conv() else { return };
    let Some(msg) = c.all.iter().rev().find(|m| !m.unsub.is_empty() && !is_mine(&m.from.addr)).cloned() else { return };
    let ways: Vec<String> = msg.unsub.split_whitespace().map(str::to_string).collect();
    let https = ways.iter().find(|u| u.starts_with("https://")).cloned();
    let mailto = ways.iter().find(|u| u.starts_with("mailto:")).cloned();
    let who = msg.from.full();
    if let (Some(url), true) = (https.clone(), msg.unsub_post) {
        toast::say(&format!("Unsubscribing from {who}…"));
        crate::pool::bg(move || crate::web::post_one_click(&url), move |r: Result<u16, String>| match r {
            Ok(code) if (200..300).contains(&code) => toast::say(&format!("Unsubscribed from {who}. It can take a few days to stop.")),
            Ok(code) => toast::bad(&format!("The sender's site answered {code}. Try its own page from the mail.")),
            Err(e) => toast::bad(&e),
        });
        return;
    }
    if let Some(to) = mailto {
        // a mail to the list's address, as the header asks
        let Ok(u) = url::Url::parse(&to) else { return };
        let addr = u.path().to_string();
        let subject = u.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case("subject")).map(|(_, v)| v.to_string()).unwrap_or_else(|| "unsubscribe".into());
        let body = u.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case("body")).map(|(_, v)| v.to_string()).unwrap_or_else(|| "unsubscribe".into());
        let Some(a) = account(&msg.account) else { return };
        let mut d = compose::Draft::blank(&a);
        d.from = a.identities().into_iter().find(|i| msg.to.iter().any(|t| t.addr.eq_ignore_ascii_case(&i.address))).map(|i| i.address).unwrap_or(a.address.clone());
        d.to = vec![Person { name: String::new(), addr }];
        d.subject = subject;
        d.text = body;
        d.plain = true;
        d.sign = false;
        match writer::queue(&d, &a, 0) {
            Ok(_) => toast::say(&format!("Asked {who} to unsubscribe you (a mail went to their list).")),
            Err(e) => toast::bad(&e),
        }
        return;
    }
    if let Some(url) = https {
        actions::open_web(&url);
        toast::say("The sender's unsubscribe page is open in your browser.");
    }
}

fn reply(id: i64, how: &str) {
    let msg = if id >= 0 {
        store::with(|db| store::msg(db, id)).flatten()
    } else {
        open_conv().and_then(|c| c.all.iter().rev().find(|m| !m.flags.draft).cloned())
    };
    let Some(msg) = msg else { return };
    writer::reply_to(&msg, how);
}

fn edit_open_draft() {
    match with(|s| s.open.clone()) {
        Some(Line::Out(id)) => {
            // back to a draft: out of the outbox
            if let Some(o) = store::with(|db| store::out(db, id)).flatten() {
                store::with(|db| store::unqueue(db, id));
                close_open();
                writer::from_raw(&o.account, &o.raw, Some(o.draft.clone()));
                relist(true);
                boxes();
            }
        }
        Some(Line::Conv(..)) => {
            // a draft kept on the server
            let Some(c) = open_conv() else { return };
            let Some(d) = c.all.iter().rev().find(|m| m.flags.draft).cloned() else { return };
            let raw = store::with(|db| store::body(db, d.id)).flatten();
            match raw {
                Some(raw) => {
                    writer::from_raw(&d.account, &raw, None);
                    writer::replaces_server_draft(d.id);
                }
                None => toast::say("Its words aren't here yet. Try again in a moment."),
            }
        }
        _ => {}
    }
}

fn send_open_now() {
    if let Some(Line::Out(id)) = with(|s| s.open.clone()) {
        store::with(|db| store::set_out_time(db, id, fmt::now()));
        work::poke_outbox();
        toast::say("Sending now.");
        letters();
    }
}

fn empty_folder() {
    let key = with(|s| s.box_key.clone());
    if key != "trash" && key != "junk" {
        return;
    }
    let armed = with(|s| s.destroy_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(5)));
    if !armed {
        with(|s| s.destroy_armed = Some(std::time::Instant::now()));
        toast::say(&format!("Press again to delete everything in {} for good.", if key == "trash" { "the bin" } else { "spam" }));
        return;
    }
    with(|s| s.destroy_armed = None);
    let accounts = with(|s| scope_accounts(s));
    for a in accounts {
        if let Some(p) = role_path(&a.id, if key == "trash" { "trash" } else { "junk" }) {
            send_job(&a.id, work::Job::Empty { path: p });
        }
    }
    toast::say("Emptied.");
}

// ── links, files, the source ────────────────────────────────────────────────

fn link(l: &str) {
    if let Some(addr) = l.strip_prefix("mailto:") {
        let addr = addr.split('?').next().unwrap_or(addr);
        let addr = url::form_urlencoded::parse(format!("a={addr}").as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or_default();
        writer::new_mail(Some(compose::people_in(&addr)));
        return;
    }
    actions::open_web(l);
}

fn files_dir() -> std::path::PathBuf {
    let d = local::cache_dir().join("mail-files");
    let _ = std::fs::create_dir_all(&d);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    d
}

/// Files that run code when opened: saved, never opened from here.
fn runs_code(name: &str) -> bool {
    let low = name.trim_end_matches(|c: char| c == '.' || c.is_whitespace()).to_ascii_lowercase();
    [
        ".exe", ".bat", ".cmd", ".com", ".msi", ".scr", ".ps1", ".vbs", ".js", ".jse", ".wsf", ".hta", ".lnk", ".jar", ".sh", ".desktop", ".appimage", ".run", ".py", ".pl", ".reg", ".iso",
        ".dmg", ".app", ".deb", ".rpm", ".docm", ".xlsm", ".pptm", ".svg", ".html", ".htm", ".xhtml",
        ".command", ".scpt", ".pkg", ".url", ".website", ".webloc", ".shortcut", ".application", ".gadget", ".cpl", ".msc", ".msix", ".msp",
        ".vbe", ".ws", ".wsh", ".sct", ".psm1", ".psd1", ".bash", ".zsh", ".fish", ".svgz", ".mht", ".mhtml",
    ]
    .iter()
    .any(|e| low.ends_with(e))
}

#[test]
fn executable_mail_attachments_are_save_only() {
    for name in ["notes.Cmd. ", "invoice.pdf.url", "shortcut.desktop", "setup.command", "image.svgz"] {
        assert!(runs_code(&parse::safe_name(name)));
    }
    assert!(!runs_code(&parse::safe_name("résumé.pdf")));
}

fn file(id: i64, part: usize, save: bool) {
    let raw = store::with(|db| store::body(db, id)).flatten();
    let Some(raw) = raw else {
        toast::bad("The mail isn't here whole yet.");
        return;
    };
    let l = parse::letter(&raw);
    let Some(f) = l.files.iter().find(|f| f.part == part).cloned() else { return };
    let Some(bytes) = parse::part_bytes(&raw, part) else { return };
    if save || runs_code(&f.name) {
        if !save {
            toast::say("Files that can run things are saved, not opened from here.");
        }
        let name = f.name.clone();
        std::thread::spawn(move || {
            let dl = dirs_download();
            let picked = rfd::FileDialog::new().set_file_name(&name).set_directory(&dl).save_file();
            let res = match picked {
                Some(p) => std::fs::write(&p, &bytes).map(|_| Some(p)).map_err(|e| e.to_string()),
                None => Ok(None),
            };
            let _ = slint::invoke_from_event_loop(move || match res {
                Ok(Some(p)) => toast::say(&format!("Saved {}", p.display())),
                Ok(None) => {}
                Err(e) => toast::bad(&format!("Couldn't save it ({e}).")),
            });
        });
        return;
    }
    let dir = files_dir().join(format!("{id}-{part}"));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(&f.name);
    if account::write_private(&path, &bytes).is_err() {
        toast::bad("Couldn't put the file where it can be opened.");
        return;
    }
    if open::that_detached(&path).is_err() {
        toast::bad("Nothing on this computer opens that kind of file.");
    }
}

fn dirs_download() -> std::path::PathBuf {
    let home = local::home();
    let d = home.join("Downloads");
    if d.is_dir() { d } else { home }
}

fn show_source(id: i64) {
    let raw = store::with(|db| store::body(db, id)).flatten();
    let Some(raw) = raw else {
        toast::say("The mail isn't here whole yet.");
        return;
    };
    let text = String::from_utf8_lossy(&raw);
    // a very long one is cut: the words that matter are at the top
    let shown: String = text.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).take(200_000).collect();
    let mm = m();
    mm.set_source_title(ss("The mail as it came"));
    mm.set_source(ss(shown));
}

// ── pictures inside mail ────────────────────────────────────────────────────

/// Addresses the pictures module reads from here, not the web.
pub fn is_local_picture(url: &str) -> bool {
    url.starts_with("mail-part:") || url.starts_with("mail-file:")
}

/// The bytes of a picture in a mail (`mail-part:<row>:<part>`) or of one
/// you're putting in a mail (`mail-file:<path>`). Called off the interface
/// thread.
pub fn picture_bytes(url: &str) -> Option<Vec<u8>> {
    if let Some(rest) = url.strip_prefix("mail-part:") {
        let (id, part) = rest.split_once(':')?;
        let (id, part): (i64, usize) = (id.parse().ok()?, part.parse().ok()?);
        let db = store::open().ok()?;
        let raw = store::body(&db, id)?;
        return parse::part_bytes(&raw, part);
    }
    if let Some(path) = url.strip_prefix("mail-file:") {
        // only files you've put in the mail you're writing
        if !writer::is_attached(path) {
            return None;
        }
        let meta = std::fs::metadata(path).ok()?;
        if meta.len() > 40_000_000 {
            return None;
        }
        return std::fs::read(path).ok();
    }
    None
}

// ── notices ─────────────────────────────────────────────────────────────────

fn notify(account: &str, ids: &[i64]) {
    let p = prefs();
    if p.notify == "none" {
        boxes();
        return;
    }
    let msgs = store::with(|db| store::msgs(db, ids)).unwrap_or_default();
    let msgs: Vec<Msg> = msgs.into_iter().filter(|m| !m.flags.seen && (p.notify == "all" || m.pile == parse::PEOPLE)).collect();
    if msgs.is_empty() {
        return;
    }
    // looking at the mail already: the list says it
    if ui().global::<crate::Nav>().get_section() == "mail" {
        return;
    }
    let _ = account;
    let (title, body) = if !p.notify_words {
        ("New mail".to_string(), if msgs.len() == 1 { String::new() } else { format!("{} new mails", msgs.len()) })
    } else if msgs.len() == 1 {
        (msgs[0].from.full(), msgs[0].subject.clone())
    } else {
        let names: Vec<String> = msgs.iter().map(|m| m.from.short()).collect::<Vec<_>>();
        let mut uniq: Vec<String> = Vec::new();
        for n in names {
            if !uniq.contains(&n) {
                uniq.push(n);
            }
        }
        (format!("{} new mails", msgs.len()), uniq.join(", "))
    };
    send_notice(&title, &body);
}

#[cfg(not(windows))]
fn send_notice(title: &str, body: &str) {
    let one_line = |t: &str| t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>();
    let (title, body) = (one_line(title), one_line(body));
    std::thread::spawn(move || {
        let mut cmd = if cfg!(target_os = "macos") {
            // the words go in as arguments, never into the script
            let mut c = std::process::Command::new("osascript");
            c.args(["-e", "on run argv", "-e", "display notification (item 2 of argv) with title (item 1 of argv)", "-e", "end run", "--", &title, &body]);
            c
        } else {
            let mut c = std::process::Command::new("notify-send");
            c.args(["-a", "Tubcal", "-i", "mail-unread", "--", &title, &body]);
            c
        };
        let _ = cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    });
}

#[cfg(windows)]
fn send_notice(title: &str, body: &str) {
    toast::say(&if body.is_empty() { title.to_string() } else { format!("{title}: {body}") });
}

// ── keys ────────────────────────────────────────────────────────────────────

/// A list row's height and a day heading's, as the page draws them.
const ROW_H: f32 = 84.0;
const HEAD_H: f32 = 40.0;

fn move_cursor(by: i32) {
    let (n, cur) = with(|s| (s.lines.len() as i32, s.cursor));
    if n == 0 {
        return;
    }
    let to = if cur < 0 { if by > 0 { 0 } else { n - 1 } } else { (cur + by).clamp(0, n - 1) };
    with(|s| s.cursor = to);
    let mm = m();
    mm.set_cursor(to);
    show_cursor();
    // reading: the next conversation opens in its place
    if with(|s| s.open.is_some()) && to != cur {
        open_index(to as usize, true);
    }
}

/// Scrolls the list so the cursor's row shows.
fn show_cursor() {
    let mm = m();
    let rows = mm.get_rows();
    let cur = mm.get_cursor();
    if cur < 0 {
        return;
    }
    let mut y = 0.0;
    for i in 0..cur as usize {
        let Some(r) = rows.row_data(i) else { break };
        y += ROW_H + if r.day.is_empty() { 0.0 } else { HEAD_H };
    }
    if let Some(r) = rows.row_data(cur as usize) {
        if !r.day.is_empty() {
            y += HEAD_H;
        }
    }
    mm.set_cursor_y(y);
    mm.set_cursor_tick(mm.get_cursor_tick() + 1);
}

fn is_key(text: &str, k: slint::platform::Key) -> bool {
    let c: char = k.into();
    text.chars().eq(std::iter::once(c))
}

/// A key nothing in the composer took: Esc closes it (keeping the draft),
/// Ctrl+Enter sends; the rest go nowhere, so a stray key can't act on the
/// room behind it.
pub fn compose_key(text: &str, ctrl: bool) -> bool {
    use slint::platform::Key;
    let k = ui().global::<crate::Compose>();
    if is_key(text, Key::Escape) {
        k.invoke_close();
    } else if ctrl && (text == "\n" || text == "\r") {
        k.invoke_send();
    } else if ctrl {
        return false;
    }
    true
}

pub fn key(text: &str, _shift: bool) -> bool {
    use slint::platform::Key;
    let mm = m();
    if ui().global::<crate::Compose>().get_open() {
        return compose_key(text, false);
    }
    if !mm.get_source().is_empty() {
        if is_key(text, Key::Escape) || text == "q" {
            mm.set_source(ss(""));
            return true;
        }
        return false;
    }
    if !mm.get_menu().is_empty() && is_key(text, Key::Escape) {
        mm.set_menu(ss(""));
        return true;
    }
    let open = with(|s| s.open.is_some());
    let has_target = open || with(|s| !s.picked.is_empty() || s.cursor >= 0);
    match text {
        "j" => move_cursor(1),
        "k" => move_cursor(-1),
        t if is_key(t, Key::DownArrow) && !open => move_cursor(1),
        t if is_key(t, Key::UpArrow) && !open => move_cursor(-1),
        "\n" | "\r" | "o" => {
            let cur = with(|s| s.cursor);
            if cur < 0 {
                move_cursor(1);
            } else {
                open_index(cur as usize, true);
            }
        }
        t if is_key(t, Key::Escape) => {
            if open {
                close_open();
            } else if with(|s| !s.picked.is_empty()) {
                with(|s| s.picked.clear());
                with(|s| s.list_sig = 0);
                relist(false);
            } else if !with(|s| s.query.is_empty()) {
                mm.set_query(ss(""));
                mm.invoke_search(ss(""));
            } else {
                return false;
            }
        }
        "c" => writer::new_mail(None),
        "r" if open => reply(-1, "one"),
        "a" if open => reply(-1, "all"),
        "f" if open => reply(-1, "forward"),
        "e" if has_target => act_archive(),
        "#" if has_target => act_bin(),
        t if is_key(t, Key::Delete) && has_target => act_bin(),
        "!" if has_target => act_spam(),
        "s" if has_target => act_star(),
        "U" if has_target => act_unread(),
        "z" if has_target => {
            mm.set_menu(ss("snooze"));
            mm.set_menu_tick(mm.get_menu_tick() + 1);
        }
        "v" if has_target => {
            mm.set_menu(ss("move"));
            mm.set_menu_tick(mm.get_menu_tick() + 1);
        }
        "x" => {
            let cur = with(|s| s.cursor);
            if cur >= 0 {
                pick(cur as usize, false);
            }
        }
        "X" => {
            let cur = with(|s| s.cursor);
            if cur >= 0 {
                pick(cur as usize, true);
            }
        }
        "/" => mm.set_focus_search(mm.get_focus_search() + 1),
        "1" if mm.get_piled() => mm.invoke_pick_pile(ss("people")),
        "2" if mm.get_piled() => mm.invoke_pick_pile(ss("news")),
        "3" if mm.get_piled() => mm.invoke_pick_pile(ss("notices")),
        "R" => look_now(),
        " " if open => {
            mm.set_reader_by(560.0);
            mm.set_reader_nudge(mm.get_reader_nudge() + 1);
        }
        "d" if open => {
            mm.set_reader_by(420.0);
            mm.set_reader_nudge(mm.get_reader_nudge() + 1);
        }
        "u" if open => {
            mm.set_reader_by(-420.0);
            mm.set_reader_nudge(mm.get_reader_nudge() + 1);
        }
        t if is_key(t, Key::DownArrow) && open => {
            mm.set_reader_by(90.0);
            mm.set_reader_nudge(mm.get_reader_nudge() + 1);
        }
        t if is_key(t, Key::UpArrow) && open => {
            mm.set_reader_by(-90.0);
            mm.set_reader_nudge(mm.get_reader_nudge() + 1);
        }
        "+" | "=" => mm.invoke_set_text_size(mm.get_text_size() + 1),
        "-" => mm.invoke_set_text_size(mm.get_text_size() - 1),
        "G" => {
            // the last one, wherever the cursor is (or isn't yet)
            let (n, cur) = with(|s| (s.lines.len() as i32, s.cursor));
            if n > 0 {
                move_cursor(if cur < 0 { -1 } else { n });
            }
        }
        _ => return false,
    }
    true
}

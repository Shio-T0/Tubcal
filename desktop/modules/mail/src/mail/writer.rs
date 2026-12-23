//! The composer: who it's to (chips, with the people you write to
//! suggested), the subject, the words (Markdown, which the toolbar writes
//! for you, as at the AniList bio desk), files and pictures, and a preview of
//! the mail as it will arrive. Drafts are kept here as you write and on the
//! server when you close the composer. Sending waits the undo pause in the
//! outbox first (or until the time you chose).

use super::compose::{self, Draft};
use super::parse::{self, Person};
use super::{account::Account, m, prefs, ss, store, vm, work};
use crate::mdedit as edit;
use crate::blocks::{self, MailOpts};
use crate::{Choice, Compose, MailFile, Recipient, Suggestion, fmt, toast, ui};
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

fn c() -> Compose<'static> {
    ui().global::<Compose>()
}

#[derive(Default)]
struct History {
    snaps: Vec<edit::Sel>,
    at: usize,
    typed: Option<Instant>,
}

impl History {
    fn reset(&mut self, s: edit::Sel) {
        self.snaps = vec![s];
        self.at = 0;
        self.typed = None;
    }
    fn push(&mut self, s: edit::Sel) {
        self.snaps.truncate(self.at + 1);
        self.snaps.push(s);
        self.at = self.snaps.len() - 1;
        if self.snaps.len() > 300 {
            self.snaps.remove(0);
            self.at -= 1;
        }
    }
    fn typed(&mut self, s: edit::Sel) {
        let run = self.typed.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        if run && self.at > 0 && self.at + 1 == self.snaps.len() {
            self.snaps[self.at] = s;
        } else {
            self.push(s);
        }
        self.typed = Some(Instant::now());
    }
    fn step(&mut self, s: edit::Sel) {
        self.push(s);
        self.typed = None;
    }
    fn undo(&mut self) -> Option<edit::Sel> {
        self.typed = None;
        (self.at > 0).then(|| {
            self.at -= 1;
            self.snaps[self.at].clone()
        })
    }
    fn redo(&mut self) -> Option<edit::Sel> {
        self.typed = None;
        (self.at + 1 < self.snaps.len()).then(|| {
            self.at += 1;
            self.snaps[self.at].clone()
        })
    }
}

#[derive(Default)]
struct Desk {
    draft: Option<Draft>,
    history: History,
    sel: (usize, usize),
    /// A draft another client kept on the server, being edited here: it goes
    /// once this one is sent or kept.
    server_row: Option<i64>,
    kept_at: i64,
    dirty: bool,
}

thread_local! {
    static DESK: RefCell<Desk> = RefCell::new(Desk::default());
    static SAVE: slint::Timer = slint::Timer::default();
    static PREVIEW: slint::Timer = slint::Timer::default();
}

fn with<T>(f: impl FnOnce(&mut Desk) -> T) -> T {
    DESK.with(|d| f(&mut d.borrow_mut()))
}

fn attached() -> &'static Mutex<HashSet<String>> {
    static A: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    A.get_or_init(Default::default)
}

/// A file on this computer that's in the mail being written (the only
/// local files the pictures module may read for the preview).
pub fn is_attached(path: &str) -> bool {
    attached().lock().unwrap().contains(path)
}

fn note_attached(d: &Draft) {
    let mut a = attached().lock().unwrap();
    a.clear();
    for f in &d.files {
        if !f.path.is_empty() {
            a.insert(f.path.clone());
        }
    }
}

pub fn init() {
    let k = c();
    k.on_close(|| close(true));
    k.on_discard(discard);
    k.on_send(|| send(None));
    k.on_send_at(|w| send_at(&w));
    k.on_set_from(|key| set_from(&key));
    k.on_typed(|f, t| typed(&f, &t));
    k.on_take(|f, t| take(&f, &t));
    k.on_remove(|f, i| {
        edit_draft(|d| {
            let v = field(d, &f);
            if (i as usize) < v.len() {
                v.remove(i as usize);
            }
        });
        recipients();
    });
    k.on_pop(|f| {
        edit_draft(|d| {
            field(d, &f).pop();
        });
        recipients();
    });
    k.on_pick_suggestion(|i| pick_suggestion(i as usize));
    k.on_move_suggestion(|by| {
        let k = c();
        let n = k.get_suggestions().row_count() as i32;
        if n > 0 {
            k.set_suggest_at((k.get_suggest_at() + by).rem_euclid(n));
        }
    });
    k.on_edited(|t, a, cur| {
        let s = edit::Sel { text: t.to_string(), anchor: a as usize, cursor: cur as usize };
        with(|d| {
            d.history.typed(s.clone());
            d.sel = (s.anchor, s.cursor);
        });
        edit_draft(|d| d.text = s.text.clone());
        preview_soon();
    });
    k.on_act(|what, a, cur| act(&what, a as usize, cur as usize));
    k.on_undo(|| {
        if let Some(s) = with(|d| d.history.undo()) {
            put_sel(s);
        }
    });
    k.on_redo(|| {
        if let Some(s) = with(|d| d.history.redo()) {
            put_sel(s);
        }
    });
    k.on_open_tray(|t, a, cur| {
        let k = c();
        with(|d| d.sel = (a as usize, cur as usize));
        let text = k.get_text().to_string();
        let (lo, hi) = ((a as usize).min(cur as usize), (a as usize).max(cur as usize));
        let words = text.get(lo.min(text.len())..hi.min(text.len())).unwrap_or("").to_string();
        k.set_link_words(ss(words));
        k.set_tray(t);
    });
    k.on_link(|url, words| {
        let url = url.trim().to_string();
        if url.is_empty() {
            return;
        }
        let url = if url.contains('@') && !url.contains("://") && !url.starts_with("mailto:") {
            format!("mailto:{url}")
        } else if !url.contains("://") && !url.starts_with("mailto:") {
            format!("https://{url}")
        } else {
            url
        };
        let (a, cur) = with(|d| d.sel);
        let text = c().get_text().to_string();
        let s = edit::link(&text, a, cur, &url, &words);
        with(|d| d.history.step(s.clone()));
        put_sel(s);
        c().set_tray(ss(""));
    });
    k.on_attach(|| pick_files(false));
    k.on_picture(|| pick_files(true));
    k.on_remove_file(|i| {
        edit_draft(|d| {
            if (i as usize) < d.files.len() {
                let f = d.files.remove(i as usize);
                if !f.cid.is_empty() {
                    // its place in the words goes too
                    let needle = format!("(cid:{})", f.cid);
                    if let Some(at) = d.text.find(&needle) {
                        let start = d.text[..at].rfind("![").unwrap_or(at);
                        d.text.replace_range(start..at + needle.len(), "");
                    }
                }
            }
        });
        let t = with(|d| d.draft.as_ref().map(|x| x.text.clone()).unwrap_or_default());
        c().set_text(ss(&t));
        files();
        preview_soon();
    });
    k.on_set_plain(|on| {
        edit_draft(|d| d.plain = on);
        c().set_plain(on);
        preview_soon();
    });
    k.on_set_sign(|on| {
        edit_draft(|d| d.sign = on);
        c().set_sign(on);
        preview_soon();
    });
    k.on_set_view(|v| {
        c().set_view(v);
        preview_now();
    });
    k.on_drop_quote(|| {
        edit_draft(|d| d.quote = None);
        quote();
        preview_soon();
    });
    k.on_subject_edited(|s| edit_draft(|d| d.subject = s.to_string()));
    k.on_preview_link(|l| {
        if l.starts_with("http") {
            crate::actions::open_web(&l);
        }
    });
}

fn field<'a>(d: &'a mut Draft, f: &str) -> &'a mut Vec<Person> {
    match f {
        "cc" => &mut d.cc,
        "bcc" => &mut d.bcc,
        _ => &mut d.to,
    }
}

fn edit_draft(f: impl FnOnce(&mut Draft)) {
    with(|d| {
        if let Some(x) = d.draft.as_mut() {
            f(x);
            d.dirty = true;
        }
    });
    save_soon();
}

fn put_sel(s: edit::Sel) {
    edit_draft(|d| d.text = s.text.clone());
    with(|d| d.sel = (s.anchor, s.cursor));
    let k = c();
    k.set_text(ss(&s.text));
    k.set_anchor(s.anchor as i32);
    k.set_cursor(s.cursor as i32);
    k.set_tick(k.get_tick() + 1);
    preview_soon();
}

/// A numbered list: "1. " "2. " … on the lines chosen, or taken off.
fn numbered(text: &str, anchor: usize, cursor: usize) -> edit::Sel {
    let (s, e) = (anchor.min(cursor).min(text.len()), anchor.max(cursor).min(text.len()));
    let ls = text[..s].rfind('\n').map_or(0, |i| i + 1);
    let le = text[e..].find('\n').map_or(text.len(), |i| e + i);
    let block = &text[ls..le];
    let is_num = |l: &str| l.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let all = block.lines().filter(|l| !l.trim().is_empty()).all(is_num) && !block.trim().is_empty();
    let mut n = 0;
    let body: Vec<String> = block
        .split('\n')
        .map(|l| {
            if all {
                l.split_once(". ").map(|(_, r)| r.to_string()).unwrap_or_else(|| l.to_string())
            } else if l.trim().is_empty() && block.contains('\n') {
                l.to_string()
            } else {
                n += 1;
                format!("{n}. {l}")
            }
        })
        .collect();
    let body = body.join("\n");
    let out = format!("{}{body}{}", &text[..ls], &text[le..]);
    let end = ls + body.len();
    edit::Sel { text: out, anchor: if s == e { end } else { ls }, cursor: end }
}

fn act(what: &str, a: usize, cur: usize) {
    let text = c().get_text().to_string();
    let s = match what {
        "numbered" => numbered(&text, a, cur),
        w => edit::act(w, &text, a, cur),
    };
    with(|d| d.history.step(s.clone()));
    put_sel(s);
}

// ── opening ─────────────────────────────────────────────────────────────────

pub(super) fn default_account() -> Option<Account> {
    let accounts: Vec<Account> = super::accounts().into_iter().filter(|a| a.on).collect();
    let filter = m().get_account().to_string();
    accounts.iter().find(|a| a.id == filter).cloned().or_else(|| accounts.first().cloned())
}

pub(super) fn open(d: Draft) {
    if with(|x| x.draft.is_some()) {
        // the one being written is kept first
        close(false);
    }
    let sel = edit::Sel { text: d.text.clone(), anchor: 0, cursor: 0 };
    note_attached(&d);
    {
        use chrono::Timelike;
        c().set_afternoon(ss(if chrono::Local::now().hour() >= 13 { "Tomorrow afternoon" } else { "This afternoon" }));
    }
    with(|x| {
        x.history.reset(sel);
        x.sel = (0, 0);
        x.draft = Some(d.clone());
        x.server_row = None;
        x.kept_at = 0;
        x.dirty = false;
    });
    let k = c();
    k.set_kicker(ss(match d.kind.as_str() {
        "reply" => "REPLY",
        "all" => "REPLY TO ALL",
        "forward" => "FORWARD",
        _ => "NEW MAIL",
    }));
    froms();
    k.set_subject(ss(&d.subject));
    k.set_text(ss(&d.text));
    k.set_plain(d.plain);
    k.set_sign(d.sign);
    k.set_show_cc(!d.cc.is_empty() || !d.bcc.is_empty());
    k.set_status(ss(""));
    k.set_trouble(ss(""));
    k.set_tray(ss(""));
    k.set_view(ss("write"));
    k.set_suggestions(vm(Vec::new()));
    k.set_sending(false);
    k.set_quote_open(false);
    recipients();
    files();
    quote();
    sig();
    k.set_open(true);
    // the cursor: in To when it's to no one yet, else at the top of the words
    let field = if d.to.is_empty() && d.kind != "reply" && d.kind != "all" { "to" } else { "text" };
    k.set_focus_field(ss(field));
    k.set_anchor(0);
    k.set_cursor(0);
    k.set_focus_tick(k.get_focus_tick() + 1);
    preview_now();
}

pub fn new_mail(to: Option<Vec<Person>>) {
    let Some(a) = default_account() else {
        toast::say("Add a mail account first: Settings → Mail.");
        crate::nav::go("settings:mail");
        return;
    };
    let mut d = Draft::blank(&a);
    d.plain = prefs().plain_default;
    if let Some(to) = to {
        d.to = to.into_iter().filter(|p| !p.addr.trim().is_empty()).collect();
    }
    open(d);
}

pub fn reply_to(msg: &store::Msg, how: &str) {
    let Some(a) = super::account(&msg.account) else { return };
    let raw = store::with(|db| store::body(db, msg.id)).flatten();
    let p = prefs();
    let mut d = match how {
        "forward" => compose::forward(&a, msg, raw.as_deref()),
        "all" => compose::reply(&a, msg, raw.as_deref(), true),
        _ => compose::reply(&a, msg, raw.as_deref(), false),
    };
    if !p.quote && how != "forward" {
        d.quote = None;
    }
    d.plain = p.plain_default;
    if raw.is_none() && how == "forward" {
        toast::say("Its words aren't here yet, so the forward carries only its headers.");
    }
    open(d);
}

pub fn open_draft(id: &str) {
    let got = store::with(|db| store::draft(db, id)).flatten();
    let Some((_, json, uid)) = got else { return };
    let Ok(d) = serde_json::from_str::<Draft>(&json) else { return };
    open(d);
    let _ = uid;
}

/// A mail (from the outbox, or a draft another client kept) back in the
/// composer. `json` is the draft it was made from, when it was made here.
pub fn from_raw(account: &str, raw: &[u8], json: Option<String>) {
    if let Some(d) = json.as_deref().and_then(|j| serde_json::from_str::<Draft>(j).ok()) {
        open(d);
        return;
    }
    let Some(a) = super::account(account) else { return };
    let l = parse::letter(raw);
    let mut d = Draft::blank(&a);
    d.to = l.head.to.clone();
    d.cc = l.head.cc.clone();
    d.subject = l.head.subject.clone();
    d.in_reply = l.head.in_reply.clone();
    d.refs = l.head.refs.clone();
    if a.identities().iter().any(|i| i.address.eq_ignore_ascii_case(&l.head.from.addr)) {
        d.from = l.head.from.addr.clone();
    }
    d.text = l.text.clone().unwrap_or_else(|| l.html.as_deref().map(parse::html_text).unwrap_or_default()).replace("\r\n", "\n").trim_end().to_string();
    d.sign = false;
    // its files come along, from the mail as it is here
    open(d);
}

pub fn replaces_server_draft(row: i64) {
    with(|d| d.server_row = Some(row));
}

// ── showing ─────────────────────────────────────────────────────────────────

fn froms() {
    let accounts: Vec<Account> = super::accounts().into_iter().filter(|a| a.on).collect();
    let (acc, from) = with(|d| d.draft.as_ref().map(|x| (x.account.clone(), x.from.clone())).unwrap_or_default());
    let mut list = Vec::new();
    for a in &accounts {
        for i in a.identities() {
            let key = format!("{}\u{1f}{}", a.id, i.address);
            let name = if i.name.is_empty() { a.name.clone() } else { i.name.clone() };
            let label = if name.is_empty() { i.address.clone() } else { format!("{name} <{}>", i.address) };
            list.push(Choice { key: ss(&key), label: ss(label), note: ss(if accounts.len() > 1 { a.kind.name() } else { "" }), ..Default::default() });
        }
    }
    let k = c();
    let key = format!("{acc}\u{1f}{from}");
    let label = list.iter().find(|x| x.key == key.as_str()).map(|x| x.label.to_string()).unwrap_or_else(|| from.clone());
    k.set_froms(vm(list));
    k.set_from(ss(&key));
    k.set_from_label(ss(label));
}

fn set_from(key: &str) {
    let Some((a, addr)) = key.split_once('\u{1f}') else { return };
    edit_draft(|d| {
        d.account = a.to_string();
        d.from = addr.to_string();
    });
    froms();
    sig();
    preview_soon();
}

fn sig() {
    let (acc, _) = with(|d| d.draft.as_ref().map(|x| (x.account.clone(), x.sign)).unwrap_or_default());
    let has = super::account(&acc).is_some_and(|a| !a.signature.trim().is_empty());
    c().set_has_signature(has);
}

fn recipients() {
    let (to, cc, bcc) = with(|d| d.draft.as_ref().map(|x| (x.to.clone(), x.cc.clone(), x.bcc.clone())).unwrap_or_default());
    let row = |p: &Person| Recipient { name: ss(if p.name.is_empty() { p.addr.clone() } else { p.name.clone() }), addr: ss(&p.addr), ok: super::account::plausible(&p.addr) };
    let k = c();
    k.set_to(vm(to.iter().map(row).collect()));
    k.set_cc(vm(cc.iter().map(row).collect()));
    k.set_bcc(vm(bcc.iter().map(row).collect()));
}

fn files() {
    let list = with(|d| d.draft.as_ref().map(|x| x.files.clone()).unwrap_or_default());
    let total: u64 = list.iter().map(|f| f.size).sum();
    let rows: Vec<MailFile> = list
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let pic = if f.mime.starts_with("image/") && !f.path.is_empty() && !f.mime.contains("svg") { format!("mail-file:{}", f.path) } else if f.mime.starts_with("image/") && f.row > 0 { format!("mail-part:{}:{}", f.row, f.part) } else { String::new() };
            MailFile {
                id: i as i32,
                part: if f.cid.is_empty() { 0 } else { 1 },
                name: ss(&f.name),
                size: ss(super::size_words(f.size)),
                kind: ss(if !f.cid.is_empty() { "In the words" } else if f.mime.starts_with("image/") { "Picture" } else { "File" }),
                picture: if pic.is_empty() { Default::default() } else { crate::images::get(&pic, crate::images::Size::Thumb) },
                picture_url: ss(&pic),
            }
        })
        .collect();
    let k = c();
    let pics: Vec<String> = rows.iter().map(|r| r.picture_url.to_string()).filter(|u| !u.is_empty()).collect();
    k.set_files(vm(rows));
    for u in pics {
        if crate::images::cached(&u).is_none() {
            crate::images::when(&u, crate::images::Size::Thumb, |_| files());
        }
    }
    k.set_size_note(ss(if list.is_empty() {
        String::new()
    } else if total > 20_000_000 {
        format!("{} in all: most mail servers turn away mail over 25 MB.", super::size_words(total))
    } else {
        format!("{} in all", super::size_words(total))
    }));
}

fn quote() {
    let q = with(|d| d.draft.as_ref().and_then(|x| x.quote.clone()));
    let k = c();
    match q {
        Some(q) => {
            k.set_quoted(true);
            k.set_quote_forward(q.forward);
            k.set_quote_intro(ss(quote_line(&q)));
            k.set_quote_text(ss(q.text.chars().take(4000).collect::<String>()));
        }
        None => {
            k.set_quoted(false);
            k.set_quote_forward(false);
            k.set_quote_intro(ss(""));
            k.set_quote_text(ss(""));
        }
    }
}

/// The line the folded mail shows: a reply's "On …, Anna wrote:"; for a
/// forward, who it's from and when, out of its header.
fn quote_line(q: &compose::Quoted) -> String {
    if !q.forward {
        return q.intro.lines().next().unwrap_or("").to_string();
    }
    let field = |name: &str| q.intro.lines().find_map(|l| l.strip_prefix(name)).map(str::trim).filter(|v| !v.is_empty());
    match (field("From:"), field("Date:")) {
        (Some(f), Some(d)) => format!("From {f} · {d}"),
        (Some(f), None) => format!("From {f}"),
        _ => q.intro.lines().find(|l| !l.trim().is_empty() && !l.starts_with("----")).unwrap_or("").to_string(),
    }
}

fn preview_soon() {
    if c().get_view() == "write" {
        return;
    }
    PREVIEW.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(260), preview_now));
}

fn preview_now() {
    let Some(d) = with(|x| x.draft.clone()) else { return };
    if c().get_view() == "write" {
        return;
    }
    let sig = super::account(&d.account).map(|a| a.signature).unwrap_or_default();
    let mut cids = HashMap::new();
    for f in &d.files {
        if !f.cid.is_empty() {
            let u = if !f.path.is_empty() { format!("mail-file:{}", f.path) } else { format!("mail-part:{}:{}", f.row, f.part) };
            cids.insert(f.cid.clone(), u);
        }
    }
    let blocks = if d.plain {
        let w = parse::plain_words(&compose::plain_document(&d, &sig), false);
        let mut b = w.blocks;
        if !w.signature.is_empty() {
            b.push(blocks::Block::Text { md: blocks::esc(&format!("-- \n{}", w.signature)), plain: w.signature.clone() });
        }
        b.extend(w.earlier);
        b
    } else {
        let (mut b, earlier) = blocks::from_mail(&compose::html_document(&d, &sig), MailOpts { cids });
        b.extend(earlier);
        b
    };
    let mut rows = Vec::new();
    let mut want = Vec::new();
    for b in &blocks {
        let mut r = crate::blocks::block_row(b);
        if let blocks::Block::Picture { url, .. } = b {
            want.push(url.clone());
            r.picture = crate::images::get(url, crate::images::Size::Large);
        }
        rows.push(r);
    }
    c().set_preview(vm(rows));
    for u in want {
        if crate::images::cached(&u).is_none() {
            crate::images::when(&u, crate::images::Size::Large, |_| preview_soon());
        }
    }
}

// ── recipients ──────────────────────────────────────────────────────────────

fn typed(f: &str, t: &str) {
    let k = c();
    let t = t.trim();
    if t.len() < 1 {
        k.set_suggestions(vm(Vec::new()));
        return;
    }
    let chosen: HashSet<String> = with(|d| d.draft.as_ref().map(|x| x.everyone().into_iter().map(|a| a.to_ascii_lowercase()).collect()).unwrap_or_default());
    let found = store::with(|db| store::find_people(db, t, 8)).unwrap_or_default();
    let rows: Vec<Suggestion> = found
        .into_iter()
        .filter(|p| !chosen.contains(&p.addr))
        .take(6)
        .map(|p| Suggestion {
            name: ss(if p.name.is_empty() { p.addr.split('@').next().unwrap_or("").to_string() } else { p.name.clone() }),
            addr: ss(&p.addr),
            note: ss(if p.sent > 3 { "you write to them often" } else if p.sent > 0 { "you've written to them" } else { "" }),
        })
        .collect();
    let n = rows.len();
    k.set_suggestions(vm(rows));
    k.set_suggest_field(ss(f));
    k.set_suggest_at(if n > 0 { 0 } else { -1 });
}

/// What's typed becomes chips. True when it took something (the field
/// empties).
fn take(f: &str, t: &str) -> bool {
    let people = compose::people_in(t);
    if people.is_empty() {
        return false;
    }
    edit_draft(|d| {
        let v = field(d, f);
        for p in people {
            if !v.iter().any(|x| x.addr.eq_ignore_ascii_case(&p.addr)) {
                v.push(p);
            }
        }
    });
    c().set_suggestions(vm(Vec::new()));
    recipients();
    true
}

fn pick_suggestion(i: usize) {
    let k = c();
    let Some(s) = k.get_suggestions().row_data(i) else { return };
    let f = k.get_suggest_field().to_string();
    let name = if s.name.contains('@') { String::new() } else { s.name.to_string() };
    edit_draft(|d| {
        let v = field(d, &f);
        if !v.iter().any(|x| x.addr.eq_ignore_ascii_case(&s.addr)) {
            v.push(Person { name, addr: s.addr.to_string() });
        }
    });
    k.set_suggestions(vm(Vec::new()));
    recipients();
}

// ── files ───────────────────────────────────────────────────────────────────

fn pick_files(pictures: bool) {
    std::thread::spawn(move || {
        let mut dlg = rfd::FileDialog::new().set_title(if pictures { "A picture to put in the mail" } else { "Files to attach" });
        if pictures {
            dlg = dlg.add_filter("Pictures", &["png", "jpg", "jpeg", "gif", "webp"]);
        }
        let got: Vec<std::path::PathBuf> = if pictures { dlg.pick_file().into_iter().collect() } else { dlg.pick_files().unwrap_or_default() };
        let _ = slint::invoke_from_event_loop(move || {
            for p in got {
                match compose::attach_file(&p) {
                    Ok(mut a) => {
                        if pictures {
                            a.cid = format!("{}@tubcal", compose::new_id());
                            let alt = a.name.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(a.name.clone());
                            let (an, cur) = with(|d| d.sel);
                            let text = c().get_text().to_string();
                            let at = an.max(cur).min(text.len());
                            let mut at = at;
                            while !text.is_char_boundary(at) {
                                at -= 1;
                            }
                            let lead = if at == 0 || text[..at].ends_with('\n') { "" } else { "\n\n" };
                            let ins = format!("{lead}![{alt}](cid:{})\n\n", a.cid);
                            let out = format!("{}{ins}{}", &text[..at], &text[at..]);
                            let s = edit::Sel { cursor: at + ins.len(), anchor: at + ins.len(), text: out };
                            with(|d| d.history.step(s.clone()));
                            put_sel(s);
                        }
                        edit_draft(|d| d.files.push(a));
                    }
                    Err(e) => toast::bad(&e),
                }
            }
            if let Some(d) = with(|x| x.draft.clone()) {
                note_attached(&d);
            }
            files();
            preview_soon();
        });
    });
}

// ── keeping ─────────────────────────────────────────────────────────────────

fn save_soon() {
    SAVE.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(1500), save_local));
}

fn save_local() {
    let Some(d) = with(|x| x.dirty.then(|| x.draft.clone()).flatten()) else { return };
    if d.is_empty() {
        return;
    }
    let json = serde_json::to_string(&d).unwrap_or_default();
    store::with(|db| store::put_draft(db, &d.id, &d.account, &json));
    with(|x| {
        x.dirty = false;
        x.kept_at = fmt::now();
    });
    c().set_status(ss(format!("Draft kept {}", fmt::clock_at(fmt::now()))));
}

/// Closes the composer; the draft stays (here, and on the server) unless
/// it's empty.
fn close(say: bool) {
    let Some(d) = with(|x| x.draft.take()) else {
        c().set_open(false);
        return;
    };
    let server_row = with(|x| x.server_row.take());
    c().set_open(false);
    attached().lock().unwrap().clear();
    if !d.worth_keeping() {
        // nothing of yours in it: gone, with any copy kept before
        drop_copies(&d, server_row);
        super::relist(false);
        return;
    }
    let json = serde_json::to_string(&d).unwrap_or_default();
    store::with(|db| store::put_draft(db, &d.id, &d.account, &json));
    // a copy on the server, in place of the last one
    if prefs().drafts_on_server {
        if let Some(a) = super::account(&d.account) {
            let got = store::with(|db| {
                let path = store::folder_by_role(db, &a.id, "drafts").map(|f| f.path)?;
                let old = store::draft(db, &d.id).map(|x| x.2).filter(|u| *u > 0).map(|u| u as u32);
                let raw = compose::build(&d, &a, db, true).ok()?.raw;
                Some((path, raw, old))
            })
            .flatten();
            if let Some((path, raw, old)) = got {
                with_hands(&a.id, work::Job::Append { path, raw, draft: Some(d.id.clone()), replace: old });
            }
            if let Some(row) = server_row {
                with_hands(&a.id, work::Job::Destroy { ids: vec![row] });
            }
        }
    }
    if say {
        toast::say("Kept in Drafts.");
    }
    super::relist(false);
}

fn with_hands(account: &str, job: work::Job) {
    super::send_job(account, job);
}

/// The draft's copies go: this computer's, and the server's (the one this
/// draft wrote, and the server draft it was opened from).
fn drop_copies(d: &Draft, server_row: Option<i64>) {
    let old_uid = store::with(|db| store::draft(db, &d.id).map(|x| x.2)).flatten().unwrap_or(0);
    store::with(|db| store::drop_draft(db, &d.id));
    let Some(a) = super::account(&d.account) else { return };
    let mut rows: Vec<i64> = store::with(|db| {
        let mut v = Vec::new();
        if old_uid > 0 {
            if let Some(f) = store::folder_by_role(db, &a.id, "drafts") {
                if let Some((id, _)) = store::known(db, &a.id, &f.path).get(&(old_uid as u32)) {
                    v.push(*id);
                }
            }
        }
        v
    })
    .unwrap_or_default();
    rows.extend(server_row);
    if !rows.is_empty() {
        with_hands(&a.id, work::Job::Destroy { ids: rows });
    }
}

fn discard() {
    let Some(d) = with(|x| x.draft.take()) else { return };
    let server_row = with(|x| x.server_row.take());
    c().set_open(false);
    attached().lock().unwrap().clear();
    drop_copies(&d, server_row);
    super::relist(false);
    let back = d.clone();
    toast::offer("Draft thrown away.", "Undo", move || {
        let mut b = back;
        b.id = compose::new_id();
        open(b);
    });
}

// ── sending ─────────────────────────────────────────────────────────────────

/// Puts a mail in the outbox, to go in `delay` seconds. Returns its place.
pub fn queue(d: &Draft, a: &Account, delay: i64) -> Result<i64, String> {
    let built = store::with(|db| compose::build(d, a, db, false)).ok_or("The mail kept on this computer can't be opened.")??;
    let json = serde_json::to_string(d).unwrap_or_default();
    let reply = if d.answers > 0 { format!("{}\u{1f}{}", d.account, d.answers) } else { String::new() };
    let id = store::with(|db| store::queue(db, &a.id, fmt::now() + delay, &built.raw, &built.from, &built.rcpt, d.subject.trim(), &d.to_line(), &json, &reply)).unwrap_or(0);
    // the people it went to are the people you write to
    store::with(|db| {
        let me = Person { name: a.name.clone(), addr: built.from.clone() };
        let mut all = d.to.clone();
        all.extend(d.cc.iter().cloned());
        all.extend(d.bcc.iter().cloned());
        store::note_people(db, &me, &all, true, fmt::now());
    });
    work::poke_outbox();
    Ok(id)
}

fn checked() -> Option<(Draft, Account)> {
    let d = with(|x| x.draft.clone())?;
    let k = c();
    let Some(a) = super::account(&d.account) else {
        k.set_trouble(ss("The account this was to go from is gone. Pick another in From."));
        return None;
    };
    if d.everyone().is_empty() {
        k.set_trouble(ss("Who is it to? Add an address."));
        k.set_focus_field(ss("to"));
        k.set_focus_tick(k.get_focus_tick() + 1);
        return None;
    }
    if let Some(bad) = d.everyone().into_iter().find(|r| !super::account::plausible(r)) {
        k.set_trouble(ss(format!("\"{bad}\" doesn't look like an address.")));
        return None;
    }
    // a mail that says "attached" with nothing attached
    let low = d.text.to_lowercase();
    let mentions = ["attached", "attachment", "i've attached", "see the file", "enclosed"].iter().any(|w| low.contains(w));
    if mentions && d.files.iter().all(|f| !f.cid.is_empty()) && k.get_trouble() != ATTACH_WARNING {
        k.set_trouble(ss(ATTACH_WARNING));
        return None;
    }
    Some((d, a))
}

const ATTACH_WARNING: &str = "It mentions an attachment, but there's none. Send again to send it as it is.";

fn send(at: Option<i64>) {
    let Some((d, a)) = checked() else { return };
    let delay = match at {
        Some(t) => (t - fmt::now()).max(0),
        None => prefs().undo_send,
    };
    let k = c();
    k.set_sending(true);
    match queue(&d, &a, delay) {
        Ok(out) => {
            // its draft is done with, here and on the server
            let server_row = with(|x| x.server_row.take());
            let old_uid = store::with(|db| store::draft(db, &d.id).map(|x| x.2)).flatten().unwrap_or(0);
            store::with(|db| store::drop_draft(db, &d.id));
            let mut rows: Vec<i64> = server_row.into_iter().collect();
            if old_uid > 0 {
                if let Some(id) = store::with(|db| store::folder_by_role(db, &a.id, "drafts").and_then(|f| store::known(db, &a.id, &f.path).get(&(old_uid as u32)).map(|x| x.0))).flatten() {
                    rows.push(id);
                }
            }
            if !rows.is_empty() {
                with_hands(&a.id, work::Job::Destroy { ids: rows });
            }
            with(|x| x.draft = None);
            attached().lock().unwrap().clear();
            k.set_open(false);
            k.set_sending(false);
            k.set_trouble(ss(""));
            let words = match at {
                Some(t) => format!("It goes {}.", super::ahead(t)),
                None if delay > 0 => format!("Sending in {delay} s."),
                None => "Sending.".into(),
            };
            let back = d.clone();
            toast::offer(&words, "Undo", move || {
                let taken = store::with(|db| {
                    let o = store::out(db, out)?;
                    if o.state == "sending" {
                        return None;
                    }
                    store::unqueue(db, out);
                    Some(())
                })
                .flatten();
                if taken.is_some() {
                    open(back);
                    toast::say("Not sent. It's back in the composer.");
                } else {
                    toast::bad("Too late: it's gone.");
                }
                super::relist(false);
            });
            // the outbox shows in the sidebar
            super::boxes();
            super::relist(false);
        }
        Err(e) => {
            k.set_sending(false);
            k.set_trouble(ss(e));
        }
    }
}

fn send_at(when: &str) {
    use chrono::{Datelike, Duration as D, Local, TimeZone, Weekday};
    c().set_tray(ss(""));
    let now = Local::now();
    let today = now.date_naive();
    let at = |d: chrono::NaiveDate, h: u32| Local.from_local_datetime(&d.and_hms_opt(h, 0, 0).unwrap()).single().map(|x| x.timestamp()).unwrap_or(0);
    let t = match when {
        "tomorrow" => at(today + D::days(1), 8),
        "afternoon" => {
            let d = if now.time() >= chrono::NaiveTime::from_hms_opt(13, 0, 0).unwrap() { today + D::days(1) } else { today };
            at(d, 13)
        }
        "monday" => {
            let mut d = today + D::days(1);
            while d.weekday() != Weekday::Mon {
                d += D::days(1);
            }
            at(d, 8)
        }
        n => n.parse::<i64>().unwrap_or(0),
    };
    if t <= fmt::now() {
        return;
    }
    send(Some(t));
}

#[cfg(test)]
mod tests {
    use super::quote_line;
    use crate::mail::compose::Quoted;

    #[test]
    fn the_folded_line_says_who_and_when() {
        let reply = Quoted { intro: "On Monday, 14 December, Anna wrote:".into(), text: String::new(), forward: false };
        assert_eq!(quote_line(&reply), "On Monday, 14 December, Anna wrote:");
        let fwd = Quoted {
            intro: "---------- Forwarded message ----------\nFrom: Ken <ken@example.com>\nDate: Thursday, 17 December 2026 at 13:40\nSubject: Photos\nTo: me".into(),
            text: String::new(),
            forward: true,
        };
        assert_eq!(quote_line(&fwd), "From Ken <ken@example.com> · Thursday, 17 December 2026 at 13:40");
        let bare = Quoted { intro: "---------- Forwarded message ----------\nSubject: Photos".into(), text: String::new(), forward: true };
        assert_eq!(quote_line(&bare), "Subject: Photos");
    }
}

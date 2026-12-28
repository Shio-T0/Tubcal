//! The open conversation: its lines, where you are in them, and what's done to one.

use crate::bridge::{self, Answer, s};
use crate::chat::gather::{self, Page, Plan, file_of, fits, naming, said_short, same_address, words_of};
use crate::chat::{crest as drawn, text};
use crate::matrix::engine::{self, Line_};
use crate::matrix::find::{self, May, Person};
use crate::matrix::rooms::Card;
use crate::matrix::send::{self, Draft};
use crate::matrix::talk::{self as said, Body, Line, Message};
use crate::matrix::{media, verify};
use crate::room::{self, card};
use crate::show::{self, Where};
use crate::{fmt, here, wait};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::os::fd::FromRawFd;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Lines on the page to begin with, and how many more as you go up.
const PAGE: usize = 110;
const MORE: usize = 70;

type Lines = Vec<(String, Arc<Line>)>;

struct Open {
    key: String,
    account: String,
    room: String,
    /// The conversation on the other side; 0 until it's open.
    id: u64,
    lines: Lines,
    more: bool,
    asking: bool,
    loading: bool,
    shown: usize,
    open_words: HashSet<String>,
    lit: Option<String>,
    busy: HashSet<String>,
    may: May,
    sure: &'static str,
    held: bool,
    read_at: Option<String>,
    people: Vec<Person>,
    typing: String,
    drawn: HashMap<String, (Plan, Value)>,
    drawn_for: Option<Where>,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
/// Lines that came before `open` had said which conversation they're of.
static EARLY: Mutex<Option<(u64, Lines, bool, bool)>> = Mutex::new(None);
/// When it was last said that you're writing.
static TOLD: Mutex<Option<Instant>> = Mutex::new(None);

fn o() -> MutexGuard<'static, Option<Open>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<T>(f: impl FnOnce(&mut Open) -> T) -> Option<T> {
    o().as_mut().map(f)
}

pub fn key() -> Option<String> {
    with(|o| o.key.clone())
}

pub fn is(id: u64) -> bool {
    with(|o| o.id == id).unwrap_or(false)
}

fn id() -> Result<u64, String> {
    with(|o| o.id).filter(|i| *i != 0).ok_or_else(|| "That conversation isn’t open yet. Try again in a moment.".into())
}

fn told(what: &str) {
    bridge::tell(json!({ "what": what }));
}

fn columned(c: &Card) -> bool {
    match room::chosen().look.as_str() {
        "slips" => false,
        "column" => true,
        _ => !(c.direct && c.members <= 2),
    }
}

pub fn relook() {
    if o().is_some() {
        told("lines");
        told("list");
    }
}

/// Its card changed, or somebody's identity did.
pub fn card_came() {
    if o().is_some() {
        engine::go(sure());
        told("head");
    }
}

// ── opening it ───────────────────────────────────────────────────────────────

/// Opens it. Says what's in the way: the account is still coming up ("wait"), or it's
/// an invitation, which only has a card.
pub fn open(k: &str) -> Answer {
    let (account, room) = gather::split(k).ok_or("That isn’t a conversation.")?;
    let fresh = with(|o| o.key == k).unwrap_or(false);
    if !fresh {
        *o() = Some(Open {
            key: k.into(),
            account: account.clone(),
            room: room.clone(),
            id: 0,
            lines: vec![],
            more: false,
            asking: false,
            loading: true,
            shown: PAGE,
            open_words: HashSet::new(),
            lit: None,
            busy: HashSet::new(),
            may: May { write: true, ..Default::default() },
            sure: "",
            held: false,
            read_at: None,
            people: vec![],
            typing: String::new(),
            drawn: HashMap::new(),
            drawn_for: None,
        });
    }
    if with(|o| o.id != 0).unwrap_or(false) {
        return Ok(json!({ "state": "open" }));
    }
    let Some(c) = card(k).filter(|_| engine::live(&account).is_some()) else { return Ok(json!({ "state": "wait" })) };
    if c.invite.is_some() {
        return Ok(json!({ "state": "asked" }));
    }
    let id = wait(said::open(account.clone(), room.clone()))?;
    if !with(|o| o.key == k && { o.id = id; true }).unwrap_or(false) {
        // you've gone on already
        said::close_one(id);
        return Ok(json!({ "state": "left" }));
    }
    let early = EARLY.lock().ok().and_then(|mut e| e.take()).filter(|e| e.0 == id);
    if let Some((id, lines, more, loading)) = early {
        came(id, lines, more, loading);
    }
    let of = k.to_string();
    engine::go(async move {
        let may = find::may(account.clone(), room.clone()).await;
        with(|o| (o.key == of).then(|| o.may = may));
        told("head");
        sure().await;
        if let Ok(l) = find::members(account, room).await {
            with(|o| (o.key == of).then(|| o.people = l));
        }
    });
    Ok(json!({ "state": "open" }))
}

pub fn close(k: &str) -> Answer {
    let gone = {
        let mut g = o();
        if g.as_ref().is_some_and(|o| o.key == k) { g.take() } else { None }
    };
    if let Some(o) = gone
        && o.id != 0
    {
        // the timeline's own end wants the runtime around it
        wait(async { said::close_one(o.id) });
    }
    Ok(Value::Null)
}

/// Whether the other one is who they were when you checked, and whether what you
/// write has to wait for that.
async fn sure() {
    let Some((k, account, room)) = with(|o| (o.key.clone(), o.account.clone(), o.room.clone())) else { return };
    let Some(l) = engine::live(&account) else { return };
    // a group vouches for nobody
    let other = card(&k).filter(|c| c.direct).and_then(|c| c.other);
    let s = match other.and_then(|o| matrix_sdk::ruma::UserId::parse(&o).ok()) {
        Some(u) => verify::sure_of(&l, &u).await,
        None => "",
    };
    let held = match l.room(&room) {
        Ok(r) => verify::held(&l, &r).await || (s == "changed" && r.encryption_state().is_encrypted() && engine::rules().strict),
        Err(_) => false,
    };
    if with(|o| o.key == k && (o.sure, o.held) != (s, held) && { (o.sure, o.held) = (s, held); true }).unwrap_or(false) {
        told("head");
    }
}

/// What stands over the lines, and what you should know before you write.
pub fn head(c: &Card) -> Value {
    let k = gather::key(&c.account, &c.id);
    let (may, sure, held, typing) = with(|o| (o.key == k).then(|| (o.may, o.sure, o.held, o.typing.clone()))).flatten().unwrap_or((May { write: true, ..Default::default() }, "", false, String::new()));
    let two = c.direct || c.invite.is_some();
    let many = fmt::plural_of(c.joined as usize, "person", "people");
    let under = match (c.encrypted, two) {
        (true, true) => "Encrypted".to_string(),
        (false, true) => "Not encrypted".into(),
        (true, false) => format!("Encrypted · {many}"),
        (false, false) => format!("Not encrypted · {many}"),
    };
    let (closed, closed_act) = if c.moved.is_some() {
        ("This room has moved to a new one.", "Go there")
    } else if !may.write {
        ("Only some people can write in this room.", "")
    } else {
        ("", "")
    };
    let live = engine::live(&c.account);
    let waits = live.as_ref().and_then(|l| l.verified.lock().ok().map(|v| *v == "no")).unwrap_or(false);
    let (warning, act) = if c.direct && sure == "changed" {
        (format!("{} isn’t confirmed any more: their identity is new since you checked, or yours is.", c.name), "look")
    } else if waits && c.encrypted && engine::rules().strict {
        ("Confirm this phone before you write here: messages from devices nobody has confirmed aren’t sent.".to_string(), "confirm")
    } else {
        (String::new(), "")
    };
    let (lock, lock_note) = gather::lock_words(c.encrypted, c.public);
    let line = match live.map(|l| l.line()) {
        Some(Line_::Offline) => "No connection. It keeps trying.",
        Some(Line_::SignedOut) => "Signed out by the server",
        _ => "",
    };
    json!({
        "key": k, "account": c.account, "id": c.id, "name": c.name, "face": show::face(&c.account, c.avatar.as_deref()), "crest": show::crest_of(c),
        "other": c.other.as_deref().filter(|_| c.direct), "direct": c.direct, "encrypted": c.encrypted, "public": c.public, "under": under, "line": line,
        "column": columned(c), "asked": room::asked(c), "space": c.space, "topic": c.topic, "alias": c.alias.as_deref().filter(|_| !c.direct),
        "moved": c.moved, "closed": closed, "closed_act": closed_act, "warning": warning, "warning_act": act, "held": held, "sure": sure,
        "ring": room::ring_word(c.ring), "pinned": c.favourite, "new": gather::is_new(c), "lock": lock, "lock_note": lock_note, "joined": c.joined,
        "hint": match room::whose(&c.account) { Some(me) => format!("Write to {} as {me}", c.name), None => format!("Write to {}", c.name) },
        "may": { "name": may.name, "invite": may.invite, "remove": may.remove, "encrypt": may.encrypt && !c.encrypted && !c.public },
        "typing": typing,
    })
}

// ── its lines ────────────────────────────────────────────────────────────────

fn said_there(l: &Line) -> bool {
    matches!(l, Line::Message(m) if m.event.is_some())
}

pub fn came(id: u64, lines: Lines, more: bool, loading: bool) {
    let mine = with(|o| {
        if o.id != id {
            return false;
        }
        // what came in under the last line that was there stays on the page with the rest
        if let Some(last) = o.lines.iter().rev().find(|(_, l)| said_there(l)).map(|(k, _)| k)
            && let Some(at) = lines.iter().rposition(|(k, _)| k == last)
        {
            o.shown += lines.len() - at - 1;
        }
        o.lines = lines.clone();
        o.more = more;
        o.loading = loading;
        true
    })
    .unwrap_or(false);
    if mine {
        told("lines");
    } else if let Ok(mut e) = EARLY.lock() {
        *e = Some((id, lines, more, loading));
    }
}

pub fn typing(id: u64, who: &[String]) {
    let words = match who {
        [] => String::new(),
        [a] => format!("{a} is writing…"),
        [a, b] => format!("{a} and {b} are writing…"),
        _ => "Several people are writing…".into(),
    };
    if with(|o| o.id == id && { o.typing = words.clone(); true }).unwrap_or(false) {
        bridge::tell(json!({ "what": "typing", "words": words }));
    }
}

/// The page as it is now. `shown` 0 leaves it as long as it was.
pub fn lines(shown: i64) -> Answer {
    let Some((account, key)) = with(|o| (o.account.clone(), o.key.clone())) else { return Ok(Value::Null) };
    let Some(c) = card(&key) else { return Ok(Value::Null) };
    let column = columned(&c);
    Ok(with(|o| {
        if shown > 0 {
            o.shown = shown as usize;
        }
        let w = Where { account, direct: c.direct, may: o.may };
        if o.drawn_for.as_ref() != Some(&w) {
            o.drawn.clear();
            o.drawn_for = Some(w.clone());
        }
        let plan = gather::plan(&Page { lines: &o.lines, shown: o.shown, column, lit: o.lit.as_deref(), open: &o.open_words, busy: &o.busy });
        let mut was = std::mem::take(&mut o.drawn);
        let mut out = Vec::with_capacity(plan.len());
        for p in plan {
            let v = match was.remove(&p.key) {
                Some((q, v)) if q.same(&p) => v,
                _ => show::line(&p, &w),
            };
            out.push(v.clone());
            o.drawn.insert(p.key.clone(), (p, v));
        }
        json!({ "key": o.key, "lines": out, "column": column, "more": o.more || o.lines.len() > o.shown, "loading": o.loading || o.asking || o.id == 0 })
    })
    .unwrap_or_default())
}

/// More of what was said before. Waits for the server when it has to.
pub fn earlier() -> Answer {
    let ask = with(|o| {
        if o.lines.len() > o.shown {
            o.shown += MORE;
            return Ok(None);
        }
        if o.more && !o.asking && o.id != 0 {
            o.asking = true;
            return Ok(Some(o.id));
        }
        Err(())
    });
    match ask {
        Some(Ok(None)) => told("lines"),
        Some(Ok(Some(id))) => {
            told("lines");
            let r = wait(async { said::need(id)?.earlier().await });
            with(|o| {
                if o.id == id {
                    o.asking = false;
                    o.shown += MORE;
                    if let Ok(m) = r {
                        o.more = m;
                    }
                }
            });
            told("lines");
            r?;
        }
        _ => {}
    }
    Ok(Value::Null)
}

/// You've read this far.
pub fn read() -> Answer {
    let Some(k) = key() else { return Ok(Value::Null) };
    let marked = card(&k).is_some_and(|c| c.unread > 0 || c.marked || c.mentions > 0);
    let new = with(|o| {
        let last = o.lines.iter().rev().find(|(_, l)| said_there(l)).map(|(k, _)| k.clone())?;
        (o.read_at.as_ref() != Some(&last)).then(|| o.read_at = Some(last))
    })
    .flatten()
    .is_some();
    if (new || marked)
        && let Ok(id) = id()
        && let Err(e) = wait(async { said::need(id)?.read().await })
    {
        // said again with the next thing that happens here
        with(|o| o.read_at = None);
        bridge::log(4, &format!("chat: not marked as read: {e}"));
    }
    Ok(Value::Null)
}

fn line_of(event: &str) -> Option<String> {
    with(|o| o.lines.iter().find(|(_, l)| matches!(&**l, Line::Message(m) if m.event.as_deref() == Some(event))).map(|(k, _)| k.clone())).flatten()
}

fn show_line(k: &str) {
    with(|o| {
        o.lit = Some(k.into());
        if let Some(at) = o.lines.iter().position(|(x, _)| x == k) {
            o.shown = o.shown.max(o.lines.len() - at + 20);
        }
    });
    told("lines");
}

/// Goes to a message by its number on the server, loading what's before it.
pub fn seek(event: &str) -> Answer {
    for _ in 0..13 {
        if let Some(k) = line_of(event) {
            show_line(&k);
            return Ok(k.into());
        }
        let Some((id, true)) = with(|o| (o.id, o.more)) else { break };
        let more = wait(async { said::need(id)?.earlier().await })?;
        with(|o| o.more = more);
        // its lines follow by themselves, from another thread
        std::thread::sleep(Duration::from_millis(160));
        if !is(id) {
            return Ok(Value::Null);
        }
    }
    match line_of(event) {
        Some(k) => {
            show_line(&k);
            Ok(k.into())
        }
        None => Err("That message is further back than Tubcal has looked.".into()),
    }
}

/// The lines with these words, the oldest first. Only what's loaded is looked through.
pub fn find(words: &str) -> Answer {
    let want = words.trim().to_lowercase();
    if want.chars().count() < 2 {
        return Ok(json!([]));
    }
    Ok(with(|o| {
        o.lines
            .iter()
            .filter(|(_, l)| match &**l {
                Line::Message(m) => words_of(m).is_some_and(|w| w.to_lowercase().contains(&want)) || file_of(m).is_some_and(|(_, n)| n.to_lowercase().contains(&want)),
                _ => false,
            })
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>()
    })
    .unwrap_or_default()
    .into())
}

/// Marks a line, or none.
pub fn light(k: &str) -> Answer {
    if k.is_empty() {
        with(|o| o.lit = None);
        told("lines");
    } else {
        show_line(k);
    }
    Ok(Value::Null)
}

pub fn reveal(k: &str) -> Answer {
    with(|o| o.open_words.insert(k.into()));
    told("lines");
    Ok(Value::Null)
}

fn message(k: &str) -> Option<Message> {
    with(|o| {
        o.lines.iter().find(|(x, _)| x == k).and_then(|(_, l)| match &**l {
            Line::Message(m) => Some((**m).clone()),
            _ => None,
        })
    })
    .flatten()
}

/// What a link in a message is: hidden words, a person, a room, or the web, and then
/// where it really leads if its words say another place.
pub fn link(k: &str, to: &str) -> Answer {
    if to == text::REVEAL {
        return Ok(json!({ "kind": "words" }));
    }
    match find::link(to) {
        Some(find::Link::Person(id)) => return Ok(json!({ "kind": "person", "id": id })),
        Some(find::Link::Room { address, via, event }) => return Ok(json!({ "kind": "room", "address": address, "via": via, "event": event })),
        None => {}
    }
    let odd = message(k).and_then(|m| {
        let w = match m.body {
            Body::Text { words, .. } => Some(words),
            Body::Picture { caption, .. } | Body::Video { caption, .. } | Body::Sound { caption, .. } | Body::File { caption, .. } => caption,
            _ => None,
        }?;
        text::read(&w, true, None).odd.into_iter().find(|(h, _)| same_address(h, to)).map(|(_, to)| to)
    });
    Ok(json!({ "kind": "web", "url": to, "odd": odd }))
}

pub fn pictures() -> Answer {
    Ok(with(|o| {
        o.lines
            .iter()
            .filter_map(|(k, l)| match &**l {
                Line::Message(m) => match &m.body {
                    Body::Picture { url, full, name, sticker: false, .. } => Some(json!({ "line": k, "url": url, "full": full, "name": file_of(m).map(|f| f.1).unwrap_or_else(|| name.clone()), "from": format!("{}, {}", m.name, gather::day(m.at).0) })),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default()
    .into())
}

/// A message's words, for copying, changing or answering it.
pub fn words(k: &str) -> Answer {
    let m = message(k).ok_or("That message isn’t there any more.")?;
    Ok(json!({ "text": words_of(&m), "short": said_short(&m), "event": m.event, "who": if m.mine { "You" } else { &m.name }, "file": file_of(&m).map(|f| f.1) }))
}

// ── writing ──────────────────────────────────────────────────────────────────

fn written(a: &Value) -> Draft {
    let text = s(a, "text").to_string();
    let names = a["names"].as_array().map(|l| l.iter().filter_map(|n| Some((n[0].as_str()?.to_string(), n[1].as_str()?.to_string()))).filter(|(n, _)| text.contains(n.as_str())).collect()).unwrap_or_default();
    Draft { text, names }
}

/// What's known of a file before it goes: whether it may still say where it was made.
pub fn pack(path: &str, name: &str) -> Answer {
    let bytes = std::fs::read(path).map_err(|_| "That file can’t be read.")?;
    let size = bytes.len() as u64;
    let p = media::prepare(bytes, name, !engine::rules().strip);
    Ok(json!({ "stripped": p.stripped, "telling": p.telling, "mime": p.mime, "picture": p.is_picture(), "video": p.is_video(), "size": send::size_words(size) }))
}

/// You go to the end of it as you say something.
fn sent() {
    if let Ok(mut t) = TOLD.lock() {
        *t = None;
    }
}

pub fn send(a: &Value) -> Answer {
    let id = id()?;
    if with(|o| o.held).unwrap_or(false) {
        return Err(verify::HELD.into());
    }
    let d = written(a);
    let reply = crate::some(a, "reply");
    let files = a["files"].as_array().cloned().unwrap_or_default();
    let mut parcels = vec![];
    for f in &files {
        let path = s(f, "path");
        let bytes = std::fs::read(path).map_err(|_| "A file you added couldn’t be read. Add it again.")?;
        let mut p = media::prepare(bytes, s(f, "name"), !engine::rules().strip);
        // what the phone knows of a video, and Rust doesn't
        if p.is_video() || p.mime.starts_with("audio/") {
            p.secs = f["secs"].as_f64().unwrap_or(0.0);
        }
        if p.is_video() {
            (p.w, p.h) = (f["w"].as_u64().unwrap_or(0) as u32, f["h"].as_u64().unwrap_or(0) as u32);
            p.small = std::fs::read(s(f, "still")).ok().and_then(|b| image::load_from_memory(&b).ok().map(|i| (b, i.width(), i.height())));
        }
        parcels.push(p);
    }
    sent();
    wait(async {
        if parcels.is_empty() {
            return send::text(id, d, reply).await;
        }
        // the words go with the first; the rest follow it
        let (mut d, mut reply) = (Some(d), reply);
        for p in parcels {
            send::file(id, p, d.take().unwrap_or_default(), reply.take()).await?;
        }
        Ok(())
    })?;
    Ok(Value::Null)
}

pub fn edit(a: &Value) -> Answer {
    let id = id()?;
    let m = message(s(a, "line")).ok_or("That message isn’t there any more.")?;
    crate::done(wait(send::edit(id, m.item, written(a))))
}

pub fn voice(a: &Value) -> Answer {
    let id = id()?;
    let secs = a["secs"].as_f64().unwrap_or(0.0);
    if secs < 0.6 {
        return Err("That was too short to send.".into());
    }
    let ogg = std::fs::read(s(a, "path")).map_err(|_| "The recording couldn’t be read.")?;
    let wave: Vec<f32> = a["wave"].as_array().map(|w| w.iter().filter_map(|v| v.as_f64()).map(|v| v.clamp(0.0, 1.0) as f32).collect()).unwrap_or_default();
    sent();
    crate::done(wait(send::voice(id, ogg, secs, gather::shape(&wave, 100), crate::some(a, "reply"))))
}

/// Said at most every few seconds, and only if you allow it.
pub fn writing(on: bool) {
    let Ok(id) = id() else { return };
    let say = TOLD.lock().ok().is_some_and(|mut t| {
        if !on {
            t.take().is_some()
        } else if t.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            *t = Some(Instant::now());
            true
        } else {
            false
        }
    });
    if say {
        engine::go(send::writing(id, on));
    }
}

pub fn draft(k: &str) -> Answer {
    let Some((a, r)) = gather::split(k) else { return Ok(Value::Null) };
    let Some((text, reply)) = wait(send::draft(a, r)) else { return Ok(Value::Null) };
    room::drafted(k, &text);
    let about = reply.as_deref().and_then(line_of).and_then(|k| message(&k)).map(|m| json!({ "event": m.event, "who": if m.mine { "You" } else { &m.name }, "words": said_short(&m) }));
    Ok(json!({ "text": text, "reply": about }))
}

/// Who a name that's being written could be, and where in the text it begins.
/// Kotlin counts in UTF-16, Rust in bytes.
pub fn names(text: &str, at: usize) -> Answer {
    let mut units = 0;
    let byte = text.char_indices().find(|(_, c)| { let here = units >= at; units += c.len_utf16(); here }).map_or(text.len(), |(i, _)| i);
    let Some((from, want)) = naming(text, byte) else { return Ok(Value::Null) };
    let (account, people) = with(|o| (o.account.clone(), o.people.clone())).unwrap_or_default();
    let mut l: Vec<(u8, Person)> = people.into_iter().filter(|p| !p.me && p.role != "Invited").filter_map(|p| fits(&p, &want).map(|f| (f, p))).collect();
    l.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name.cmp(&b.1.name)));
    if l.is_empty() {
        return Ok(Value::Null);
    }
    Ok(json!({ "from": text[..from].encode_utf16().count(), "all": l.iter().take(6).map(|(_, p)| crate::people::face(&account, p)).collect::<Vec<_>>() }))
}

// ── one message ──────────────────────────────────────────────────────────────

pub fn act(what: &str, k: &str, sign: &str) -> Result<(), String> {
    let m = message(k).ok_or("That message isn’t there any more.")?;
    let id = id()?;
    wait(async {
        match what {
            "react" => send::react(id, m.item, sign.to_string()).await,
            "remove" => send::take_back(id, m.item).await,
            "again" => send::again(id, m.item).await,
            _ => send::drop_it(id, m.item).await,
        }
    })
}

pub fn vote(k: &str, answers: Vec<String>) -> Result<(), String> {
    let event = message(k).and_then(|m| m.event).ok_or("That poll isn’t there any more.")?;
    wait(send::vote(id()?, event, answers))
}

/// Fetches a message's file and writes it into a folder of the phone's cache, opened.
/// Kotlin clears that folder.
pub fn file(k: &str, into: &str) -> Answer {
    let m = message(k).ok_or("That message isn’t there any more.")?;
    let (url, name) = file_of(&m).ok_or("There’s no file in it.")?;
    let path = std::path::Path::new(into).join(&name);
    if path.is_file() {
        return Ok(json!({ "path": path, "name": name }));
    }
    if !with(|o| o.busy.insert(k.into())).unwrap_or(false) {
        return Err("It’s already on its way.".into());
    }
    told("lines");
    let r = wait(media::bytes(&url));
    with(|o| o.busy.remove(k));
    told("lines");
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    tubcal_core::local::write_private(&path, &r?, false).map_err(|e| format!("The file couldn’t be written: {e}"))?;
    Ok(json!({ "path": path, "name": name }))
}

/// Takes the end of a pipe that Kotlin gave away.
fn pipe(fd: i32) -> std::fs::File {
    // SAFETY: Kotlin detached it for this call and doesn't use it again
    unsafe { std::fs::File::from_raw_fd(fd) }
}

/// A picture's bytes, opened, into a pipe: they're nowhere on the disk.
pub fn bytes(url: &str, fd: i32) -> Answer {
    use std::io::Write;
    let mut to = pipe(fd);
    let b = wait(async { tokio::time::timeout(Duration::from_secs(90), media::bytes(url)).await.map_err(|_| "It took too long.".to_string())? })?;
    // a picture that isn't wanted any more has closed its end
    let _ = to.write_all(&b);
    Ok(Value::Null)
}

pub fn crest(id: &str, side: u32, fd: i32) -> Answer {
    use std::io::Write;
    let _ = pipe(fd).write_all(&drawn::ink(id, side));
    Ok(Value::Null)
}

/// Where in the conversation you were when somebody asks from outside.
pub fn place() -> Option<(String, String)> {
    with(|o| (o.account.clone(), o.room.clone()))
}

pub fn words_here(e: &str) -> String {
    here(e)
}

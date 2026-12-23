//! The open conversation: its lines as the page draws them, where you are in
//! it, and what can be done with a message.

use super::*;
use crate::blocks::Block;
use crate::matrix::rooms::Ring;
use crate::matrix::talk::{self as said, Body, Line, Message, Sending, Words};
use crate::matrix::{find, send, verify};
use crate::{ChatAnswer, ChatLine, ChatMark, ChatPara, ChatReader};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many lines are on the page at first, and how many more as you go up.
const PAGE: usize = 110;
const MORE: usize = 70;
/// Messages closer together than this, by one person, are one stretch.
const STRETCH: i64 = 5 * 60;

struct Open {
    key: String,
    account: String,
    room: String,
    /// The conversation's number on the other side; 0 while it opens.
    id: u64,
    lines: Vec<(String, Arc<Line>)>,
    more: bool,
    asking: bool,
    shown: usize,
    plan: Vec<Plan>,
    /// Hidden words you opened, by line.
    open_words: HashSet<String>,
    lit: Option<String>,
    /// Which lines have what you're looking for, and where you are in them.
    hits: Vec<String>,
    hit: usize,
    may: find::May,
    /// What the other person's identity says: "yes", "changed" or "".
    sure: &'static str,
    held: bool,
    /// A message to go to once it's been loaded, and how often to ask yet.
    seek: Option<(String, u8)>,
    read_at: Option<String>,
    /// Asked for, or here.
    connecting: bool,
    busy: HashSet<String>,
}

/// What a line on the page is made from. The same plan isn't made twice.
#[derive(Clone)]
struct Plan {
    key: String,
    line: Arc<Line>,
    first: bool,
    last: bool,
    lit: bool,
    open: bool,
    busy: bool,
    column: bool,
    /// It can't go out before one above it does.
    waits: bool,
    /// The lines folded into this one, for joins and the like.
    folded: Vec<Arc<Line>>,
    today: i64,
}

impl Plan {
    fn same(&self, o: &Plan) -> bool {
        self.key == o.key
            && Arc::ptr_eq(&self.line, &o.line)
            && (self.first, self.last, self.lit, self.open, self.busy, self.column, self.waits, self.today)
                == (o.first, o.last, o.lit, o.open, o.busy, o.column, o.waits, o.today)
            && self.folded.len() == o.folded.len()
            && self.folded.iter().zip(&o.folded).all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

type Early = (u64, Vec<(String, Arc<Line>)>, bool, bool);

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// Lines that came before the answer that the conversation is open.
    static EARLY: RefCell<Option<Early>> = const { RefCell::new(None) };
    static LINES: Rc<VecModel<ChatLine>> = Rc::new(VecModel::default());
    static TICK: slint::Timer = slint::Timer::default();
    static AWAY: slint::Timer = slint::Timer::default();
    static SPEED: Cell<f64> = const { Cell::new(1.0) };
    static LAST_READ: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn t() -> Talk<'static> {
    ui().global::<Talk>()
}

fn with<T>(f: impl FnOnce(&mut Open) -> T) -> Option<T> {
    OPEN.with(|o| o.borrow_mut().as_mut().map(f))
}

pub fn is(id: u64) -> bool {
    with(|o| o.id == id && id != 0).unwrap_or(false)
}

/// The number of the open conversation, for what's sent to it.
pub fn id() -> Option<u64> {
    with(|o| o.id).filter(|i| *i != 0)
}

pub fn place() -> Option<(String, String)> {
    with(|o| (o.account.clone(), o.room.clone()))
}

// ── opening and closing ──────────────────────────────────────────────────────

pub fn open(key: &str, again: bool) {
    if again && with(|o| o.key == key).unwrap_or(false) {
        return;
    }
    keep_draft();
    voice_away();
    let g = t();
    let Some((account, room)) = list::split(key) else { return };
    if with(|o| o.key == key).unwrap_or(false) {
        return;
    }
    // the shield belongs to whoever was here before, until this one has been looked at
    g.set_sure("".into());
    OPEN.with(|o| {
        *o.borrow_mut() = Some(Open {
            key: key.to_string(),
            account: account.clone(),
            room: room.clone(),
            id: 0,
            lines: vec![],
            more: false,
            asking: false,
            shown: PAGE,
            plan: vec![],
            open_words: HashSet::new(),
            lit: None,
            hits: vec![],
            hit: 0,
            may: find::May { write: true, ..Default::default() },
            sure: "",
            held: false,
            seek: None,
            read_at: None,
            connecting: false,
            busy: HashSet::new(),
        })
    });
    LINES.with(|m| m.set_vec(vec![]));
    g.set_key(ss(key));
    g.set_opening(true);
    g.set_trouble("".into());
    g.set_typing("".into());
    g.set_warning("".into());
    g.set_closed("".into());
    g.set_below(0);
    g.set_up(0.0);
    g.set_held(false);
    g.set_more(false);
    g.set_finding(false);
    g.set_find("".into());
    g.set_shown(true);
    card_changed();
    about::opened();
    write::opened(key);
    connect();
}

/// Opens it on the other side; again once the account is there.
fn connect() {
    let Some((key, account, room)) = with(|o| (o.key.clone(), o.account.clone(), o.room.clone())) else { return };
    // the account is still opening, or it's an invitation: `card_changed` comes
    // back here
    let Some(c) = list::card(&key).filter(|_| engine::live(&account).is_some()) else { return };
    if c.invite.is_some() {
        t().set_opening(false);
        return;
    }
    if with(|o| std::mem::replace(&mut o.connecting, true)).unwrap_or(true) {
        return;
    }
    let want = key.clone();
    engine::ask(said::open(account.clone(), room.clone()), move |r| {
        if !with(|o| o.key == want).unwrap_or(false) {
            // you've gone on already
            if let Ok(id) = r {
                engine::go(async move { said::close_one(id) });
            }
            return;
        }
        match r {
            Ok(id) => {
                with(|o| o.id = id);
                let early = EARLY.with(|e| e.borrow_mut().take()).filter(|e| e.0 == id);
                if let Some((id, lines, more, loading)) = early {
                    lines_came(id, lines, more, loading);
                }
            }
            Err(e) => {
                with(|o| o.connecting = false);
                t().set_opening(false);
                t().set_trouble(ss(e));
            }
        }
    });
    let want = key.clone();
    engine::ask(find::may(account.clone(), room.clone()), move |m| {
        if with(|o| o.key == want && { o.may = m; true }).unwrap_or(false) {
            about::may_came(m);
            closed();
        }
    });
    sure();
}

/// Whether the other one is who they were when you checked, and whether what
/// you write here has to wait for that.
pub fn sure() {
    let Some((key, account)) = with(|o| (o.key.clone(), o.account.clone())) else { return };
    // a group vouches for nobody
    let other = list::card(&key).filter(|c| c.direct).and_then(|c| c.other);
    if other.is_none() {
        with(|o| o.sure = "");
        t().set_sure("".into());
    }
    let Some(l) = engine::live(&account) else { return };
    let room = list::split(&key).and_then(|k| l.room(&k.1).ok());
    engine::ask(
        async move {
            let s = match other.and_then(|o| matrix_sdk::ruma::UserId::parse(&o).ok()) {
                Some(u) => verify::sure_of(&l, &u).await,
                None => "",
            };
            let held = match &room {
                Some(r) => verify::held(&l, r).await || (s == "changed" && r.encryption_state().is_encrypted() && engine::rules().strict),
                None => false,
            };
            (s, held)
        },
        move |(s, held)| {
            if with(|o| o.key == key && { o.sure = s; o.held = held; true }).unwrap_or(false) {
                t().set_sure(s.into());
                warn();
            }
        },
    );
}

/// Nothing goes out here until somebody has been looked at.
pub fn held() -> bool {
    with(|o| o.held).unwrap_or(false)
}

/// The conversation's card changed: its name, its lock, who's in it.
pub fn card_changed() {
    let Some((key, id)) = with(|o| (o.key.clone(), o.id)) else { return };
    let g = t();
    let Some(c) = list::card(&key) else {
        if engine::live(&key.split('|').next().unwrap_or("").to_string()).is_some() && id != 0 {
            // you left it, here or on another device
            nav::replace("chat");
        }
        return;
    };
    if id == 0 && g.get_opening() && g.get_name().is_empty() | (g.get_name() != c.name) {
        g.set_name(ss(&c.name));
    }
    let (url, img) = list::face(&c.account, c.avatar.as_deref());
    g.set_name(ss(&c.name));
    g.set_face_url(url.clone());
    g.set_face(img.clone());
    if img.size().width == 0 && !url.is_empty() {
        images::when(&url, images::Size::Face, {
            let url = url.clone();
            move |i| {
                if t().get_face_url() == url {
                    t().set_face(i);
                }
            }
        });
    }
    g.set_crest(crest::image(c.other.as_deref().filter(|_| c.direct).unwrap_or(&c.id)));
    g.set_direct(c.direct);
    g.set_encrypted(c.encrypted);
    ui().global::<crate::Pen>().set_hint(ss(match super::one_of_several(&c.account) {
        Some(me) => format!("Write to {} as {me}", c.name),
        None => format!("Write to {}", c.name),
    }));
    let many = fmt::plural_of(c.joined as usize, "person", "people");
    let was_asked = !g.get_asked().is_empty();
    g.set_asked(ss(list::asked(&c)));
    if was_asked && c.invite.is_none() && id == 0 {
        g.set_opening(true);
    }
    // an invitation doesn't say how many are in it
    g.set_under(ss(match (c.encrypted, c.direct || c.invite.is_some()) {
        (true, true) => "Encrypted".to_string(),
        (false, true) => "Not encrypted".to_string(),
        (true, false) => format!("Encrypted · {many}"),
        (false, false) => format!("Not encrypted · {many}"),
    }));
    let was = g.get_column();
    let column = columned(c.direct && c.members <= 2);
    g.set_column(column);
    if was != column {
        rebuild();
    }
    about::card_came(&c);
    closed();
    warn();
    if id == 0 && g.get_opening() {
        connect();
    }
}

fn columned(two: bool) -> bool {
    match prefs::prefs().look.as_str() {
        "slips" => false,
        "column" => true,
        _ => !two,
    }
}

/// Settings changed how messages look.
pub fn relook() {
    card_changed();
    rebuild();
}

/// Why you can't write here, if you can't.
fn closed() {
    let g = t();
    let Some((key, may)) = with(|o| (o.key.clone(), o.may)) else { return };
    let c = list::card(&key);
    let (words, action) = match &c {
        Some(c) if c.moved.is_some() => ("This room has moved to a new one.", "Go there"),
        Some(_) if !may.write => ("Only some people can write in this room.", ""),
        _ => ("", ""),
    };
    g.set_closed(words.into());
    g.set_closed_action(action.into());
}

/// Something you should know before you write.
pub fn warn() {
    let g = t();
    let Some((key, account, sure)) = with(|o| (o.key.clone(), o.account.clone(), o.sure)) else { return };
    let Some(c) = list::card(&key) else { return };
    let waits = engine::live(&account).and_then(|l| l.verified.lock().ok().map(|v| *v == "no")).unwrap_or(false);
    let (words, action) = if c.direct && sure == "changed" {
        (format!("{} isn’t confirmed any more: their identity is new since you checked, or yours is.", c.name), "Look at it")
    } else if waits && c.encrypted && prefs::prefs().strict {
        ("Confirm this device before you write here: messages from devices nobody has confirmed aren't sent.".to_string(), "Confirm it")
    } else {
        (String::new(), "")
    };
    g.set_warning(ss(words));
    g.set_warning_action(action.into());
}

pub fn keep_draft() {
    if let Some((key, (account, room))) = with(|o| (o.key.clone(), (o.account.clone(), o.room.clone()))) {
        write::keep(&key, account, room);
    }
}

/// Nothing is open any more.
pub fn shut() {
    if OPEN.with(|o| o.borrow().is_none()) {
        return;
    }
    keep_draft();
    voice_away();
    let id = OPEN.with(|o| o.borrow_mut().take()).map(|o| o.id).unwrap_or(0);
    EARLY.with(|e| *e.borrow_mut() = None);
    LINES.with(|m| m.set_vec(vec![]));
    engine::go(async move { said::close_one(id) });
    let g = t();
    g.set_shown(false);
    g.set_key("".into());
    g.set_name("".into());
    g.set_opening(false);
    write::closed();
}

pub fn forget_account(id: &str) {
    if with(|o| o.account == id).unwrap_or(false) {
        nav::replace("chat");
    }
}

pub fn minute() {
    if OPEN.with(|o| o.borrow().is_some()) {
        rebuild();
    }
}

// ── lines ────────────────────────────────────────────────────────────────────

pub fn lines_came(id: u64, lines: Vec<(String, Arc<Line>)>, more: bool, loading: bool) {
    if !is(id) {
        EARLY.with(|e| *e.borrow_mut() = Some((id, lines, more, loading)));
        return;
    }
    let g = t();
    let up = g.get_up() > 40.0;
    let mut fresh = 0;
    with(|o| {
        // what came in under the last line that was there
        if let Some(last) = o.lines.iter().rev().find(|(_, l)| matches!(&**l, Line::Message(m) if m.event.is_some())).map(|(k, _)| k.clone())
            && let Some(at) = lines.iter().position(|(k, _)| *k == last)
        {
            fresh = lines[at + 1..].iter().filter(|(_, l)| matches!(&**l, Line::Message(m) if !m.mine)).count();
            if up {
                o.shown += lines.len() - at - 1;
            }
        }
        o.lines = lines;
        o.more = more;
    });
    // more under what you're reading: the page stays where it is
    let grew = with(|o| (o.plan.last().map(|p| p.key.clone()), o.lines.last().map(|l| l.0.clone()))).is_some_and(|(a, b)| a != b);
    g.set_held(up && grew);
    if up {
        g.set_below(g.get_below() + fresh as i32);
    }
    g.set_loading(loading || with(|o| o.asking).unwrap_or(false));
    g.set_opening(false);
    rebuild();
    if !up {
        read();
    }
    go_on_seeking();
}

/// Which lines are on the page, and how each is drawn.
fn plan(o: &Open, column: bool) -> Vec<Plan> {
    let from = o.lines.len().saturating_sub(o.shown);
    let today = fmt::day_start(0);
    let mut out: Vec<Plan> = Vec::new();
    let mut stuck = o.lines[..from].iter().any(|(_, l)| matches!(&**l, Line::Message(m) if matches!(m.state, Sending::Failed(_))));
    for (key, line) in &o.lines[from..] {
        let mut waits = false;
        if let Line::Message(m) = &**line {
            waits = stuck && matches!(m.state, Sending::Going(_));
            stuck |= matches!(m.state, Sending::Failed(_));
        }
        if let (Line::Note { .. }, Some(last)) = (&**line, out.last_mut())
            && matches!(&*last.line, Line::Note { .. })
        {
            last.folded.push(line.clone());
            continue;
        }
        let first = match (&**line, out.last().map(|p| &*p.line)) {
            (Line::Message(m), Some(Line::Message(b))) => b.sender != m.sender || m.at - b.at > STRETCH || matches!(m.body, Body::Text { emote: true, .. }),
            _ => true,
        };
        if !first && let Some(p) = out.last_mut() {
            p.last = false;
        }
        out.push(Plan {
            key: key.clone(),
            line: line.clone(),
            first,
            last: true,
            lit: o.lit.as_ref() == Some(key),
            open: o.open_words.contains(key),
            busy: o.busy.contains(key),
            column,
            waits,
            folded: vec![],
            today: if matches!(&**line, Line::Day(_)) { today } else { 0 },
        });
    }
    // a day with nothing under it yet, or two in a row
    let mut i = 0;
    while i < out.len() {
        let day = matches!(&*out[i].line, Line::Day(_));
        let next = out.get(i + 1).map(|p| &*p.line);
        if day && (next.is_none() || matches!(next, Some(Line::Day(_)))) {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

fn rebuild() {
    let g = t();
    let column = g.get_column();
    let done = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let o = o.as_mut()?;
        let new = plan(o, column);
        let old = std::mem::replace(&mut o.plan, new);
        Some((old, o.plan.clone(), o.account.clone(), o.may, o.more || o.lines.len() > o.shown))
    });
    let Some((old, new, account, may, more)) = done else { return };
    LINES.with(|m| {
        let head = old.iter().zip(&new).take_while(|(a, b)| a.key == b.key).count();
        let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a.key == b.key).count();
        let set = |i: usize, a: &Plan, b: &Plan| {
            if !a.same(b) {
                m.set_row_data(i, line(b, &account, may));
            }
        };
        for i in 0..head {
            set(i, &old[i], &new[i]);
        }
        for _ in head..old.len() - tail {
            m.remove(head);
        }
        let mid = new.len() - tail;
        for (i, p) in new.iter().enumerate().take(mid).skip(head) {
            m.insert(i, line(p, &account, may));
        }
        for i in 0..tail {
            set(mid + i, &old[old.len() - tail + i], &new[mid + i]);
        }
    });
    g.set_more(more);
}

const DAYS: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

fn day(at: i64) -> (String, String) {
    use chrono::{Datelike, Local, TimeZone};
    let Some(d) = Local.timestamp_opt(at, 0).single() else { return Default::default() };
    let l = fmt::day_label(at);
    let words = match l.as_str() {
        "Today" | "Yesterday" => l,
        _ if d.year() == Local::now().year() => d.format("%A %-d %B").to_string(),
        _ => d.format("%A %-d %B %Y").to_string(),
    };
    (words, DAYS[d.weekday().num_days_from_sunday() as usize].to_string())
}

fn styled(md: &str, plain: &str) -> slint::StyledText {
    slint::StyledText::from_markdown(md).unwrap_or_else(|_| slint::StyledText::from_plain_text(plain))
}

fn paras(b: &[Block]) -> ModelRc<ChatPara> {
    let para = |kind: &str, text: slint::StyledText, plain: &str, level: i32| ChatPara { kind: kind.into(), text, plain: ss(plain), level };
    model_rc(
        b.iter()
            .filter_map(|b| {
                Some(match b {
                    Block::Text { md, plain } => para("text", styled(md, plain), plain, 0),
                    Block::Quote { md, plain } => para("quote", styled(md, plain), plain, 0),
                    Block::Head { text, level } => para("head", Default::default(), text, i32::from(*level)),
                    Block::Code { text } => para("code", Default::default(), text, 0),
                    Block::Rule => para("rule", Default::default(), "", 0),
                    _ => return None,
                })
            })
            .collect(),
    )
}

fn caption(c: &Option<Words>, open: bool) -> ModelRc<ChatPara> {
    c.as_ref().map(|w| paras(&text::read(w, open, None).blocks)).unwrap_or_default()
}

/// How large a picture stands in the conversation.
fn fit(w: u32, h: u32, most_w: f32, most_h: f32) -> (f32, f32) {
    if w == 0 || h == 0 {
        return (260.0, 180.0);
    }
    let (w, h) = (w as f32, h as f32);
    let k = (most_w / w).min(most_h / h).min(1.0);
    ((w * k).max(56.0), (h * k).max(40.0))
}

fn kind_words(name: &str, mime: &str, size: u64) -> String {
    let ext = name.rsplit_once('.').map(|(_, e)| e).filter(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric())).map(str::to_uppercase);
    let kind = ext.unwrap_or_else(|| mime.split('/').next_back().unwrap_or("File").to_uppercase());
    if size > 0 { format!("{kind} · {}", send::size_words(size)) } else { kind }
}

/// What happened between two messages, in one line: "Anna started this
/// conversation and invited you · You joined".
fn note(p: &Plan) -> String {
    const START: &str = "started this conversation";
    // how a new conversation is set up says nothing to anyone
    let setup = |w: &str| matches!(w, "joined" | "turned on encryption" | "changed who can join" | "changed who can read earlier messages" | "changed what it’s about" | "changed its picture") || w.starts_with("named it ");
    let mut by: Vec<(String, Vec<String>)> = vec![];
    let mut starter = None;
    for l in std::iter::once(&p.line).chain(&p.folded) {
        let Line::Note { who, mine, words } = &**l else { continue };
        if words == START {
            starter = Some(who.clone());
        } else if starter.as_ref() == Some(who) && setup(words) {
            continue;
        }
        let (who, words) = if *mine { ("You".to_string(), said::yours(words)) } else { (who.clone(), words.clone()) };
        match by.last_mut() {
            Some((w, l)) if *w == who => {
                if !l.contains(&words) {
                    l.push(words);
                }
            }
            _ => by.push((who, vec![words])),
        }
    }
    // "invited Ann, invited Ben" is one thing
    for (_, l) in &mut by {
        let guests: Vec<String> = l.iter().filter_map(|w| w.strip_prefix("invited ").map(str::to_string)).collect();
        if guests.len() > 1 {
            let at = l.iter().position(|w| w.starts_with("invited ")).unwrap_or(0);
            l.retain(|w| !w.starts_with("invited "));
            l.insert(at.min(l.len()), format!("invited {}", names(&guests)));
        }
    }
    let one = |(who, l): &(String, Vec<String>)| match l.as_slice() {
        [a] => format!("{who} {a}"),
        [a @ .., z] => format!("{who} {} and {z}", a.join(", ")),
        [] => String::new(),
    };
    // several people who did the same thing
    if by.len() > 1 && by.iter().all(|b| b.1 == by[0].1) {
        let who: Vec<String> = by.iter().map(|b| b.0.clone()).collect();
        return format!("{} {}", names(&who), by[0].1.join(", "));
    }
    let n = by.len();
    let said: Vec<String> = by.iter().take(if n > 3 { 2 } else { 3 }).map(one).collect();
    if n > 3 { format!("{} · and {} more", said.join(" · "), n - 2) } else { said.join(" · ") }
}

fn line(p: &Plan, account: &str, may: find::May) -> ChatLine {
    let mut l = ChatLine { id: ss(&p.key), lit: p.lit, ..Default::default() };
    match &*p.line {
        Line::Day(at) => {
            let (words, sign) = day(*at);
            l.kind = "day".into();
            l.day = ss(words);
            l.sign = ss(sign);
        }
        Line::Start => l.kind = "start".into(),
        Line::Unread => l.kind = "new".into(),
        Line::Note { .. } => {
            l.kind = "note".into();
            l.note = ss(note(p));
            l.more = p.folded.len() as i32;
        }
        Line::Message(m) => message(&mut l, p, m, account, may),
    }
    l
}

fn message(l: &mut ChatLine, p: &Plan, m: &Message, account: &str, may: find::May) {
    l.kind = "said".into();
    l.who = ss(&m.name);
    l.user = ss(&m.sender);
    let (url, img) = list::face(account, m.avatar.as_deref());
    l.face_url = url;
    l.face = img;
    l.crest = crest::image(&m.sender);
    l.mine = m.mine;
    l.first = p.first;
    l.last = p.last;
    l.waits = p.waits;
    l.time = ss(fmt::clock_at(m.at));
    l.when = ss(format!("{}, {}", day(m.at).0, fmt::clock_at(m.at)));
    l.edited = m.edited;
    l.can_edit = m.can_edit;
    l.can_reply = m.can_reply && m.event.is_some();
    l.can_remove = m.event.is_some() && (m.mine || may.take_back_others);
    // between two people every message is for you
    l.loud = m.loud && !m.mine && !t().get_direct();
    l.progress = -1.0;
    match &m.state {
        Sending::Sent => {}
        Sending::Going(at) => {
            l.state = 1;
            l.progress = at.unwrap_or(-1.0);
        }
        Sending::Failed(why) => {
            l.state = 2;
            l.stuck = ss(why);
        }
    }
    if let Some(s) = &m.shield {
        l.shield = ss(&s.words);
        l.shield_red = s.red;
    }
    if let Some(q) = &m.reply {
        l.quoted = true;
        l.quote_who = if q.mine { "You".into() } else { ss(&q.name) };
        l.quote_words = ss(&q.words);
        l.quote_event = ss(&q.event);
    }
    if !m.reactions.is_empty() {
        l.marks = model_rc(
            m.reactions
                .iter()
                .map(|r| ChatMark { key: ss(blocks_cut(&r.key, 24)), count: r.count as i32, mine: r.mine, who: ss(names(&r.names)) })
                .collect(),
        );
    }
    readers(l, p, m, account);
    l.letter = if t().get_direct() { letters::label(m) } else { "" }.into();
    l.file_busy = p.busy;
    match &m.body {
        Body::Text { words, emote, notice, emoji } => {
            l.body = "text".into();
            let lead = emote.then_some(m.name.as_str());
            l.paras = paras(&text::read(words, p.open, lead).blocks);
            l.emote = *emote;
            l.faint = *notice;
            l.big = *emoji;
        }
        Body::Picture { url, w, h, sticker, caption: c, .. } => {
            l.body = "picture".into();
            let (pw, ph) = if *sticker { fit(*w, *h, 150.0, 150.0) } else { fit(*w, *h, 380.0, 330.0) };
            (l.picture_w, l.picture_h) = (pw, ph);
            l.sticker = *sticker;
            l.picture_url = ss(url);
            l.picture = images::get(url, images::Size::Thumb);
            l.caption = caption(c, p.open);
        }
        Body::Video { still, w, h, secs, size, caption: c, .. } => {
            l.body = "video".into();
            (l.picture_w, l.picture_h) = fit(*w, *h, 380.0, 330.0);
            l.picture_url = ss(still);
            l.picture = images::get(still, images::Size::Thumb);
            // opening it fetches all of it, so it says how much that is
            let long = (*secs > 0.0).then(|| fmt::length(*secs));
            let size = (*size > 0).then(|| send::size_words(*size));
            l.length_text = if p.busy { "Fetching it…".into() } else { ss(long.into_iter().chain(size).collect::<Vec<_>>().join(" · ")) };
            l.caption = caption(c, p.open);
        }
        Body::Voice { secs, wave, .. } => {
            l.body = "voice".into();
            l.seconds = *secs as f32;
            l.length_text = ss(fmt::length(*secs));
            if !wave.is_empty() {
                let n = ((*secs * 5.0) as usize).clamp(24, 52);
                l.wave = model_rc(voice::shape(wave, n));
            }
        }
        Body::Sound { name, secs, size, mime, caption: c, .. } => {
            // a long recording plays like a voice; without a length it's a file
            l.body = if *secs > 0.0 { "sound".into() } else { "file".into() };
            l.seconds = *secs as f32;
            l.length_text = ss(fmt::length(*secs));
            l.file_name = ss(name);
            l.file_note = ss(kind_words(name, mime, *size));
            l.caption = caption(c, p.open);
        }
        Body::File { name, size, mime, caption: c, .. } => {
            l.body = "file".into();
            l.file_name = ss(name);
            l.file_note = if p.busy { "Fetching it…".into() } else { ss(kind_words(name, mime, *size)) };
            l.caption = caption(c, p.open);
        }
        Body::Place { words, geo } => {
            l.body = "place".into();
            l.file_name = ss(if words.is_empty() { "A place" } else { words });
            l.file_note = ss(geo.trim_start_matches("geo:").split(';').next().unwrap_or(""));
        }
        Body::Poll { question, answers, ended, many, votes } => {
            l.body = "poll".into();
            l.poll_title = ss(question);
            l.poll_over = *ended;
            let top = answers.iter().map(|a| a.votes).sum::<usize>().max(1);
            l.answers = model_rc(
                answers
                    .iter()
                    .map(|a| ChatAnswer { id: ss(&a.id), text: ss(&a.text), votes: a.votes as i32, share: a.votes as f32 / top as f32, mine: a.mine })
                    .collect(),
            );
            let n = fmt::plural_of(*votes, "vote", "votes");
            l.poll_note = ss(if *ended { format!("Closed · {n}") } else if *many { format!("{n} · you can pick more than one") } else { n });
        }
        Body::Gone => {
            l.body = "gone".into();
            l.note = if m.mine { "You deleted this message".into() } else { "This message was deleted".into() };
            l.can_edit = false;
            l.can_reply = false;
            l.can_remove = false;
        }
        Body::Shut { words } => {
            l.body = "shut".into();
            l.note = ss(words);
            l.can_edit = false;
        }
        Body::Other(words) => {
            l.body = "other".into();
            l.note = ss(words);
        }
    }
}

fn blocks_cut(s: &str, n: usize) -> String {
    crate::blocks::cut(s, n)
}

fn names(n: &[String]) -> String {
    match n {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

fn readers(l: &mut ChatLine, p: &Plan, m: &Message, account: &str) {
    if m.readers.is_empty() {
        return;
    }
    if !p.column {
        // between two people a word says it
        if m.mine {
            l.readers_text = if t().get_direct() { "Read".into() } else { ss(format!("Read by {}", m.readers.len())) };
        }
        return;
    }
    let rows: Vec<ChatReader> = m
        .readers
        .iter()
        .take(6)
        .map(|r| {
            let (face_url, face) = list::face(account, r.avatar.as_deref());
            ChatReader { name: ss(&r.name), face, face_url, crest: crest::image(&r.id) }
        })
        .collect();
    let rows = Rc::new(VecModel::from(rows));
    images::watch_model(&rows, |r, url, img| r.face_url == url && {
        r.face = img.clone();
        true
    });
    l.readers = rows.into();
    if m.readers.len() > 6 {
        l.readers_text = ss(format!("and {} more", m.readers.len() - 6));
    }
}

// ── where you are in it ──────────────────────────────────────────────────────

/// You've read this far, if you're looking at it.
fn read() {
    if OPEN.with(|o| o.borrow().is_none()) || t().get_up() > 40.0 {
        return;
    }
    if !tubcal_core::desk::in_front() {
        // read when you come back to the window
        AWAY.with(|a| {
            if !a.running() {
                a.start(slint::TimerMode::Repeated, Duration::from_millis(900), || {
                    if tubcal_core::desk::in_front() || OPEN.with(|o| o.borrow().is_none()) {
                        AWAY.with(|a| a.stop());
                        read();
                    }
                });
            }
        });
        return;
    }
    let newest = with(|o| {
        let k = o.lines.iter().rev().find(|(_, l)| matches!(&**l, Line::Message(m) if m.event.is_some())).map(|(k, _)| k.clone())?;
        (o.read_at.as_ref() != Some(&k)).then(|| {
            o.read_at = Some(k);
        })
    })
    .flatten();
    let marked = with(|o| o.key.clone()).and_then(|k| list::card(&k)).is_some_and(|c| c.unread > 0 || c.marked || c.mentions > 0);
    let lately = LAST_READ.with(|l| l.get()).is_some_and(|t| t.elapsed() < Duration::from_secs(4));
    if newest.is_none() && (!marked || lately) {
        return;
    }
    let Some(id) = id() else { return };
    LAST_READ.with(|l| l.set(Some(Instant::now())));
    engine::ask(async move { said::need(id)?.read().await }, move |r| {
        if r.is_err() {
            // said again with the next thing that happens here
            with(|o| {
                if o.id == id {
                    o.read_at = None;
                }
            });
        }
    });
}

pub fn to_bottom() {
    let g = t();
    g.set_up(0.0);
    g.set_below(0);
    g.set_held(false);
    with(|o| {
        o.shown = PAGE;
        o.lit = None;
    });
    read();
}

/// By a share of what's visible; up is more than 0.
pub fn scroll(by: f32) -> bool {
    let g = t();
    let h = ui().global::<Pond>().get_height().max(300.0) - 140.0;
    g.set_up((g.get_up() + by * h).clamp(0.0, g.get_most()));
    g.invoke_moved();
    if g.get_most() - g.get_up() < 900.0 && g.get_more() {
        near_top();
    }
    true
}

fn near_top() {
    enum Next {
        Page,
        Ask(u64),
        Nothing,
    }
    let next = with(|o| {
        if o.lines.len() > o.shown {
            o.shown += MORE;
            Next::Page
        } else if o.more && !o.asking && o.id != 0 {
            o.asking = true;
            Next::Ask(o.id)
        } else {
            Next::Nothing
        }
    })
    .unwrap_or(Next::Nothing);
    match next {
        Next::Page => {
            t().set_held(false);
            rebuild();
        }
        Next::Ask(id) => {
            t().set_loading(true);
            engine::ask(
                async move {
                    let t = said::need(id)?;
                    t.earlier().await
                },
                move |r| {
                    if !is(id) {
                        return;
                    }
                    with(|o| {
                        o.asking = false;
                        o.shown += MORE;
                        if let Ok(more) = r {
                            o.more = more;
                        }
                    });
                    t().set_loading(false);
                    if let Err(e) = r {
                        toast::bad(&e);
                    }
                    t().set_held(false);
                    rebuild();
                    go_on_seeking();
                },
            );
        }
        Next::Nothing => {}
    }
}

/// Goes to a line and marks it.
fn show_line(key: &str) {
    with(|o| {
        o.lit = Some(key.to_string());
        if let Some(at) = o.lines.iter().position(|(k, _)| k == key) {
            o.shown = o.shown.max(o.lines.len() - at + 20);
        }
    });
    t().set_held(false);
    rebuild();
    // once the page has laid it out
    slint::Timer::single_shot(Duration::from_millis(40), || {
        let g = t();
        g.set_show_tick(g.get_show_tick() + 1);
    });
    let key = key.to_string();
    slint::Timer::single_shot(Duration::from_millis(2600), move || {
        if with(|o| o.lit.as_ref() == Some(&key) && o.hits.is_empty() && { o.lit = None; true }).unwrap_or(false) {
            rebuild();
        }
    });
}

fn line_of(event: &str) -> Option<String> {
    with(|o| o.lines.iter().find(|(_, l)| matches!(&**l, Line::Message(m) if m.event.as_deref() == Some(event))).map(|(k, _)| k.clone())).flatten()
}

/// Goes to a message by its number on the server, loading what's before it.
pub fn seek(event: &str) {
    if let Some(k) = line_of(event) {
        show_line(&k);
        return;
    }
    with(|o| o.seek = Some((event.to_string(), 12)));
    near_top();
}

fn go_on_seeking() {
    let Some((event, left)) = with(|o| o.seek.clone()).flatten() else { return };
    if let Some(k) = line_of(&event) {
        with(|o| o.seek = None);
        show_line(&k);
        return;
    }
    let (more, asking) = with(|o| (o.more, o.asking)).unwrap_or((false, false));
    if asking {
        return;
    }
    if left == 0 || !more {
        with(|o| o.seek = None);
        toast::say("That message is further back than Tubcal has looked.");
        return;
    }
    with(|o| {
        o.seek = Some((event, left - 1));
        o.shown = o.lines.len();
    });
    near_top();
}

pub fn typing_came(id: u64, who: Vec<String>) {
    if !is(id) {
        return;
    }
    let words = match who.as_slice() {
        [] => String::new(),
        [a] => format!("{a} is writing…"),
        [a, b] => format!("{a} and {b} are writing…"),
        _ => "Several people are writing…".into(),
    };
    t().set_typing(ss(words));
}

// ── one message ──────────────────────────────────────────────────────────────

fn message_of(key: &str) -> Option<Message> {
    with(|o| {
        o.lines.iter().find(|(k, _)| k == key).and_then(|(_, l)| match &**l {
            Line::Message(m) => Some((**m).clone()),
            _ => None,
        })
    })
    .flatten()
}

/// Your last message that can still be changed.
pub fn last_mine() -> Option<String> {
    with(|o| o.lines.iter().rev().take(60).find(|(_, l)| matches!(&**l, Line::Message(m) if m.can_edit)).map(|(k, _)| k.clone())).flatten()
}

fn told(r: Result<(), String>) {
    if let Err(e) = r {
        toast::bad(&e);
    }
}

pub fn react(key: &str, sign: &str) {
    let (Some(m), Some(id)) = (message_of(key), id()) else { return };
    engine::ask(send::react(id, m.item, sign.to_string()), told);
}

fn words_of(m: &Message) -> Option<String> {
    match &m.body {
        Body::Text { words, .. } => Some(words.text.clone()),
        Body::Picture { caption, .. } | Body::Video { caption, .. } | Body::Sound { caption, .. } | Body::File { caption, .. } => caption.as_ref().map(|c| c.text.clone()),
        _ => None,
    }
}

/// The file in a message: where it is, and what it's called.
fn file_of(m: &Message) -> Option<(String, String)> {
    let named = |full: &str, name: &str, or: &str| Some((full.to_string(), if name.trim().is_empty() { or.to_string() } else { look::safe_name(name) }));
    match &m.body {
        Body::Picture { full, name, .. } => named(full, name, "picture"),
        Body::Video { full, name, .. } => named(full, name, "video.mp4"),
        Body::Voice { full, .. } => named(full, "", &format!("voice {}.ogg", fmt::long_date(m.at))),
        Body::Sound { full, name, .. } => named(full, name, "sound"),
        Body::File { full, name, .. } => named(full, name, "file"),
        _ => None,
    }
}

fn busy(key: &str, on: bool) {
    with(|o| {
        if on { o.busy.insert(key.to_string()) } else { o.busy.remove(key) }
    });
    rebuild();
}

/// Fetches a message's file, then does something with it.
fn fetch(key: &str, then: impl FnOnce(String, Vec<u8>) + 'static) {
    let Some((url, name)) = message_of(key).and_then(|m| file_of(&m)) else { return };
    if with(|o| o.busy.contains(key)).unwrap_or(false) {
        return;
    }
    busy(key, true);
    let key = key.to_string();
    engine::ask(async move { media::bytes(&url).await }, move |r| {
        busy(&key, false);
        match r {
            Ok(b) => then(name, b),
            Err(e) => toast::bad(&e),
        }
    });
}

/// The pictures of the conversation, for turning over in the large view:
/// where each is, its name, and who sent it when.
pub fn pictures() -> Vec<(String, String, String, String)> {
    with(|o| {
        o.lines
            .iter()
            .filter_map(|(k, l)| match &**l {
                Line::Message(m) => match &m.body {
                    Body::Picture { full, name, sticker: false, .. } => Some((k.clone(), full.clone(), name.clone(), format!("{}, {}", m.name, day(m.at).0))),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    })
    .unwrap_or_default()
}

fn link(key: &str, to: &str) {
    if to == text::REVEAL {
        with(|o| o.open_words.insert(key.to_string()));
        rebuild();
        return;
    }
    match find::link(to) {
        Some(find::Link::Person(id)) => return about::person(&id),
        Some(find::Link::Room { address, via, event }) => return seek::go(&address, via, event),
        None => {}
    }
    // a link that says it goes somewhere else is asked about first
    let odd = message_of(key).and_then(|m| match &m.body {
        Body::Text { words, .. } => text::read(words, true, None).odd.into_iter().find(|(h, _)| same_address(h, to)).map(|(_, to)| to),
        _ => None,
    });
    match odd {
        Some(host) => {
            let to = to.to_string();
            toast::offer(&format!("This link really goes to {host}."), "Open it", move || tubcal_core::actions::open_web(&to));
        }
        None => tubcal_core::actions::open_web(to),
    }
}

fn same_address(a: &str, b: &str) -> bool {
    let u = |s: &str| url::Url::parse(s).map(|u| u.to_string()).unwrap_or_else(|_| s.to_string());
    let plain = |s: String| s.replace("%28", "(").replace("%29", ")");
    plain(u(a)) == plain(u(b))
}

// ── finding in it ────────────────────────────────────────────────────────────

fn find_again() {
    let g = t();
    let want = g.get_find().trim().to_lowercase();
    let n = with(|o| {
        o.hits = if want.chars().count() < 2 {
            vec![]
        } else {
            o.lines
                .iter()
                .filter(|(_, l)| match &**l {
                    Line::Message(m) => words_of(m).is_some_and(|w| w.to_lowercase().contains(&want)) || file_of(m).is_some_and(|(_, n)| n.to_lowercase().contains(&want)),
                    _ => false,
                })
                .map(|(k, _)| k.clone())
                .collect()
        };
        o.hit = o.hits.len().saturating_sub(1);
        o.hits.len()
    })
    .unwrap_or(0);
    if n == 0 {
        g.set_find_note(if want.chars().count() < 2 { "".into() } else { "Not in what's loaded".into() });
        with(|o| o.lit = None);
        rebuild();
        return;
    }
    show_hit();
}

fn show_hit() {
    let Some((k, at, n)) = with(|o| o.hits.get(o.hit).map(|k| (k.clone(), o.hit, o.hits.len()))).flatten() else { return };
    t().set_find_note(ss(format!("{} of {n}", at + 1)));
    show_line(&k);
}

// ── voices ───────────────────────────────────────────────────────────────────

fn voice_url(key: &str) -> Option<String> {
    match message_of(key)?.body {
        Body::Voice { full, .. } | Body::Sound { full, .. } => Some(full),
        _ => None,
    }
}

fn play(key: &str) {
    let g = t();
    if g.get_voice() == key && !g.get_voice_busy() {
        if let Some(n) = voice::now() {
            voice::pause(!n.paused);
            if n.paused {
                tubcal_core::shell::sounds("chat");
            }
            return voice_tick();
        }
    }
    let Some(m) = message_of(key) else { return };
    let (url, secs) = match &m.body {
        Body::Voice { full, secs, .. } | Body::Sound { full, secs, .. } => (full.clone(), *secs),
        _ => return,
    };
    voice::stop();
    g.set_voice(ss(key));
    g.set_voice_busy(true);
    g.set_voice_paused(false);
    g.set_voice_at(0.0);
    g.set_voice_text(ss(fmt::length(0.0)));
    let key = key.to_string();
    let from = url.clone();
    engine::ask(async move { media::bytes(&url).await }, move |r| {
        if t().get_voice() != key {
            return;
        }
        t().set_voice_busy(false);
        match r.and_then(|b| voice::play(&from, &b, secs, SPEED.with(|s| s.get()))) {
            Ok(()) => {
                tubcal_core::shell::sounds("chat");
                TICK.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_millis(100), voice_tick));
            }
            Err(e) => {
                t().set_voice("".into());
                toast::bad(&e);
            }
        }
    });
}

pub fn voice_tick() {
    let g = t();
    match voice::now() {
        Some(n) => {
            g.set_voice_at(n.pos as f32);
            g.set_voice_text(ss(fmt::length(n.pos)));
            g.set_voice_paused(n.paused);
            if n.paused {
                TICK.with(|t| t.stop());
            } else if !TICK.with(|t| t.running()) {
                TICK.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_millis(100), voice_tick));
            }
        }
        None => TICK.with(|t| t.stop()),
    }
}

/// It ended. The next voice message under it plays by itself.
pub fn voice_ended(_url: &str, whole: bool) {
    TICK.with(|t| t.stop());
    let was = t().get_voice().to_string();
    t().set_voice("".into());
    if !whole || was.is_empty() {
        return;
    }
    let next = with(|o| {
        let at = o.lines.iter().position(|(k, _)| *k == was)?;
        let (k, l) = o.lines.get(at + 1)?;
        matches!(&**l, Line::Message(m) if matches!(m.body, Body::Voice { .. })).then(|| k.clone())
    })
    .flatten();
    if let Some(k) = next {
        play(&k);
    }
}

fn voice_away() {
    TICK.with(|t| t.stop());
    if !t().get_voice().is_empty() {
        voice::stop();
        t().set_voice("".into());
    }
}

// ── the page's presses ───────────────────────────────────────────────────────

pub fn init() {
    let g = t();
    LINES.with(|m| {
        images::watch_model(m, |r, url, img| {
            let mut hit = false;
            if r.face_url == url {
                r.face = img.clone();
                hit = true;
            }
            if r.picture_url == url {
                r.picture = img.clone();
                hit = true;
            }
            hit
        });
        g.set_lines(m.clone().into());
    });
    g.set_quick(model_rc(["👍", "❤️", "😂", "😮", "😢", "🙏"].map(SharedString::from).to_vec()));
    g.on_near_top(near_top);
    g.on_moved(|| {
        let g = t();
        if g.get_up() <= 40.0 {
            g.set_below(0);
            read();
        }
    });
    g.on_to_bottom(to_bottom);
    g.on_link(|k, to| link(&k, &to));
    g.on_reply(|k| {
        if let Some(m) = message_of(&k)
            && let Some(e) = m.event.clone()
        {
            write::reply(e, if m.mine { "yourself".into() } else { m.name.clone() }, said_short(&m));
        }
    });
    g.on_edit(|k| edit(&k));
    g.on_react(|k, s| react(&k, &s));
    g.on_remove(|k| {
        let (Some(m), Some(id)) = (message_of(&k), id()) else { return };
        toast::offer("Delete this message for everyone?", "Delete it", move || {
            engine::ask(send::take_back(id, m.item), told);
        });
    });
    g.on_copy(|k| {
        if let Some(w) = message_of(&k).and_then(|m| words_of(&m)) {
            tubcal_core::actions::copy(&w);
            toast::say("Copied.");
        }
    });
    g.on_again(|k| {
        if let (Some(m), Some(id)) = (message_of(&k), id()) {
            engine::ask(send::again(id, m.item), told);
        }
    });
    g.on_drop(|k| {
        if let (Some(m), Some(id)) = (message_of(&k), id()) {
            engine::ask(send::drop_it(id, m.item), told);
        }
    });
    g.on_open_letter(|k| {
        if let Some(m) = message_of(&k) {
            letters::open(m);
        }
    });
    g.on_quote(|k| {
        if let Some(q) = message_of(&k).and_then(|m| m.reply) {
            seek(&q.event);
        }
    });
    g.on_vote(|k, a| {
        let (Some(m), Some(id)) = (message_of(&k), id()) else { return };
        let (Body::Poll { answers, many, .. }, Some(poll)) = (&m.body, m.event.clone()) else { return };
        let mut mine: Vec<String> = answers.iter().filter(|x| x.mine).map(|x| x.id.clone()).collect();
        let a = a.to_string();
        if let Some(at) = mine.iter().position(|x| *x == a) {
            mine.remove(at);
        } else if *many {
            mine.push(a);
        } else {
            mine = vec![a];
        }
        engine::ask(send::vote(id, poll, mine), told);
    });
    g.on_play(|k| play(&k));
    g.on_seek(|k, f| {
        let g = t();
        let Some(m) = message_of(&k) else { return };
        let secs = match m.body {
            Body::Voice { secs, .. } | Body::Sound { secs, .. } => secs,
            _ => return,
        };
        if g.get_voice() == k && voice_url(&k) == voice::now().map(|n| n.url) {
            voice::seek(f64::from(f) * secs);
            voice_tick();
        } else {
            play(&k);
        }
    });
    g.on_next_speed(|| {
        let v = match SPEED.with(|s| s.get()) {
            v if v < 1.2 => 1.5,
            v if v < 1.7 => 2.0,
            _ => 1.0,
        };
        SPEED.with(|s| s.set(v));
        voice::set_speed(v);
        t().set_voice_speed(ss(format!("{v}×")));
    });
    g.on_look(|k| look::open(&k));
    g.on_open_file(|k| fetch(&k, look::open_bytes));
    g.on_save_file(|k| fetch(&k, look::save_bytes));
    g.on_person(|u| about::person(&u));
    g.on_closed_act(|| {
        let Some(c) = with(|o| o.key.clone()).and_then(|k| list::card(&k)) else { return };
        if let Some(to) = c.moved.clone() {
            seek::go(&to, vec![], None);
        }
    });
    g.on_warning_act(|| {
        let Some((key, account, sure)) = with(|o| (o.key.clone(), o.account.clone(), o.sure)) else { return };
        match list::card(&key).and_then(|c| c.other) {
            Some(u) if sure == "changed" => about::person(&u),
            _ => proof::confirm(&account),
        }
    });
    g.on_open_find(|| t().set_finding(true));
    g.on_close_find(|| {
        let g = t();
        g.set_finding(false);
        g.set_find("".into());
        g.set_find_note("".into());
        with(|o| {
            o.hits.clear();
            o.lit = None;
        });
        rebuild();
        tubcal_core::take_keys();
    });
    g.on_typed_find(find_again);
    g.on_find_step(|by| {
        with(|o| {
            let n = o.hits.len() as i64;
            if n > 0 {
                o.hit = ((o.hit as i64 + i64::from(by)).rem_euclid(n)) as usize;
            }
        });
        show_hit();
    });
    g.on_close(|| nav::replace("chat"));
}

/// A message in one line, for the field's reply and edit bars.
fn said_short(m: &Message) -> String {
    match words_of(m) {
        Some(w) if !w.trim().is_empty() => crate::blocks::cut(&w.split_whitespace().collect::<Vec<_>>().join(" "), 140),
        _ => match &m.body {
            Body::Picture { .. } => "A picture".into(),
            Body::Video { .. } => "A video".into(),
            Body::Voice { .. } => "A voice message".into(),
            Body::Sound { name, .. } | Body::File { name, .. } => name.clone(),
            Body::Poll { question, .. } => question.clone(),
            Body::Place { .. } => "A place".into(),
            _ => String::new(),
        },
    }
}

pub fn edit(key: &str) {
    if let Some(m) = message_of(key).filter(|m| m.can_edit)
        && let Some(w) = words_of(&m)
    {
        let short = said_short(&m);
        write::edit(m.item.clone(), w, short);
    }
}

/// Whether a room rings for everything, for the details beside it.
pub fn ring_word(r: Ring) -> &'static str {
    match r {
        Ring::All => "all",
        Ring::Mentions => "mentions",
        Ring::Never => "never",
    }
}

#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
    let last = with(|o| o.lines.iter().rev().filter(|(_, l)| matches!(&**l, Line::Message(_))).nth(rest.parse().unwrap_or(0)).map(|(k, _)| k.clone())).flatten();
    let Some(k) = last.map(ss) else { return eprintln!("chat: no such line") };
    let g = t();
    match what {
        "reply" => g.invoke_reply(k),
        "edit" => g.invoke_edit(k),
        "react" => g.invoke_react(k, "👍".into()),
        "look" => g.invoke_look(k),
        "play" => g.invoke_play(k),
        "remove" => g.invoke_remove(k),
        "open" => g.invoke_open_file(k),
        "again" => g.invoke_again(k),
        "quote" => g.invoke_quote(k),
        "print" => {
            let m = with(|o| o.lines.iter().rev().take(12).map(|(k, l)| format!("{k}: {l:?}")).collect::<Vec<_>>()).unwrap_or_default();
            for l in m.iter().rev() {
                eprintln!("chat: {}", l.chars().take(400).collect::<String>());
            }
        }
        _ => eprintln!("chat: line {arg}?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk_ui::timeline::TimelineEventItemId;

    fn msg(who: &str, at: i64) -> Arc<Line> {
        Arc::new(Line::Message(Box::new(Message {
            item: TimelineEventItemId::TransactionId("t".into()),
            event: Some(format!("${who}{at}")),
            sender: who.into(),
            name: who.into(),
            avatar: None,
            mine: false,
            at,
            body: Body::Text { words: Words { text: "a".into(), html: None }, emote: false, notice: false, emoji: false },
            reply: None,
            reactions: vec![],
            edited: false,
            state: Sending::Sent,
            shield: None,
            readers: vec![],
            can_edit: false,
            can_reply: true,
            loud: false,
            letter: None,
        })))
    }
    fn note(who: &str, words: &str) -> Arc<Line> {
        Arc::new(Line::Note { who: who.into(), mine: who == "me", words: words.into() })
    }
    fn open_with(l: Vec<Arc<Line>>) -> Open {
        Open {
            key: "a|!r".into(),
            account: "a".into(),
            room: "!r".into(),
            id: 1,
            lines: l.into_iter().enumerate().map(|(i, l)| (format!("k{i}"), l)).collect(),
            more: false,
            asking: false,
            shown: PAGE,
            plan: vec![],
            open_words: HashSet::new(),
            lit: None,
            hits: vec![],
            hit: 0,
            may: Default::default(),
            sure: "",
            held: false,
            seek: None,
            read_at: None,
            connecting: false,
            busy: HashSet::new(),
        }
    }

    #[test]
    fn a_stretch_by_one_person_is_one_stretch() {
        let p = plan(&open_with(vec![Arc::new(Line::Day(0)), msg("a", 0), msg("a", 60), msg("b", 70), msg("a", 80), msg("a", 80 + STRETCH + 1)]), true);
        let f: Vec<(bool, bool)> = p[1..].iter().map(|p| (p.first, p.last)).collect();
        assert_eq!(f, [(true, false), (false, true), (true, true), (true, true), (true, true)]);
    }

    #[test]
    fn joins_fold_into_one_line_and_empty_days_go() {
        let day = |n| Arc::new(Line::Day(n));
        let said = |l: Vec<Arc<Line>>| super::note(&plan(&open_with(l), true)[0]);
        let p = plan(&open_with(vec![day(0), day(9), note("Ann", "joined"), note("Ben", "joined"), msg("a", 0), day(99)]), true);
        assert_eq!(p.len(), 3);
        assert_eq!(super::note(&p[1]), "Ann and Ben joined");
        assert_eq!(said(["Ann", "Ben", "Cy", "Di"].map(|n| note(n, "joined")).to_vec()), "Ann, Ben and 2 more joined");
        let start = ["started this conversation", "joined", "changed who can join", "turned on encryption", "invited Ann"].map(|w| note("me", w));
        assert_eq!(said(start.into_iter().chain([note("Ann", "joined")]).collect()), "You started this conversation and invited Ann · Ann joined");
        let guests = ["started this conversation", "joined", "invited Ann", "invited Ben", "invited Cy"].map(|w| note("me", w));
        assert_eq!(said(guests.to_vec()), "You started this conversation and invited Ann, Ben and Cy");
        assert_eq!(said(vec![note("me", "is now called M"), note("me", "changed their picture")]), "You are now called M and changed your picture");
        assert_eq!(said(vec![note("A", "joined"), note("B", "left"), note("C", "left"), note("D", "joined")]), "A joined · B left · and 2 more");
    }

    #[test]
    fn only_a_page_of_a_long_conversation_is_drawn() {
        let p = plan(&open_with((0..500).map(|i| msg("a", i)).collect()), false);
        assert_eq!(p.len(), PAGE);
        assert_eq!(p.last().unwrap().key, "k499");
    }

    #[test]
    fn pictures_keep_their_shape() {
        assert_eq!(fit(4000, 3000, 380.0, 330.0), (380.0, 285.0));
        assert_eq!(fit(100, 50, 380.0, 330.0), (100.0, 50.0));
        assert_eq!(fit(0, 0, 380.0, 330.0), (260.0, 180.0));
        let (w, h) = fit(20, 4000, 380.0, 330.0);
        assert!(w >= 56.0 && h <= 330.0);
    }

    #[test]
    fn who_reacted_and_what_a_file_is() {
        let l: Vec<String> = ["A", "B", "C", "D"].map(String::from).to_vec();
        assert_eq!(names(&l[..2]), "A and B");
        assert_eq!(names(&l[..3]), "A, B and C");
        assert_eq!(names(&l), "A, B and 2 more");
        assert_eq!(kind_words("a b.pdf", "application/pdf", 2048), "PDF · 2 KB");
        assert_eq!(kind_words("noext", "image/png", 0), "PNG");
        assert!(same_address("https://a.org/x_(b)", "https://a.org/x_%28b%29"));
    }

    #[test]
    fn the_weekday_is_the_right_kanji() {
        // Tuesday 22 December 2026, noon
        assert_eq!(day(1797940800).1, "火");
    }
}

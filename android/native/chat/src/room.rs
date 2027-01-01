//! The accounts, the list and what's told: what the desktop keeps beside its window.
//! News comes from any thread, so it sits behind locks here.

use crate::bridge::{self, Answer, s, yes};
use crate::chat::gather::{self, key, order, wanted};
use crate::here;
use crate::matrix::engine::{self, Event, Line_, Notice, Rules};
use crate::matrix::letters::Letter;
use crate::matrix::rooms::{Card, Going, Ring, Space};
use crate::matrix::verify::{Check, Stage};
use crate::matrix::{account, calls, media, send, vault};
use crate::{show, talk};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct Here {
    cards: HashMap<String, Vec<Card>>,
    spaces: HashMap<String, Vec<Space>>,
    /// The calls that go on, by account. A phone only says so: it can't be in one yet.
    calls: HashMap<String, Vec<calls::Going>>,
    check: Option<Check>,
    /// What's been written and not sent, by conversation.
    drafts: HashMap<String, String>,
    /// Your own pictures, once they've been asked for.
    faces: HashMap<String, Option<String>>,
}

static HERE: LazyLock<Mutex<Here>> = LazyLock::new(Default::default);

fn h() -> MutexGuard<'static, Here> {
    HERE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The choices that aren't the engine's.
#[derive(Clone)]
pub struct Choices {
    pub notify: String,
    pub notify_words: bool,
    pub look: String,
    /// Accounts whose reminder about a recovery key was put away.
    pub later: Vec<String>,
}

static CHOICES: RwLock<Option<Choices>> = RwLock::new(None);

pub fn chosen() -> Choices {
    CHOICES.read().ok().and_then(|c| c.clone()).unwrap_or(Choices { notify: "all".into(), notify_words: false, look: "auto".into(), later: vec![] })
}

pub fn choices(a: &Value) -> Answer {
    // what isn't said stays the careful way
    let strict = a["strict"].as_bool().unwrap_or(true);
    let strip = a["strip"].as_bool().unwrap_or(true);
    let was = engine::rules();
    let rules = Rules { receipts: yes(a, "receipts"), typing: yes(a, "typing"), strict, strip, invite_pictures: yes(a, "invite_pictures") };
    engine::set_rules(rules);
    if let Ok(mut c) = CHOICES.write() {
        *c = Some(Choices { notify: s(a, "notify").into(), notify_words: yes(a, "notify_words"), look: s(a, "look").into(), later: crate::all(a, "later") });
    }
    talk::relook();
    // who gets the keys is set as an account starts
    Ok(json!({ "restart": was.strict != rules.strict && !engine::lives().is_empty() }))
}

pub fn browse(url: &str) {
    bridge::tell(json!({ "what": "web", "url": url }));
}

fn told(what: &str) {
    bridge::tell(json!({ "what": what }));
}

pub fn on_event(e: Event) {
    match e {
        Event::Accounts => {
            let ids: HashSet<String> = vault::accounts().into_iter().map(|a| a.id).collect();
            let mut x = h();
            x.cards.retain(|k, _| ids.contains(k));
            x.spaces.retain(|k, _| ids.contains(k));
            x.faces.retain(|k, _| ids.contains(k));
            x.calls.retain(|k, _| ids.contains(k));
            drop(x);
            told("accounts");
        }
        Event::Rooms(a, cards) => {
            h().cards.insert(a, cards);
            talk::card_came();
            told("list");
        }
        Event::Spaces(a, l) => {
            h().spaces.insert(a, l);
            told("list");
        }
        Event::Calls(a, l) => {
            h().calls.insert(a, l);
            talk::card_came();
            told("list");
        }
        Event::Ring(r) => rang(r),
        Event::Quiet(_) => {}
        Event::Lines { talk, lines, more, loading } => talk::came(talk, lines, more, loading),
        Event::Typing { talk, names } => talk::typing(talk, &names),
        Event::Ripple { talk, mine } => {
            if talk::is(talk) {
                bridge::tell(json!({ "what": "ripple", "mine": mine }));
            }
        }
        Event::Verify(c) => {
            h().check = c;
            told("check");
        }
        Event::Identities(_) => {
            talk::card_came();
            told("identities");
        }
        Event::Notice(n) => notice(n),
        Event::Letters(l) => bridge::tell(json!({ "what": "letters", "all": l.iter().map(letter).collect::<Vec<_>>() })),
        Event::Unsent { account, room, why, .. } => bridge::tell(json!({ "what": "unsent", "key": key(&account, &room), "why": here(&why) })),
        Event::Say(w) => bridge::tell(json!({ "what": "say", "words": here(&w) })),
    }
}

pub fn letter(l: &Letter) -> Value {
    json!({ "key": key(&l.account, &l.room), "who": l.sender, "name": l.name, "mine": l.mine, "at": l.at, "body": l.body })
}

/// Who's in the call that goes on in a conversation.
pub fn in_call(k: &str) -> String {
    let Some((a, r)) = gather::split(k) else { return String::new() };
    let me = engine::live(&a).map(|l| l.user.to_string()).unwrap_or_default();
    let x = h();
    let Some(g) = x.calls.get(&a).and_then(|l| l.iter().find(|g| g.room == r)) else { return String::new() };
    let names: Vec<String> = g.people.iter().filter(|p| p.id != me).map(|p| p.name.clone()).collect();
    gather::in_call(&names, g.elsewhere)
}

/// Somebody calls: it's told of like a message, whatever its words may show.
fn rang(r: calls::Ring) {
    if chosen().notify == "none" {
        return;
    }
    let words = match (r.direct, r.video) {
        (true, false) => "Is calling you. Answer on your computer.",
        (true, true) => "Is calling you, with video. Answer on your computer.",
        _ => "Started a call. Join it on your computer.",
    };
    let me = whose(&r.account).map(|m| format!(" · {m}")).unwrap_or_default();
    let title = if r.direct { format!("{}{me}", r.who.name) } else { format!("{} · {}{me}", r.who.name, r.room_name) };
    bridge::tell(json!({ "what": "notice", "key": key(&r.account, &r.room), "title": title, "words": words, "who": r.who.name, "direct": r.direct, "invite": false, "room": r.room_name, "shown": true }));
}

fn notice(n: Notice) {
    let p = chosen();
    let k = key(&n.account, &n.room);
    let named = card(&k).is_some_and(|c| c.mentions > 0);
    if p.notify == "none" || (p.notify == "people" && !n.direct && !named && !n.invite) {
        return;
    }
    let (title, body) = gather::notice(&n, p.notify_words);
    let title = match whose(&n.account) {
        Some(me) => format!("{title} · {me}"),
        None => title,
    };
    bridge::tell(json!({ "what": "notice", "key": k, "title": title, "words": body, "who": n.who, "direct": n.direct, "invite": n.invite, "room": n.room_name, "shown": p.notify_words }));
}

// ── life ─────────────────────────────────────────────────────────────────────

/// Opens the vault and starts who's in it. They come up by themselves.
pub fn begin() -> Answer {
    Ok(match vault::open() {
        vault::Found::Open => {
            if !vault::accounts().is_empty() {
                engine::go(account::start_all());
            }
            json!({ "trouble": "" })
        }
        vault::Found::Shut => json!({ "trouble": "These chats are locked with a passphrase, which Tubcal for Android doesn’t support." }),
        vault::Found::Trouble(e) => json!({ "trouble": here(&e) }),
    })
}

pub fn since(at: i64) -> Answer {
    engine::set_news_from(UNIX_EPOCH + Duration::from_secs(at.max(0) as u64));
    Ok(Value::Null)
}

/// Waits until every account has heard from its server, or the time is up. A moment
/// more, for a message whose key comes behind it.
pub async fn caught(secs: u64) -> bool {
    let until = tokio::time::Instant::now() + Duration::from_secs(secs);
    let mut calm = 0;
    let mut was = 0u64;
    while tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let known = vault::accounts();
        let lives = engine::lives();
        let up = known.iter().all(|a| account::why(&a.id).is_some() || lives.iter().any(|l| l.id == a.id && matches!(l.line(), Line_::Running | Line_::SignedOut)));
        let sum = h().cards.values().flatten().map(|c| (c.at as u64).wrapping_mul(31).wrapping_add(c.unread)).fold(0u64, u64::wrapping_add);
        calm = if up && sum == was { calm + 1 } else { 0 };
        was = sum;
        if calm >= 10 {
            return true;
        }
    }
    false
}

// ── accounts ─────────────────────────────────────────────────────────────────

/// What to call an account, when there's more than one.
pub fn whose(id: &str) -> Option<String> {
    let all = vault::accounts();
    let a = all.iter().find(|a| a.id == id).filter(|_| all.len() > 1)?;
    let name = |a: &vault::Account| if a.name.is_empty() { a.user.clone() } else { a.name.clone() };
    let same = all.iter().filter(|b| name(b) == name(a)).count() > 1;
    Some(if same { a.user.clone() } else { name(a) })
}

fn flag(m: &Mutex<&'static str>) -> &'static str {
    m.lock().map(|v| *v).unwrap_or("")
}

pub fn accounts() -> Answer {
    let all = vault::accounts();
    let many = all.len() > 1;
    let later = chosen().later;
    let (mut rows, mut sign, mut confirm, mut bare) = (vec![], None, None, None);
    for a in &all {
        let l = engine::live(&a.id);
        let (state, bad) = match (&l, account::why(&a.id)) {
            (None, Some(e)) => (here(&e), true),
            (None, None) => ("Opening…".to_string(), false),
            (Some(l), _) => match l.line() {
                Line_::Starting => ("Connecting…".into(), false),
                Line_::Running => (String::new(), false),
                Line_::Offline => ("No connection. Reconnecting…".into(), false),
                Line_::SignedOut => ("Signed out by the server".into(), true),
            },
        };
        let out = l.as_ref().is_some_and(|l| l.line() == Line_::SignedOut);
        let face = h().faces.get(&a.id).cloned();
        if let (None, Some(l)) = (&face, &l) {
            let (id, c) = (a.id.clone(), l.client.clone());
            h().faces.insert(id.clone(), None);
            engine::go(async move {
                if let Some(u) = c.account().get_avatar_url().await.ok().flatten() {
                    h().faces.insert(id, Some(u.to_string()));
                    told("accounts");
                }
            });
        }
        let waits = l.as_ref().is_some_and(|l| flag(&l.verified) == "no");
        let recovery = l.as_ref().map(|l| flag(&l.recovery)).unwrap_or("");
        let of = if many { format!("{}: ", a.user) } else { String::new() };
        if out {
            sign.get_or_insert(json!({ "kind": "sign", "account": a.id, "user": a.user, "words": format!("{of}the server ended this session."), "act": "Sign in again" }));
        } else if waits && !bad {
            confirm.get_or_insert(json!({ "kind": "confirm", "account": a.id, "words": format!("{of}confirm this phone to read earlier encrypted messages."), "act": "Confirm" }));
        } else if recovery == "off" && !bad && !later.contains(&a.id) {
            bare.get_or_insert(json!({ "kind": "recovery", "account": a.id, "words": format!("{of}without a recovery key, you lose your encrypted messages if you lose this phone."), "act": "Create a key" }));
        }
        let home = url::Url::parse(&a.homeserver).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
        rows.push(json!({
            "id": a.id, "user": a.user, "name": if a.name.is_empty() { &a.user } else { &a.name }, "home": home,
            "face": show::face(&a.id, face.flatten().as_deref()), "state": state, "bad": bad, "out": out, "waits": waits,
            "confirmed": l.as_ref().is_some_and(|l| flag(&l.verified) == "yes"), "recovery": recovery,
        }));
    }
    let mut banner = sign.or(confirm).or(bare).unwrap_or(Value::Null);
    if let Some(w) = banner["words"].as_str().filter(|_| !many) {
        let w = format!("{}{}", w[..1].to_uppercase(), &w[1..]);
        banner["words"] = w.into();
    }
    Ok(json!({ "all": rows, "banner": banner }))
}

// ── the list ─────────────────────────────────────────────────────────────────

pub fn cards() -> Vec<Card> {
    h().cards.values().flatten().cloned().collect()
}

pub fn card(k: &str) -> Option<Card> {
    let (a, r) = gather::split(k)?;
    h().cards.get(&a)?.iter().find(|c| c.id == r).cloned()
}

pub fn count() -> u64 {
    h().cards.values().flatten().map(|c| if c.invite.is_some() { 1 } else { gather::loud(c) }).sum()
}

pub fn ring_word(r: Ring) -> &'static str {
    match r {
        Ring::All => "all",
        Ring::Mentions => "mentions",
        Ring::Never => "never",
    }
}

fn row(c: &Card, x: &Here) -> Value {
    let k = key(&c.account, &c.id);
    let (who, words) = gather::newest(c);
    let draft = x.drafts.get(&k);
    let calling = x.calls.get(&c.account).is_some_and(|l| l.iter().any(|g| g.room == c.id));
    json!({
        "key": k, "name": c.name, "face": show::face(&c.account, c.avatar.as_deref()), "crest": show::crest_of(c),
        "who": who, "words": draft.unwrap_or(&words), "draft": draft.is_some(), "when": gather::when(c.at), "at": c.at,
        "unread": c.unread, "mentions": c.mentions, "loud": gather::loud(c), "new": gather::is_new(c), "marked": c.marked,
        "pinned": c.favourite, "low": c.low, "ring": ring_word(c.ring), "direct": c.direct, "encrypted": c.encrypted,
        "going": match c.going { Going::Here => 0, Going::Sending => 1, Going::Failed => 2 },
        "whose": whose(&c.account).unwrap_or_default(), "people": c.joined, "calling": calling,
    })
}

pub fn asked(c: &Card) -> String {
    c.invite.as_ref().map(|i| gather::asker(c, &i.name, &i.id)).unwrap_or_default()
}

pub fn list(a: &Value) -> Answer {
    let find = s(a, "find").trim().to_lowercase();
    let filter = s(a, "filter");
    let x = h();
    let space = gather::split(s(a, "space"));
    let inside: Option<HashSet<String>> = space.as_ref().and_then(|(ac, id)| x.spaces.get(ac)?.iter().find(|s| s.id == *id)).map(|s| s.rooms.iter().cloned().collect());
    let open = talk::key();
    let mut asks: Vec<&Card> = x.cards.values().flatten().filter(|c| c.invite.is_some()).collect();
    asks.sort_by_key(|c| std::cmp::Reverse(c.at));
    let mut l: Vec<&Card> = x
        .cards
        .iter()
        .filter(|(ac, _)| inside.is_none() || space.as_ref().is_some_and(|s| s.0 == **ac) || !find.is_empty())
        .flat_map(|(_, l)| l)
        .filter(|c| c.invite.is_none() && wanted(c, filter, &find, inside.as_ref(), open.as_deref()))
        .collect();
    l.sort_by(|a, b| order(a, b));
    let known = x.cards.values().flatten().filter(|c| c.invite.is_none() && c.moved.is_none()).count();
    let mut spaces: Vec<Value> = vec![];
    for (ac, l) in &x.spaces {
        for sp in l {
            let new = x.cards.get(ac).map(|l| l.iter().filter(|c| sp.rooms.contains(&c.id)).map(gather::loud).sum::<u64>()).unwrap_or(0);
            spaces.push(json!({ "key": key(ac, &sp.id), "name": sp.name, "face": show::face(ac, sp.avatar.as_deref()), "crest": sp.id, "new": new, "rooms": sp.rooms.len() }));
        }
    }
    spaces.sort_by_key(|s| s["name"].as_str().unwrap_or("").to_lowercase());
    Ok(json!({
        "rows": l.iter().map(|c| row(c, &x)).collect::<Vec<_>>(),
        "asks": asks.iter().map(|c| json!({ "key": key(&c.account, &c.id), "name": c.name, "face": show::face(&c.account, c.avatar.as_deref()), "crest": show::crest_of(c), "words": asked(c), "topic": c.topic, "direct": c.direct, "space": c.space, "whose": whose(&c.account).unwrap_or_default() })).collect::<Vec<_>>(),
        "spaces": spaces, "known": known,
        "unread": x.cards.values().flatten().filter(|c| c.invite.is_none() && c.moved.is_none() && gather::is_new(c)).count(),
        "came": x.cards.len(),
    }))
}

/// Everybody you have an encrypted conversation of two with: for a game.
pub fn friends() -> Value {
    let mut all: Vec<Card> = cards().into_iter().filter(|c| c.direct && c.encrypted && c.invite.is_none() && c.moved.is_none() && c.joined == 2).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    Value::from(all.into_iter().filter_map(|c| Some(json!({ "key": key(&c.account, &c.id), "who": c.other.clone()?, "name": c.name, "face": show::face(&c.account, c.avatar.as_deref()) }))).collect::<Vec<_>>())
}

/// What a conversation's page says over its lines.
pub fn head(k: &str) -> Answer {
    let Some(c) = card(k) else {
        let up = gather::split(k).is_some_and(|(a, _)| engine::live(&a).is_some_and(|l| matches!(l.line(), Line_::Running)));
        return Ok(json!({ "gone": up }));
    };
    Ok(talk::head(&c))
}

pub fn keep(k: &str, text: &str, reply: Option<String>) -> Answer {
    let Some((a, r)) = gather::split(k) else { return Ok(Value::Null) };
    {
        let mut x = h();
        if text.trim().is_empty() { x.drafts.remove(k) } else { x.drafts.insert(k.into(), text.split_whitespace().collect::<Vec<_>>().join(" ")) };
    }
    told("list");
    crate::done(crate::wait(send::keep_draft(a, r, text.into(), reply)))
}

pub fn drafted(k: &str, text: &str) {
    if !text.trim().is_empty() {
        h().drafts.insert(k.into(), text.split_whitespace().collect::<Vec<_>>().join(" "));
    }
}

/// Just after Tubcal was started for a notice's button, its accounts are still coming up.
async fn up(account: &str) {
    for _ in 0..20 {
        if engine::live(account).is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Read without opening it: a notice's own button.
pub async fn seen(account: String, room: String) -> Result<(), String> {
    use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
    use matrix_sdk_ui::timeline::RoomExt;
    up(&account).await;
    let r = engine::need(&account)?.room(&room)?;
    let t = r.timeline().await.map_err(|e| engine::short(&e.to_string()))?;
    let kind = if engine::rules().receipts { ReceiptType::Read } else { ReceiptType::ReadPrivate };
    t.mark_as_read(kind).await.map_err(|e| engine::short(&e.to_string()))?;
    if r.is_marked_unread() {
        r.set_unread_flag(false).await.map_err(|e| engine::short(&e.to_string()))?;
    }
    Ok(())
}

/// Sends words to a conversation that isn't open, and stays until they've gone, or a
/// few seconds: with the window closed nothing else keeps Tubcal awake for it.
pub async fn write(account: String, room: String, text: String) -> Result<(), String> {
    up(&account).await;
    let k = key(&account, &room);
    crate::kept::write(account, room, text).await?;
    for _ in 0..12 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        match card(&k).map(|c| c.going) {
            Some(Going::Failed) => return Err("It couldn’t be sent.".into()),
            Some(Going::Here) => return Ok(()),
            _ => {}
        }
    }
    Ok(())
}

// ── a check that's going on ──────────────────────────────────────────────────

pub fn check() -> Answer {
    Ok(match h().check.as_ref() {
        None => Value::Null,
        Some(c) => json!({
            "account": c.account, "user": c.user, "name": c.name, "own": c.own,
            "stage": match c.stage { Stage::Asked => "ask", Stage::Waiting => "wait", Stage::Compare => "compare", Stage::Confirmed => "confirmed", Stage::Done => "done", Stage::Ended => "ended" },
            "signs": c.emoji.iter().map(|(s, n)| json!({ "sign": s, "name": n })).collect::<Vec<_>>(),
            "why": if c.why.is_empty() { "It was cancelled or took too long. You can start again.".to_string() } else { here(&c.why) },
        }),
    })
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn picture_of(account: &str, mxc: Option<&str>) -> String {
    mxc.map(|m| media::face(account, m)).unwrap_or_default()
}

//! Games straight between two computers, over iroh: an encrypted connection
//! between two keys, found through iroh's public relays, which pass it on when
//! the two can't reach each other directly and can't read it.
//!
//! An invitation is a code. Both sides make a key out of it: the host waits
//! behind that key's door, the friend knocks on it and proves they know the code.
//! There the two learn each other's lasting keys, and the door closes. From then
//! on they find each other by those, whenever both have Tubcal open.
//!
//! What's kept is looked at and changed on the interface's thread only; the
//! tasks here ask it (`net::on_ui`).

use super::net::{go, on_ui};
use super::{came, invited, sit_down};
use crate::chess::game::{Foe, Game, How, Over};
use crate::chess::letter::{self, LETTER_MAX, Letter, News};
use crate::chess::{keep, table};
use crate::room;
use iroh::endpoint::{Connection, presets};
use iroh::{Endpoint, EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tubcal_core::{fmt, local, toast};

const PLAY: &[u8] = b"tubcal/games/1";
const DOOR: &[u8] = b"tubcal/games/door/1";
/// Letters and digits that can't be taken for one another (Crockford's).
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// How long after its end a game's friend is still a call away.
pub const REMEMBERED: i64 = 24 * 3600;
/// How long a game nobody touches keeps the line open.
const PATIENCE: i64 = 60 * 86_400;
const HURRY: Duration = Duration::from_secs(20);
/// A letter is small, and answered at once.
const ANSWER: Duration = Duration::from_secs(8);

// ── the code ─────────────────────────────────────────────────────────────────

/// Sixteen signs, eighty bits: nobody guesses it.
pub fn new_code() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system's random numbers");
    let s: Vec<char> = b.iter().map(|b| ALPHABET[usize::from(*b) % 32] as char).collect();
    s.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// A code as somebody typed it: small letters, spaces, an O for a zero.
pub fn tidy(typed: &str) -> Option<String> {
    let mut out = vec![];
    for c in typed.chars() {
        let c = match c.to_ascii_uppercase() {
            ' ' | '-' | '\u{2010}'..='\u{2015}' | '\u{a0}' | '\n' | '\r' | '\t' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
            return None;
        }
        out.push(c);
    }
    (out.len() == 16).then(|| out.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

fn door_key(code: &str) -> SecretKey {
    let mut h = Sha256::new();
    h.update(b"tubcal games door 1\n");
    h.update(code.as_bytes());
    SecretKey::from_bytes(&h.finalize().into())
}

/// Says that whoever has this key knows the code. Good for this door only.
fn proof(code: &str, joiner: &EndpointId, door: &EndpointId) -> String {
    let mut h = Sha256::new();
    h.update(b"tubcal games knock 1\n");
    h.update(code.as_bytes());
    h.update(joiner.as_bytes());
    h.update(door.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Serialize, Deserialize)]
struct Knock {
    v: u32,
    proof: String,
}

#[derive(Serialize, Deserialize)]
struct Welcome {
    /// The host's lasting key.
    peer: String,
    letter: Letter,
}

// ── this side's key ──────────────────────────────────────────────────────────

/// Your lasting key, made for the first game with a code.
fn my_key() -> Result<SecretKey, String> {
    let path = keep::folder().join("key");
    if let Ok(b) = std::fs::read(&path)
        && let Ok(b) = <[u8; 32]>::try_from(b.as_slice())
    {
        return Ok(SecretKey::from_bytes(&b));
    }
    let k = SecretKey::generate();
    local::write_private(&path, &k.to_bytes(), true).map_err(|e| format!("A key for it couldn’t be kept: {e}"))?;
    Ok(k)
}

// ── what goes on ─────────────────────────────────────────────────────────────

#[derive(Default)]
struct Lines {
    /// Our end, while a game needs one.
    end: Option<Endpoint>,
    run: Option<JoinHandle<()>>,
    /// Who we look for, and how to hurry it.
    calls: HashMap<EndpointId, (JoinHandle<()>, Arc<Notify>)>,
    /// Open connections. There can be two with one friend: both called at once.
    open: HashMap<EndpointId, Vec<Connection>>,
    /// The doors that stand open, by code.
    doors: HashMap<String, JoinHandle<()>>,
}

static LINES: LazyLock<Mutex<Lines>> = LazyLock::new(Default::default);

fn lines<T>(f: impl FnOnce(&mut Lines) -> T) -> T {
    f(&mut LINES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn peer_id(s: &str) -> Option<EndpointId> {
    s.parse().ok()
}

fn live(peer: &EndpointId) -> Option<Connection> {
    lines(|l| l.open.get(peer).and_then(|v| v.iter().rev().find(|c| c.close_reason().is_none()).cloned()))
}

pub fn is_here(peer: &str) -> bool {
    peer_id(peer).is_some_and(|p| live(&p).is_some())
}

/// Whether a game still needs the line.
fn needs(g: &Game, now: i64) -> bool {
    match g.over {
        None => now - g.at < PATIENCE,
        Some(_) => now - g.at < REMEMBERED || (g.tie.reached < g.tie.sent && now - g.at < 14 * 86_400),
    }
}

/// Opens and closes lines and doors to what the games need now.
pub fn settle() {
    let now = fmt::now();
    let (mut peers, mut codes) = (HashSet::new(), vec![]);
    keep::with(|k| {
        for g in &k.games {
            let Foe::Code { peer, code } = &g.foe else { continue };
            if !needs(g, now) {
                continue;
            }
            if let Some(p) = peer_id(peer) {
                peers.insert(p);
            }
            if g.waiting() && !code.is_empty() {
                codes.push((code.clone(), g.id.clone()));
            }
        }
    });
    if peers.is_empty() && codes.is_empty() {
        close_all();
        return;
    }
    let key = match my_key() {
        Ok(k) => k,
        Err(e) => {
            toast::bad(&e);
            return;
        }
    };
    lines(|l| {
        if l.run.as_ref().is_none_or(|r| r.is_finished()) {
            l.run = Some(go(answer_calls(key)));
        }
        l.calls.retain(|p, (task, _)| peers.contains(p) || {
            task.abort();
            false
        });
        for p in peers {
            l.calls.entry(p).or_insert_with(|| {
                let hurry = Arc::new(Notify::new());
                (go(call(p, hurry.clone())), hurry)
            });
        }
        l.doors.retain(|c, task| codes.iter().any(|x| x.0 == *c) && !task.is_finished() || {
            task.abort();
            false
        });
        for (code, id) in codes {
            l.doors.entry(code.clone()).or_insert_with(|| go(hold_door(code, id)));
        }
    });
}

/// After what's being done now is kept.
pub fn settle_soon() {
    slint::Timer::single_shot(Duration::from_millis(50), settle);
}

/// The phone goes to sleep. `settle` opens what's needed again.
#[cfg(phone)]
pub fn rest() {
    close_all();
}

fn close_all() {
    let end = lines(|l| {
        for (_, (t, _)) in l.calls.drain() {
            t.abort();
        }
        for (_, t) in l.doors.drain() {
            t.abort();
        }
        if let Some(r) = l.run.take() {
            r.abort();
        }
        l.open.clear();
        l.end.take()
    });
    if let Some(e) = end {
        go(async move { e.close().await });
    }
}

/// Tubcal is closing: the friend sees you leave at once.
pub fn shutdown() {
    let end = lines(|l| {
        for (_, (t, _)) in l.calls.drain() {
            t.abort();
        }
        for c in l.open.drain().flat_map(|(_, v)| v) {
            c.close(0u32.into(), b"bye");
        }
        l.end.take()
    });
    // the goodbye needs a moment to leave
    if let Some(e) = end {
        super::net::wait(Duration::from_millis(700), async move { e.close().await });
    }
}

/// Our end of the line, once it's there.
async fn my_end() -> Option<Endpoint> {
    for _ in 0..100 {
        if let Some(e) = lines(|l| l.end.clone()) {
            return Some(e);
        }
        sleep(Duration::from_millis(100)).await;
    }
    None
}

/// Opens our end and takes in who calls.
async fn answer_calls(key: SecretKey) {
    let end = loop {
        match Endpoint::builder(presets::N0).secret_key(key.clone()).alpns(vec![PLAY.to_vec()]).bind().await {
            Ok(e) => break e,
            Err(e) => {
                eprintln!("tubcal: games: no line to friends: {e}");
                sleep(Duration::from_secs(30)).await;
            }
        }
    };
    lines(|l| l.end = Some(end.clone()));
    while let Some(call) = end.accept().await {
        go(async move {
            let Ok(Some(conn)) = timeout(HURRY, async { call.accept().ok()?.await.ok() }).await else { return };
            let who = conn.remote_id();
            let known = on_ui(move || knows(&who)).await.unwrap_or(false);
            if !known {
                conn.close(1u32.into(), b"who are you");
                return;
            }
            hold(conn).await;
        });
    }
}

fn knows(who: &EndpointId) -> bool {
    let who = who.to_string();
    keep::with(|k| k.games.iter().any(|g| matches!(&g.foe, Foe::Code { peer, .. } if *peer == who)))
}

/// Listens on a connection for as long as it lasts.
async fn hold(conn: Connection) {
    let (who, id) = (conn.remote_id(), conn.stable_id());
    lines(|l| {
        l.open.entry(who).or_default().push(conn.clone());
        if let Some((_, hurry)) = l.calls.get(&who) {
            hurry.notify_one();
        }
    });
    let _ = on_ui(table::reseat).await;
    while let Ok((mut tx, mut rx)) = conn.accept_bi().await {
        go(async move {
            let Ok(Ok(b)) = timeout(HURRY, rx.read_to_end(LETTER_MAX)).await else { return };
            let Ok(l) = serde_json::from_slice::<Letter>(&b) else { return };
            let back = on_ui(move || letter_came(&who, &l)).await.flatten();
            let bytes = back.and_then(|l| serde_json::to_vec(&l).ok()).unwrap_or_default();
            if tx.write_all(&bytes).await.is_ok() {
                let _ = tx.finish();
            }
        });
    }
    lines(|l| {
        if let Some(v) = l.open.get_mut(&who) {
            v.retain(|c| c.stable_id() != id && c.close_reason().is_none());
        }
    });
    let _ = on_ui(table::reseat).await;
}

/// Finds a friend and stays with them; when they go, looks for them again,
/// less and less often. Whichever of the two got through, a line that's new
/// begins with everything they may not have heard.
async fn call(who: EndpointId, hurry: Arc<Notify>) {
    let mut wait = 4u64;
    let (mut told, mut heard) = (None, true);
    loop {
        if let Some(c) = live(&who) {
            wait = 4;
            if told != Some(c.stable_id()) {
                told = Some(c.stable_id());
                heard = write_all(&who).await;
            }
            tokio::select! {
                _ = c.closed() => {}
                _ = hurry.notified() => heard = write_all(&who).await,
                _ = sleep(Duration::from_secs(10)), if !heard => heard = write_all(&who).await,
            }
            continue;
        }
        let Some(end) = my_end().await else {
            sleep(Duration::from_secs(5)).await;
            continue;
        };
        let found = {
            let connect = timeout(HURRY, end.connect(who, PLAY));
            tokio::pin!(connect);
            loop {
                tokio::select! {
                    r = &mut connect => break r.ok().and_then(Result::ok),
                    // they may have got through to us meanwhile
                    _ = hurry.notified() => if live(&who).is_some() { break None },
                }
            }
        };
        if let Some(c) = found {
            go(hold(c));
            // `hold` puts it down as open first
            sleep(Duration::from_millis(30)).await;
            continue;
        }
        if live(&who).is_some() {
            continue;
        }
        tokio::select! {
            _ = sleep(Duration::from_secs(wait)) => wait = (wait * 2).min(120),
            _ = hurry.notified() => wait = 4,
        }
    }
}

/// Everything they may not have heard, over the open connection. False: it
/// didn't all get there.
async fn write_all(who: &EndpointId) -> bool {
    let w = *who;
    let letters = on_ui(move || {
        let peer = w.to_string();
        let now = fmt::now();
        keep::with(|k| {
            k.games
                .iter()
                .filter(|g| !g.asked && matches!(&g.foe, Foe::Code { peer: p, .. } if *p == peer) && needs(g, now) && (g.over.is_none() || g.tie.reached < g.tie.sent))
                .map(|g| letter::again(g, &k.name))
                .collect::<Vec<_>>()
        })
    })
    .await
    .unwrap_or_default();
    for l in letters {
        if hand_over(who, l).await.is_none() {
            return false;
        }
    }
    true
}

/// One letter there, and their word on the same game back.
async fn hand_over(who: &EndpointId, l: Letter) -> Option<()> {
    let conn = live(who)?;
    let (id, n) = (l.id.clone(), l.n);
    let Some(back) = exchange(&conn, &l).await else {
        // they went without a word: the next try is on another line
        conn.close(3u32.into(), b"no answer");
        return None;
    };
    let w = *who;
    on_ui(move || {
        // they have it, whether or not they had something to say
        keep::edit(&id, |g| g.tie.reached = g.tie.reached.max(n.min(g.tie.sent)));
        if let Ok(l) = serde_json::from_slice::<Letter>(&back) {
            letter_came(&w, &l);
        }
    })
    .await
}

async fn exchange<T: Serialize>(conn: &Connection, what: &T) -> Option<Vec<u8>> {
    let bytes = serde_json::to_vec(what).ok()?;
    timeout(ANSWER, async {
        let (mut tx, mut rx) = conn.open_bi().await.ok()?;
        tx.write_all(&bytes).await.ok()?;
        tx.finish().ok()?;
        rx.read_to_end(LETTER_MAX + 1024).await.ok()
    })
    .await
    .ok()
    .flatten()
}

/// Something new to tell them about a game.
pub fn push(id: &str) {
    settle();
    let Some(Foe::Code { peer, .. }) = keep::game(id).map(|g| g.foe) else { return };
    let Some(who) = peer_id(&peer) else { return };
    lines(|l| {
        if let Some((_, hurry)) = l.calls.get(&who) {
            hurry.notify_one();
        }
    });
}

/// A letter about a game that isn't kept here any more: sent if they're there.
pub fn post(peer: &str, l: Letter) {
    let Some(who) = peer_id(peer) else { return };
    go(async move {
        if let Some(c) = live(&who) {
            exchange(&c, &l).await;
        }
    });
}

/// A friend's letter; the answer is how the game stands here. On the
/// interface's thread.
fn letter_came(who: &EndpointId, l: &Letter) -> Option<Letter> {
    if !letter::sound(l) {
        return None;
    }
    let who = who.to_string();
    let name = keep::with(|k| k.name.clone());
    match keep::game(&l.id) {
        Some(g) => {
            if !matches!(&g.foe, Foe::Code { peer, .. } if *peer == who) {
                return None;
            }
            let news = came(&l.id, l);
            if news.contains(&News::Joined) {
                // the door has done its work
                keep::edit(&l.id, |g| {
                    if let Foe::Code { code, .. } = &mut g.foe {
                        code.clear();
                    }
                });
                settle_soon();
            }
            // while they wait to hear whether you'd like to, silence is the answer
            keep::game(&l.id).filter(|g| !g.asked).map(|g| letter::again(&g, &name))
        }
        None if keep::is_gone(&l.id) => {
            // turned down, or deleted: they may not have heard
            let mut g = Game::new(l.id.clone(), Foe::Code { peer: who, code: String::new() }, String::new(), !l.white, 0);
            g.over = Some(Over { how: How::Declined, won: None });
            g.tie.sent = l.read + 1;
            g.tie.read = l.n;
            (l.over.is_empty() && l.moves.is_empty()).then(|| letter::again(&g, &name))
        }
        None => {
            let known = keep::with(|k| k.games.iter().find(|g| matches!(&g.foe, Foe::Code { peer, .. } if *peer == who)).map(|g| g.name.clone()))?;
            let name = Some(letter::plain(&l.name)).filter(|n| !n.is_empty()).unwrap_or(known);
            invited(letter::invited(l, Foe::Code { peer: who, code: String::new() }, name, fmt::now())?);
            None
        }
    }
}

// ── the door ─────────────────────────────────────────────────────────────────

/// Waits behind the code's key until the friend sits down.
async fn hold_door(code: String, id: String) {
    let key = door_key(&code);
    let me = key.public();
    let mut wait = 5;
    let end = loop {
        match Endpoint::builder(presets::N0).secret_key(key.clone()).alpns(vec![DOOR.to_vec()]).bind().await {
            Ok(e) => break e,
            Err(e) => {
                eprintln!("tubcal: games: no door for the friend: {e}");
                sleep(Duration::from_secs(wait)).await;
                wait = (wait * 2).min(60);
            }
        }
    };
    while let Some(knock) = end.accept().await {
        let (code, id) = (code.clone(), id.clone());
        // one at a time: a stranger who stands in the door is gone in a moment
        let _ = timeout(HURRY * 2, async move {
            let conn = knock.accept().ok()?.await.ok()?;
            let who = conn.remote_id();
            let (mut tx, mut rx) = conn.accept_bi().await.ok()?;
            let k: Knock = serde_json::from_slice(&rx.read_to_end(1024).await.ok()?).ok()?;
            if k.v != 1 || k.proof != proof(&code, &who, &me) {
                conn.close(1u32.into(), b"not that code");
                return None;
            }
            let w = on_ui(move || let_in(&id, &who)).await.flatten()?;
            tx.write_all(&serde_json::to_vec(&w).ok()?).await.ok()?;
            tx.finish().ok()?;
            // their answer comes the same way
            let (mut tx, mut rx) = conn.accept_bi().await.ok()?;
            let l: Letter = serde_json::from_slice(&rx.read_to_end(LETTER_MAX).await.ok()?).ok()?;
            let back = on_ui(move || letter_came(&who, &l)).await.flatten()?;
            tx.write_all(&serde_json::to_vec(&back).ok()?).await.ok()?;
            tx.finish().ok()?;
            conn.closed().await;
            Some(())
        })
        .await;
    }
}

/// They know the code: the game is with them now.
fn let_in(id: &str, who: &EndpointId) -> Option<Welcome> {
    let me = my_key().ok()?.public().to_string();
    let name = keep::with(|k| k.name.clone());
    let letter = keep::edit(id, |g| {
        let waiting = g.waiting();
        let Foe::Code { peer, code } = &mut g.foe else { return None };
        if !waiting || code.is_empty() {
            return None;
        }
        *peer = who.to_string();
        if g.tie.sent == 0 {
            letter::write(g, &name);
        }
        Some(letter::again(g, &name))
    })
    .flatten()?;
    settle_soon();
    Some(Welcome { peer: me, letter })
}

/// Makes a game that waits for whoever has the code, and says which it is.
pub fn host(white: bool) -> String {
    let g = Game::new(crate::chess::game::new_id(), Foe::Code { peer: String::new(), code: new_code() }, String::new(), white, fmt::now());
    let id = g.id.clone();
    keep::put(g);
    settle();
    id
}

/// Knocks on the door a friend's code leads to.
pub fn join(code: String, done: impl FnOnce(Result<(), String>) + 'static) {
    if keep::with(|k| k.games.iter().any(|g| matches!(&g.foe, Foe::Code { code: c, .. } if *c == code))) {
        done(Err("That’s the code you made yourself. Send it to your friend.".into()));
        return;
    }
    let key = match my_key() {
        Ok(k) => k,
        Err(e) => return done(Err(e)),
    };
    let task = go_ask(async move {
        let door = door_key(&code).public();
        let me = key.public();
        // an end of its own: the lasting one opens when there's a game for it
        let end = Endpoint::builder(presets::N0).secret_key(key).bind().await.map_err(|_| "There’s no connection to be had just now.".to_string())?;
        let out = enter(&end, door, &code, me).await;
        end.close().await;
        out
    });
    let _ = slint::spawn_local(async move {
        done(match task.await {
            Ok(r) => r.map(|id| {
                settle();
                sit_down(&id);
            }),
            Err(_) => Err("That didn’t work. Try once more.".into()),
        });
    });
}

fn go_ask<T: Send + 'static>(f: impl Future<Output = T> + Send + 'static) -> tokio::sync::oneshot::Receiver<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    go(async move {
        let _ = tx.send(f.await);
    });
    rx
}

async fn enter(end: &Endpoint, door: EndpointId, code: &str, me: EndpointId) -> Result<String, String> {
    const NOBODY: &str = "Nobody is waiting with that code. Look it over, and see that your friend has Tubcal open.";
    let mut conn = None;
    for _ in 0..2 {
        if let Ok(Ok(c)) = timeout(HURRY, end.connect(door, DOOR)).await {
            conn = Some(c);
            break;
        }
    }
    let conn = conn.ok_or(NOBODY)?;
    let back = exchange(&conn, &Knock { v: 1, proof: proof(code, &me, &door) }).await.ok_or("Your friend’s Tubcal didn’t answer. Try once more.")?;
    let w: Welcome = serde_json::from_slice(&back).map_err(|_| "Somebody sat down there already. Ask your friend for a new code.")?;
    if peer_id(&w.peer).is_none() {
        return Err("Your friend’s Tubcal said something this one doesn’t know. One of them may need an update.".into());
    }
    let (id, l) = on_ui(move || sit_with(w)).await.flatten().ok_or("Your friend’s Tubcal said something this one doesn’t know. One of them may need an update.")?;
    // from here on the game is kept: what gets lost now is said again later
    if let Some(back) = exchange(&conn, &l).await
        && let Ok(l) = serde_json::from_slice::<Letter>(&back)
    {
        let _ = on_ui(move || came(&l.id.clone(), &l)).await;
    }
    conn.close(0u32.into(), b"thank you");
    Ok(id)
}

/// The host's game, now yours too.
fn sit_with(w: Welcome) -> Option<(String, Letter)> {
    let name = keep::with(|k| k.name.clone());
    let mut g = letter::invited(&w.letter, Foe::Code { peer: w.peer, code: String::new() }, letter::plain(&w.letter.name), fmt::now())?;
    if keep::game(&g.id).is_some() {
        return None;
    }
    g.asked = false;
    g.tie.joined = true;
    let l = letter::write(&mut g, &name);
    let id = g.id.clone();
    keep::put(g);
    room::relist();
    Some((id, l))
}

#[cfg(debug_assertions)]
pub fn drive(what: &str) {
    match what {
        // the line drops, and comes back by itself
        "drop" => lines(|l| l.open.values().flatten().for_each(|c| c.close(2u32.into(), b"test"))),
        // the code, for the other copy's script
        w if w.starts_with("write ") => {
            if let Some(c) = keep::with(|k| k.games.iter().rev().find_map(|g| if let Foe::Code { code, .. } = &g.foe { Some(code.clone()).filter(|c| !c.is_empty()) } else { None })) {
                let _ = std::fs::write(&w[6..], c);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_survives_being_typed() {
        let c = new_code();
        assert_eq!((c.len(), c.matches('-').count()), (19, 3));
        assert_eq!(tidy(&c).as_deref(), Some(c.as_str()));
        assert_eq!(tidy(&c.to_lowercase().replace('-', " ")).as_deref(), Some(c.as_str()));
        assert_eq!(tidy("oil0-0000-0000-0000").as_deref(), Some("0110-0000-0000-0000"));
        for bad in ["", "ABCD", "0000-0000-0000-000U", "0000-0000-0000-00000", "é000-0000-0000-0000"] {
            assert_eq!(tidy(bad), None, "{bad}");
        }
        assert_ne!(new_code(), new_code());
    }

    #[test]
    fn the_code_opens_one_door_for_one_key() {
        let (a, b) = (door_key("0000-0000-0000-0000"), door_key("0000-0000-0000-0001"));
        assert_ne!(a.public(), b.public());
        let me = SecretKey::from_bytes(&[7; 32]).public();
        let p = proof("0000-0000-0000-0000", &me, &a.public());
        assert_eq!(p.len(), 64);
        assert_ne!(p, proof("0000-0000-0000-0001", &me, &a.public()));
        assert_ne!(p, proof("0000-0000-0000-0000", &b.public(), &a.public()), "somebody else can't use it");
    }
}

//! What the phones ask over the link, and what they're told. Each question has a
//! line of its own:
//!
//! - `hello`: who's there and what this computer can do for the phone;
//! - `sync`: what changed on either side since the last time (`link/src/journal.rs`);
//! - `watch`: stays open, and says when something changed here;
//! - `leave`: it was unlinked over there;
//! - `lend`: a sign-in to use on the phone too, when somebody asks for it there;
//! - `bridge`: a way to Proton Mail Bridge on this computer, if you allow it;
//! - `assistant`: a question for the Assistant, and everything it leads to (far.rs).

use crate::net::{aside, go, on_ui};
use crate::{keep, page};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, broadcast, mpsc};
use tokio::task::JoinHandle;
use tubcal_core::far::{Out, Sent};
use tubcal_core::share::Shared;
use tubcal_core::{fmt, local, share, shell, toast};
use tubcal_link::host::{Host, Task, hold_door, listen};
use tubcal_link::iroh::Endpoint;
use tubcal_link::iroh::endpoint::Connection;
use tubcal_link::{Line, Msg, Page, Reach, VERSION, Want};

/// Bridge's own ports, for mail in and out.
const BRIDGE: [u16; 2] = [1143, 1025];
/// How long a code is good for.
pub const DOOR_OPEN: Duration = Duration::from_secs(600);

#[derive(Default)]
struct State {
    end: Option<Endpoint>,
    run: Option<JoinHandle<()>>,
    /// The phones that are connected now.
    here: HashMap<String, Vec<Connection>>,
    door: Option<JoinHandle<()>>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
/// Something changed in the rooms.
/// What a phone on the line is told of.
#[derive(Clone, Copy)]
enum News {
    /// Something you follow or save changed here.
    Things,
    /// What the phone may do, or this computer's name.
    Facts,
}

static NEWS: LazyLock<broadcast::Sender<News>> = LazyLock::new(|| broadcast::channel(4).0);
/// One phone at a time is brought into step.
static ONE: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn is_here(phone: &str) -> bool {
    state(|s| s.here.get(phone).is_some_and(|c| c.iter().any(|c| c.close_reason().is_none())))
}

/// Listens while there's a phone to listen for.
pub fn settle() {
    if keep::phones().is_empty() {
        if let Some(e) = hang_up() {
            go(async move { e.close().await });
        }
        return;
    }
    if state(|s| s.run.as_ref().is_some_and(|r| !r.is_finished())) {
        return;
    }
    match keep::my_key() {
        Ok(key) => {
            let run = go(listen(key, Reach::World, Arc::new(It), |e| state(|s| s.end = Some(e))));
            state(|s| s.run = Some(run));
        }
        Err(e) => toast::bad(&e),
    }
}

/// Says goodbye to the phones. The endpoint is still to be closed.
pub fn hang_up() -> Option<Endpoint> {
    state(|s| {
        for t in s.run.take().into_iter().chain(s.door.take()) {
            t.abort();
        }
        s.here.drain().flat_map(|(_, c)| c).for_each(|c| c.close(0u32.into(), b"bye"));
        s.end.take()
    })
}

/// A phone may do something else now, or the computer has another name: they ask again.
pub fn retell() {
    let _ = NEWS.send(News::Facts);
}

/// It isn't yours any more, or never was meant to be.
pub fn let_go(phone: &str) {
    keep::remove(phone);
    state(|s| s.here.remove(phone)).into_iter().flatten().for_each(|c| c.close(1u32.into(), b"who are you"));
    settle();
}

/// Holds the door open for a phone that knows this code.
pub fn open_door(code: String) {
    close_door();
    let run = go(async move {
        let res = match keep::my_key() {
            Ok(me) => tokio::time::timeout(DOOR_OPEN, hold_door(&code, &me, &keep::name(), Reach::World, |_| ())).await,
            Err(e) => Ok(Err(e)),
        };
        let _ = on_ui(move || {
            match res {
                Ok(Ok(phone)) => {
                    keep::add(&phone.id, &phone.name);
                    settle();
                    page::linked(&phone.id);
                }
                Ok(Err(e)) => page::door_failed(&e),
                Err(_) => page::door_failed("The code has run out. Ask for a new one."),
            }
        })
        .await;
    });
    state(|s| s.door = Some(run));
}

pub fn close_door() {
    if let Some(t) = state(|s| s.door.take()) {
        t.abort();
    }
}

// ── what changed here ───────────────────────────────────────────────────────

/// Looks at what the rooms have, and tells the phones that are here when it's another.
pub fn look() {
    if local::private() || !state(|s| s.here.values().flatten().any(|c| c.close_reason().is_none())) {
        return;
    }
    let shared = share::all();
    go(async move {
        let _one = ONE.lock().await;
        if aside(move || note(&shared)).await == Some(true) {
            let _ = NEWS.send(News::Things);
        }
    });
}

pub fn look_soon() {
    slint::Timer::single_shot(Duration::from_secs(2), look);
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Every room's records go in the journal. True: something's new.
fn note(shared: &[&'static Shared]) -> bool {
    let all: Vec<_> = kinds(shared).filter_map(|(s, k)| (s.all)(k).ok().map(|r| (k, r))).collect();
    keep::journal(|j| {
        // a room that was taken off, with or without what it kept
        for k in j.kinds() {
            if !kinds(shared).any(|(_, x)| x == k) {
                j.forget(&k);
            }
        }
        all.iter().fold(false, |new, (k, r)| j.note(k, r, now()) || new)
    })
}

fn kinds<'a>(shared: &'a [&'static Shared]) -> impl Iterator<Item = (&'static Shared, &'static str)> + 'a {
    shared.iter().flat_map(|s| s.kinds.iter().map(move |k| (*s, *k)))
}

// ── what they ask ───────────────────────────────────────────────────────────

struct It;

impl Host for It {
    fn knows(&self, phone: &str) -> bool {
        keep::phone(phone).is_some()
    }

    fn here(&self, phone: &str, conn: Option<Connection>) {
        state(|s| {
            let all = s.here.entry(phone.into()).or_default();
            all.retain(|c| c.close_reason().is_none());
            all.extend(conn);
        });
        keep::change(phone, |p| p.seen = fmt::now());
        let _ = slint::invoke_from_event_loop(page::draw);
    }

    fn serve(&self, phone: String, ask: Value, mut line: Line) -> Task {
        Box::pin(async move {
            let res = match ask["what"].as_str().unwrap_or("") {
                "hello" => hello(&phone, &mut line).await,
                "sync" => step(&phone, &ask, &mut line).await,
                "watch" => watch(&mut line).await,
                "leave" => leave(phone.clone(), &mut line).await,
                "lend" => lend(&phone, &ask, &mut line).await,
                "bridge" => return bridge(&phone, &ask, line).await,
                "assistant" => return assistant(&phone, ask, line).await,
                _ => Err("Tubcal on the computer is older than on the phone, and doesn’t know this. Update it.".into()),
            };
            if let Err(e) = res {
                let _ = line.tx.say(&json!({ "error": e })).await;
            }
            line.tx.end();
        })
    }
}

fn may(phone: &str, what: fn(&keep::Phone) -> bool) -> bool {
    keep::phone(phone).is_some_and(|p| what(&p))
}

async fn hello(phone: &str, line: &mut Line) -> Result<(), String> {
    let p = keep::phone(phone).ok_or("The phone isn’t linked.")?;
    let (assistant, lends) = on_ui(|| {
        let it = shell::all().iter().find_map(|m| m.answers());
        (it.map(|a| a.state()), shell::all().iter().any(|m| m.lend("anilist").is_some()))
    })
    .await
    .unwrap_or_default();
    let at: Vec<String> = state(|s| s.end.clone()).map(|e| e.addr().ip_addrs().map(|a| a.to_string()).collect()).unwrap_or_default();
    line.tx
        .say(&json!({
            "v": VERSION, "name": keep::name(), "version": env!("CARGO_PKG_VERSION"), "at": at,
            "step": p.step, "private": local::private(), "lends": if lends { json!(["anilist"]) } else { json!([]) },
            "bridge": p.bridge, "assistant": assistant.filter(|_| p.asks).unwrap_or(Value::Null), "asks": p.asks,
        }))
        .await
}

/// Both hear what they don't know yet, and the later change stays.
async fn step(phone: &str, ask: &Value, line: &mut Line) -> Result<(), String> {
    if !may(phone, |p| p.step) {
        return Err("Keeping things in step is switched off for this phone, in Settings → Phone on the computer.".into());
    }
    if local::private() {
        return Err("The computer is in a private session. Your things are brought into step after it.".into());
    }
    let wants: Vec<Want> = serde_json::from_value(ask["want"].clone()).map_err(|_| "That can’t be read.")?;
    let shared = on_ui(share::all).await.ok_or("Tubcal is closing.")?;
    let _one = ONE.lock().await;
    let (who, all) = (phone.to_string(), shared.clone());
    let (pages, back) = aside(move || {
        note(&all);
        let (mut pages, mut back): (Vec<Page>, Vec<Want>) = Default::default();
        for (s, k) in kinds(&all) {
            let Some(w) = wants.iter().find(|w| w.kind == k) else { continue };
            let Ok(records) = (s.all)(k) else { continue };
            keep::journal(|j| {
                pages.push(j.since(w, &who, &records));
                back.push(j.want(k, &who));
            });
        }
        (pages, back)
    })
    .await
    .ok_or("Something went wrong on the computer.")?;
    let more = pages.iter().any(|p| p.more);
    let theirs = line.ask(&json!({ "pages": pages, "want": back })).await?;
    let mut theirs: Vec<Page> = serde_json::from_value(theirs["pages"].clone()).map_err(|_| "That can’t be read.")?;
    let more = more || theirs.iter().any(|p| p.more);
    // a phone that was let go meanwhile changes nothing here
    if !may(phone, |p| p.step) || local::private() {
        return Err("Keeping things in step was switched off.".into());
    }
    let (who, all) = (phone.to_string(), shared.clone());
    let taken = aside(move || {
        let mut taken = vec![];
        // in the rooms' own order: a book before the place in it
        for (s, k) in kinds(&all) {
            let Some(i) = theirs.iter().position(|p| p.kind == k) else { continue };
            let page = theirs.swap_remove(i);
            let Ok(before) = (s.all)(k) else { continue };
            let new = keep::journal(|j| {
                j.note(k, &before, now());
                j.sift(&page, now())
            });
            if !new.is_empty() {
                if let Err(e) = (s.take)(k, &new) {
                    eprintln!("tubcal: phone: {k}: {e}");
                    continue;
                }
                taken.push((s, k));
            }
            let Ok(after) = (s.all)(k) else { continue };
            keep::journal(|j| j.took(&page, &who, &new, &after, now()));
        }
        taken
    })
    .await
    .ok_or("Something went wrong on the computer.")?;
    if !taken.is_empty() {
        let _ = on_ui(move || taken.into_iter().for_each(|(s, k)| (s.taken)(k))).await;
        // another phone hears of it
        let _ = NEWS.send(News::Things);
    }
    line.tx.say(&json!({ "done": true, "more": more })).await
}

async fn watch(line: &mut Line) -> Result<(), String> {
    let mut news = NEWS.subscribe();
    line.tx.say(&json!({})).await?;
    loop {
        tokio::select! {
            n = news.recv() => match n {
                Ok(News::Things) | Err(broadcast::error::RecvError::Lagged(_)) => line.tx.say(&json!({ "changed": true })).await?,
                Ok(News::Facts) => line.tx.say(&json!({ "facts": true })).await?,
                Err(_) => return Ok(()),
            },
            // the phone hung up
            m = line.rx.next() => if !matches!(m, Ok(Some(_))) { return Ok(()) },
        }
    }
}

async fn leave(phone: String, line: &mut Line) -> Result<(), String> {
    line.tx.say(&json!({})).await?;
    go(async move {
        // the answer goes out first
        tokio::time::sleep(Duration::from_millis(400)).await;
        let _ = on_ui(move || {
            let name = keep::phone(&phone).map(|p| p.name).unwrap_or_default();
            let_go(&phone);
            toast::say(&format!("{name} was unlinked"));
            page::draw();
        })
        .await;
    });
    Ok(())
}

async fn lend(phone: &str, ask: &Value, line: &mut Line) -> Result<(), String> {
    let of = ask["of"].as_str().unwrap_or("").to_string();
    let name = keep::phone(phone).map(|p| p.name).unwrap_or_default();
    let it = on_ui(move || {
        let it = shell::all().iter().find_map(|m| m.lend(&of));
        if it.is_some() {
            toast::say(&format!("{name} uses this computer’s AniList sign-in now"));
        }
        it
    })
    .await
    .flatten()
    .ok_or("The computer isn’t signed in to AniList.")?;
    line.tx.say(&it).await
}

async fn bridge(phone: &str, ask: &Value, mut line: Line) {
    let port = ask["port"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| BRIDGE.contains(p));
    let door = match port {
        _ if !may(phone, |p| p.bridge) => Err("The computer doesn’t let this phone reach Proton Mail Bridge. Switch it on there, in Settings → Phone."),
        None => Err("That isn’t one of Bridge’s ports."),
        Some(p) => tokio::net::TcpStream::connect(("127.0.0.1", p)).await.map_err(|_| "Proton Mail Bridge isn’t running on the computer."),
    };
    match door {
        Ok(tcp) => {
            if line.tx.say(&json!({})).await.is_ok() {
                line.tunnel(tcp).await;
            }
        }
        Err(e) => {
            let _ = line.tx.say(&json!({ "error": e })).await;
            line.tx.end();
        }
    }
}

/// A line of the Assistant's: what comes goes to it, what it says goes back.
async fn assistant(phone: &str, ask: Value, line: Line) {
    let Line { mut tx, mut rx } = line;
    if !may(phone, |p| p.asks) {
        let _ = tx.say(&json!({ "error": "The computer doesn’t let this phone ask the Assistant. Switch it on there, in Settings → Phone." })).await;
        tx.end();
        return;
    }
    let (say, mut said) = mpsc::unbounded_channel();
    let out = Out::new(move |s| _ = say.send(s));
    let over = Arc::new(Notify::new());
    // what the Assistant gave to hear the rest with stays on the interface's thread
    let id = on_ui(move || {
        let it = shell::all().iter().find_map(|m| m.answers())?;
        Some(ears::put(it.line(ask, out)))
    })
    .await
    .flatten();
    let Some(id) = id else {
        let _ = tx.say(&json!({ "error": "The Assistant isn’t on the computer. Add it there, in Settings → Modules." })).await;
        tx.end();
        return;
    };
    let gone = over.clone();
    let hears = go(async move {
        loop {
            let s = match rx.next().await {
                Ok(Some(Msg::Words(v))) => Sent::Words(v),
                Ok(Some(Msg::Bytes(b))) => Sent::Bytes(b),
                _ => break,
            };
            if on_ui(move || ears::tell(id, s)).await.is_none() {
                break;
            }
        }
        gone.notify_one();
    });
    loop {
        tokio::select! {
            s = said.recv() => {
                let sent = match s {
                    Some(Sent::Words(v)) => tx.say(&v).await,
                    Some(Sent::Bytes(b)) => tx.bytes(&b).await,
                    Some(Sent::End) | None => break,
                };
                if sent.is_err() {
                    break;
                }
            }
            _ = over.notified() => break,
        }
    }
    tx.end();
    hears.abort();
    let _ = on_ui(move || ears::drop(id)).await;
}

mod ears {
    use super::Sent;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    type Ear = Box<dyn FnMut(Sent)>;

    thread_local! {
        static ALL: RefCell<HashMap<u64, Ear>> = RefCell::new(HashMap::new());
        static NEXT: Cell<u64> = const { Cell::new(0) };
    }

    pub fn put(e: Ear) -> u64 {
        let id = NEXT.with(|n| n.replace(n.get() + 1));
        ALL.with(|a| a.borrow_mut().insert(id, e));
        id
    }

    pub fn tell(id: u64, s: Sent) {
        // taken out meanwhile: it may end its own line
        let Some(mut e) = ALL.with(|a| a.borrow_mut().remove(&id)) else { return };
        e(s);
        ALL.with(|a| a.borrow_mut().insert(id, e));
    }

    pub fn drop(id: u64) {
        if let Some(mut e) = ALL.with(|a| a.borrow_mut().remove(&id)) {
            e(Sent::End);
        }
    }
}

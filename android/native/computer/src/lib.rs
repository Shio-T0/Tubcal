//! The link to Tubcal on your computer, from the phone's side. The link itself and the
//! journal of what changed are the crate the desktop's Phone module is built from
//! (desktop/link). Kotlin (rooms/computer) gives it what the rooms have and takes what
//! came for them.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use bridge::{Answer, n, s, tell};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tubcal_core::*;
use tubcal_link::guest::{Away, Caller, knock};
use tubcal_link::iroh::SecretKey;
use tubcal_link::{Journal, Line, Msg, Page, Reach, Records, Want, code};

phone!("tubcal/computer/Lib", open, call);

/// Long enough for a computer that wakes its disk.
const PATIENCE: Duration = Duration::from_secs(25);

/// The computer this phone is linked to.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Linked {
    id: String,
    name: String,
    since: i64,
    /// Where it was last seen, to find it at home without the internet.
    at: Vec<SocketAddr>,
}

#[derive(Default)]
struct State {
    linked: Option<Linked>,
    caller: Option<Arc<Caller>>,
    journal: Journal,
    /// What came and isn't in the rooms yet, by kind.
    came: HashMap<String, (Page, Records)>,
    watch: Option<JoinHandle<()>>,
    lines: HashMap<u64, (mpsc::UnboundedSender<Msg>, JoinHandle<()>)>,
    /// Bridge's ports on this phone.
    doors: Vec<(u16, u16)>,
    guards: Vec<JoinHandle<()>>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
static RT: OnceLock<Runtime> = OnceLock::new();

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

fn rt() -> &'static Runtime {
    RT.get().expect("the link has its threads")
}

fn write(name: &str, what: &impl Serialize) {
    if let Ok(b) = serde_json::to_vec(what) {
        let _ = local::write_private(&local::state_dir().join(name), &b, false);
    }
}

fn read<T: for<'a> Deserialize<'a>>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(local::state_dir().join(name)).ok()?).ok()
}

fn my_key() -> Result<SecretKey, String> {
    let path = local::state_dir().join("key");
    tubcal_link::key_in(std::fs::read(&path).ok(), |b| local::write_private(&path, b, true))
}

fn open() -> Result<(), String> {
    // iroh asks Android which name servers the network has
    #[cfg(target_os = "android")]
    if let (Some(vm), Some(context)) = (bridge::vm(), bridge::context()) {
        // SAFETY: both are kept in statics for as long as the app runs
        unsafe { tubcal_link::iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), context.as_obj().as_raw().cast()) };
    }
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("tubcal-computer").enable_all().build().map_err(|e| e.to_string())?;
    let _ = RT.set(rt);
    state(|st| {
        st.linked = read("computer.json");
        st.journal = read("journal.json").unwrap_or_default();
    });
    Ok(())
}

fn linked() -> Result<Linked, String> {
    state(|st| st.linked.clone()).ok_or_else(|| "This phone isn’t linked to a computer yet.".into())
}

fn caller() -> Result<Arc<Caller>, String> {
    let l = linked()?;
    if let Some(c) = state(|st| st.caller.clone()) {
        return Ok(c);
    }
    let c = Arc::new(Caller::new(my_key()?, &l.id, Reach::World).ok_or("The computer’s key can’t be read. Link them again.")?);
    Ok(state(|st| st.caller.get_or_insert(c).clone()))
}

fn away(e: Away) -> String {
    if e == Away::Stranger {
        tell(json!({ "what": "stranger" }));
    }
    e.to_string()
}

/// Tells the computer that this phone goes, if it's there: else it stays in its list
/// until somebody takes it off.
fn leave() {
    if let (Ok(l), Ok(c)) = (linked(), caller()) {
        let bye = json!({ "what": "leave" });
        let _ = rt().block_on(async { tokio::time::timeout(Duration::from_secs(3), c.ask(&bye, &l.at, Duration::from_secs(2))).await });
    }
}

/// A question, and the line it was asked on.
async fn ask(q: Value) -> Result<(Line, Value), String> {
    ask_within(q, PATIENCE).await
}

async fn ask_within(q: Value, patience: Duration) -> Result<(Line, Value), String> {
    let at = linked()?.at;
    caller()?.ask(&q, &at, patience).await.map_err(away)
}

fn facts() -> Value {
    match state(|st| st.linked.clone()) {
        Some(l) => json!({ "linked": true, "id": l.id, "name": l.name, "since": l.since }),
        None => json!({ "linked": false }),
    }
}

/// Mail that comes through the computer.
static BUSY: AtomicUsize = AtomicUsize::new(0);

fn rest() {
    let caller = state(|st| {
        if let Some(w) = st.watch.take() {
            w.abort();
        }
        if BUSY.load(Ordering::Relaxed) > 0 || !st.lines.is_empty() { None } else { st.caller.take() }
    });
    close(caller);
}

fn close(caller: Option<Arc<Caller>>) {
    if let Some(c) = caller {
        rt().block_on(async { _ = tokio::time::timeout(Duration::from_secs(2), c.close()).await });
    }
}

fn hang_up() {
    let (caller, watch, lines) = state(|st| {
        st.guards.drain(..).for_each(|g| g.abort());
        st.doors.clear();
        (st.caller.take(), st.watch.take(), std::mem::take(&mut st.lines))
    });
    if let Some(w) = watch {
        w.abort();
    }
    lines.into_values().for_each(|(_, t)| t.abort());
    close(caller);
}

fn call(what: &str, a: Value) -> Answer {
    match what {
        "facts" => Ok(facts()),
        // a code read by the camera or typed: what it is, if it's one
        "tidy" => Ok(json!(code::tidy(s(&a, "code")).unwrap_or_default())),
        "knock" => {
            let given = code::tidy(s(&a, "code")).ok_or("That isn’t one of Tubcal’s codes. It has sixteen letters and digits.")?;
            let me = my_key()?;
            let pc = rt().block_on(knock(&given, &me, s(&a, "name"), Reach::World, &[]))?;
            if linked().is_ok_and(|l| l.id != pc.id) {
                leave();
            }
            hang_up();
            state(|st| {
                // another computer: what it knows of this phone's things is nothing
                if st.linked.as_ref().is_some_and(|l| l.id != pc.id) {
                    st.journal = Journal::default();
                    write("journal.json", &st.journal);
                }
                let l = Linked { id: pc.id, name: if pc.name.is_empty() { "Your computer".into() } else { pc.name }, since: fmt::now(), at: vec![] };
                write("computer.json", &l);
                st.linked = Some(l);
            });
            Ok(facts())
        }
        "unlink" => {
            leave();
            hang_up();
            state(|st| {
                st.linked = None;
                st.journal = Journal::default();
                st.came.clear();
            });
            for f in ["computer.json", "journal.json"] {
                let _ = std::fs::remove_file(local::state_dir().join(f));
            }
            Ok(Value::Null)
        }
        // who's there, and what it can do for this phone
        "hello" => {
            let (_, back) = rt().block_on(ask(json!({ "what": "hello" })))?;
            let c = caller()?;
            let (mut at, direct) = rt().block_on(c.seen());
            at.extend(back["at"].as_array().into_iter().flatten().filter_map(|x| x.as_str()?.parse::<SocketAddr>().ok()));
            at.dedup();
            at.truncate(8);
            state(|st| {
                if let Some(l) = &mut st.linked {
                    l.at = at;
                    if let Some(name) = back["name"].as_str().map(tubcal_link::plain).filter(|n| !n.is_empty()) {
                        l.name = name;
                    }
                    write("computer.json", l);
                }
            });
            let mut back = back;
            back["direct"] = json!(direct);
            back["name"] = facts()["name"].clone();
            Ok(back)
        }
        "step" => step(&a),
        "took" => took(&a),
        "watch" => {
            state(|st| {
                if st.linked.is_some() && st.watch.as_ref().is_none_or(|w| w.is_finished()) {
                    st.watch = Some(rt().spawn(watch()));
                }
            });
            Ok(Value::Null)
        }
        // the phone goes to sleep; what's asked next opens the link again
        "rest" => {
            rest();
            Ok(Value::Null)
        }
        "moved" => {
            if let Some(c) = state(|st| st.caller.clone()) {
                rt().spawn(async move { c.moved().await });
            }
            Ok(Value::Null)
        }
        "lend" => Ok(rt().block_on(ask(json!({ "what": "lend", "of": s(&a, "of") })))?.1),
        // Bridge's ports on the computer, as ports on this phone
        "doors" => doors(),
        // a line to the Assistant: what it says comes as events with the line's number
        "assistant" => {
            let line = rt().spawn(assistant(a));
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = mpsc::unbounded_channel();
            let run = rt().spawn(async move {
                let res = match line.await {
                    Ok(Ok((l, first))) => {
                        tell(json!({ "what": "answer", "line": id, "v": first }));
                        talk(id, l, rx).await
                    }
                    Ok(Err(e)) => Err(e),
                    Err(_) => Ok(()),
                };
                tell(json!({ "what": "over", "line": id, "error": res.err().unwrap_or_default() }));
                state(|st| st.lines.remove(&id));
            });
            state(|st| st.lines.insert(id, (tx, run)));
            Ok(json!(id))
        }
        "say" => {
            send(n(&a, "line"), Msg::Words(a["v"].clone()));
            Ok(Value::Null)
        }
        "sound" => {
            send(n(&a, "line"), Msg::Bytes(B64.decode(s(&a, "data")).map_err(|e| e.to_string())?));
            Ok(Value::Null)
        }
        "hang" => {
            // dropped, the sender ends the line
            state(|st| st.lines.remove(&(n(&a, "line") as u64)));
            Ok(Value::Null)
        }
        "private" | "forget" => Ok(Value::Null),
        _ => Err(format!("The computer’s module doesn’t know “{what}”.")),
    }
}

// ── in step ─────────────────────────────────────────────────────────────────

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `rooms`: `[{kind, all}]`, in the order they're to be taken; `kinds`: every kind
/// there is on this phone. Tells the computer
/// what changed here, and says what's to change here for what changed there.
fn step(a: &Value) -> Answer {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let who = linked()?.id;
    let rooms: Vec<(String, Records)> = a["rooms"].as_array().into_iter().flatten().filter_map(|r| Some((r["kind"].as_str()?.to_string(), r["all"].as_object()?.clone()))).collect();
    let want: Vec<Want> = state(|st| {
        // a room that was taken off; one that only couldn't be read just now keeps its part
        for k in st.journal.kinds() {
            if !a["kinds"].as_array().is_some_and(|all| all.iter().any(|x| *x == k)) {
                st.journal.forget(&k);
            }
        }
        rooms.iter().for_each(|(k, all)| _ = st.journal.note(k, all, now()));
        write("journal.json", &st.journal);
        rooms.iter().map(|(k, _)| st.journal.want(k, &who)).collect()
    });
    let (theirs, done, sent) = rt().block_on(async {
        let (mut line, back) = ask(json!({ "what": "sync", "want": want })).await?;
        let theirs: Vec<Page> = serde_json::from_value(back["pages"].clone()).map_err(|_| "What the computer sent can’t be read.")?;
        let wants: Vec<Want> = serde_json::from_value(back["want"].clone()).map_err(|_| "What the computer sent can’t be read.")?;
        let pages: Vec<Page> = state(|st| wants.iter().filter_map(|w| rooms.iter().find(|(k, _)| *k == w.kind).map(|(_, all)| st.journal.since(w, &who, all))).collect());
        let sent: usize = pages.iter().map(|p| p.changes.len()).sum();
        let done = tokio::time::timeout(Duration::from_secs(90), line.ask(&json!({ "pages": pages }))).await.map_err(|_| "The computer takes too long to answer.")??;
        Ok::<_, String>((theirs, done, sent))
    })?;
    let came = state(|st| {
        st.came.clear();
        let mut out = vec![];
        for (k, _) in &rooms {
            let Some(page) = theirs.iter().find(|p| p.kind == *k) else { continue };
            let new = st.journal.sift(page, now());
            out.push(json!({ "kind": k, "changes": new }));
            st.came.insert(k.clone(), (page.clone(), new));
        }
        out
    });
    let news: usize = came.iter().map(|c| c["changes"].as_object().map_or(0, |o| o.len())).sum();
    Ok(json!({ "came": came, "more": done["more"], "sent": sent, "news": news }))
}

/// The room has taken what came; `all` is what it has now.
fn took(a: &Value) -> Answer {
    let (Ok(who), Some(all)) = (linked().map(|l| l.id), a["all"].as_object()) else { return Ok(Value::Null) };
    state(|st| {
        if let Some((page, new)) = st.came.remove(s(a, "kind")) {
            st.journal.took(&page, &who, &new, all, now());
            write("journal.json", &st.journal);
        }
    });
    Ok(Value::Null)
}

/// Stays on the line while Tubcal is open on the phone, and says when the computer
/// is there and when something changed on it.
async fn watch() {
    // often at first: the computer may only just be starting
    let mut wait = 2;
    loop {
        let since = std::time::Instant::now();
        let mut there = false;
        match ask_within(json!({ "what": "watch" }), Duration::from_secs(9)).await {
            Ok((mut line, _)) => {
                tell(json!({ "what": "here", "on": true }));
                while let Ok(v) = line.rx.words().await {
                    for what in ["changed", "facts"] {
                        if v[what] == true {
                            tell(json!({ "what": what }));
                        }
                    }
                }
                tell(json!({ "what": "here", "on": false }));
                there = true;
            }
            Err(_) if state(|st| st.linked.is_none()) => return,
            Err(e) => tell(json!({ "what": "here", "on": false, "why": e })),
        }
        let long = since.elapsed();
        if there && long > Duration::from_secs(3) {
            // it may have said why it hung up, and that's known at once
            wait = 1;
            continue;
        }
        wait = if long > Duration::from_secs(20) { 2 } else { (wait * 3 / 2 + 1).min(20) };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

// ── Bridge ──────────────────────────────────────────────────────────────────

/// A port of this phone's for each of Bridge's. The link is only used when Mail
/// calls there. Another app on the phone could too, and gets no further than Bridge's
/// own password.
fn doors() -> Answer {
    linked()?;
    if state(|st| st.doors.is_empty()) {
        for port in [1143u16, 1025] {
            let near = rt().block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0))).map_err(|e| e.to_string())?;
            let here = near.local_addr().map_err(|e| e.to_string())?.port();
            let run = rt().spawn(async move {
                while let Ok((mut tcp, _)) = near.accept().await {
                    tokio::spawn(async move {
                        match ask(json!({ "what": "bridge", "port": port })).await {
                            Ok((line, _)) => {
                                BUSY.fetch_add(1, Ordering::Relaxed);
                                line.tunnel(tcp).await;
                                BUSY.fetch_sub(1, Ordering::Relaxed);
                            }
                            // said the way a mail server says that it hangs up: Mail shows the words
                            Err(e) => {
                                use tokio::io::AsyncWriteExt;
                                let words = if port == 1143 { format!("* BYE {e}\r\n") } else { format!("421 {e}\r\n") };
                                let _ = tcp.write_all(words.as_bytes()).await;
                                let _ = tcp.shutdown().await;
                            }
                        }
                    });
                }
            });
            state(|st| {
                st.doors.push((port, here));
                st.guards.push(run);
            });
        }
    }
    Ok(Value::Object(state(|st| st.doors.iter().map(|(far, near)| (far.to_string(), json!(near))).collect())))
}

// ── the Assistant ───────────────────────────────────────────────────────────

async fn assistant(a: Value) -> Result<(Line, Value), String> {
    let mut q = a;
    q["what"] = json!("assistant");
    ask(q).await
}

fn send(line: i64, m: Msg) {
    state(|st| {
        if let Some((tx, _)) = st.lines.get(&(line as u64)) {
            let _ = tx.send(m);
        }
    });
}

/// Both ways until one side ends it.
async fn talk(id: u64, line: Line, mut mine: mpsc::UnboundedReceiver<Msg>) -> Result<(), String> {
    let Line { mut tx, mut rx } = line;
    let says = async {
        while let Some(m) = mine.recv().await {
            let sent = match m {
                Msg::Words(v) => tx.say(&v).await,
                Msg::Bytes(b) => tx.bytes(&b).await,
            };
            if sent.is_err() {
                break;
            }
        }
        tx.end();
    };
    let hears = async {
        loop {
            match rx.next().await? {
                Some(Msg::Words(v)) => tell(json!({ "what": "answer", "line": id, "v": v })),
                Some(Msg::Bytes(b)) => tell(json!({ "what": "sound", "line": id, "data": B64.encode(b) })),
                None => return Ok(()),
            }
        }
    };
    tokio::pin!(says, hears);
    tokio::select! {
        r = &mut hears => r,
        // hung up here: there's nothing more to hear either
        () = &mut says => Ok(()),
    }
}

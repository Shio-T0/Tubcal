//! Games on lichess.org, over its Board API: the server keeps the game and says
//! who may move, and the friend can play from anything with a browser. You sign
//! in there, in your own browser (OAuth with PKCE); Tubcal gets a key that can
//! play and handle challenges, nothing else.
//!
//! While an account is linked and Tubcal is open, one connection listens for
//! challenges, and one for each game that goes on.

use super::net::{go, on_ui};
use super::{invite, invited, sit_down, tell};
use crate::chess::game::{Ask, Foe, Game, How, Over};
use crate::chess::{keep, letter, rules, table, words};
use crate::{GameSet, room, ui};
use base64::Engine;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use shakmaty::Chess;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tubcal_core::store::ss;
use tubcal_core::{actions, fmt, local, nav, toast};

const SCOPES: &str = "board:play challenge:read challenge:write";
/// Lichess wants a name for the program that asks; any will do.
const CLIENT: &str = "github.com/Shio-T0/Tubcal";
/// A stream says something every few seconds, if only an empty line.
const SILENCE: Duration = Duration::from_secs(40);
/// More games than this aren't followed at once.
const FOLLOWED: usize = 8;

fn at() -> String {
    // the tests have a server of their own
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("TUBCAL_LICHESS_AT") {
        return u;
    }
    "https://lichess.org".into()
}

// ── the account ──────────────────────────────────────────────────────────────

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    token: String,
    id: String,
    name: String,
}

static ACCOUNT: Mutex<Option<Account>> = Mutex::new(None);
/// Tasks: the listener, and one for each game or challenge that's held open.
static TASKS: LazyLock<Mutex<HashMap<String, JoinHandle<()>>>> = LazyLock::new(Default::default);
const EVENTS: &str = "events";

thread_local! {
    static LINKING: RefCell<Option<JoinHandle<()>>> = const { RefCell::new(None) };
    static LIVE: RefCell<HashMap<String, Live>> = RefCell::default();
    /// Moves on their way to the server, by game.
    static SENT: RefCell<HashMap<String, String>> = RefCell::default();
    static WARNED: Cell<bool> = const { Cell::new(false) };
}

/// What's known of a game beyond what's kept.
#[derive(Clone, Default)]
struct Live {
    clocks: Option<([u64; 2], Instant)>,
    timed: bool,
    pace: String,
    gone: bool,
}

fn path() -> std::path::PathBuf {
    keep::folder().join("lichess.json")
}

fn account() -> Option<Account> {
    ACCOUNT.lock().ok().and_then(|a| a.clone())
}

pub fn me() -> Option<String> {
    account().map(|a| a.name)
}

pub fn linking() -> bool {
    LINKING.with(|l| l.borrow().is_some())
}

/// The sign-in as it's written down: on the phone sealed with a key of its keystore.
#[cfg(not(phone))]
fn write_account(a: &Account) {
    if let Ok(b) = serde_json::to_vec(a) {
        let _ = local::write_private(&path(), &b, true);
    }
}
#[cfg(not(phone))]
fn read_account() -> Option<Account> {
    serde_json::from_slice(&std::fs::read(path()).ok()?).ok()
}
#[cfg(phone)]
fn write_account(a: &Account) {
    if let Some(s) = serde_json::to_string(a).ok().and_then(|s| tubcal_core::bridge::seal(&s).ok()) {
        let _ = local::write_private(&path(), s.as_bytes(), true);
    }
}
#[cfg(phone)]
fn read_account() -> Option<Account> {
    let sealed = std::fs::read_to_string(path()).ok()?;
    serde_json::from_str(&tubcal_core::bridge::unseal(&sealed)?).ok()
}

pub fn init() {
    if let Some(a) = read_account()
        && let Ok(mut x) = ACCOUNT.lock()
    {
        *x = Some(a);
    }
    let s = ui().global::<GameSet>();
    s.on_link(link);
    s.on_unlink(|| unlink(false));
    show_account();
}

fn show_account() {
    let s = ui().global::<GameSet>();
    s.set_lichess(ss(me().unwrap_or_default()));
    s.set_linking(linking());
    s.set_unlinking(false);
    if ui().global::<crate::Invite>().get_view() == "lichess" {
        invite::lichess_ready();
    }
}

pub fn start() {
    if account().is_some() {
        hold(EVENTS, listen);
    }
}

/// The phone goes to sleep: nothing is held open. `start` listens again.
#[cfg(phone)]
pub fn rest() {
    if let Ok(mut t) = TASKS.lock() {
        t.drain().for_each(|(_, t)| t.abort());
    }
}

/// Keeps one task of a name going.
fn hold<F: Future<Output = ()> + Send + 'static>(name: &str, f: impl FnOnce() -> F) {
    if let Ok(mut t) = TASKS.lock()
        && t.get(name).is_none_or(|t| t.is_finished())
    {
        t.insert(name.into(), go(f()));
    }
}

fn let_go(name: &str) {
    if let Some(t) = TASKS.lock().ok().and_then(|mut t| t.remove(name)) {
        t.abort();
    }
}

// ── asking the server ────────────────────────────────────────────────────────

fn client() -> Result<&'static Client, String> {
    static C: LazyLock<Option<Client>> = LazyLock::new(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let tls = rustls::ClientConfig::builder_with_provider(rustls::crypto::aws_lc_rs::default_provider().into())
            .with_safe_default_protocol_versions()
            .ok()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Client::builder()
            .tls_backend_preconfigured(tls)
            .user_agent(format!("Tubcal/{} (+https://github.com/Shio-T0/Tubcal)", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok()
    });
    C.as_ref().ok_or_else(|| "A safe connection couldn’t be set up.".to_string())
}

fn request(method: Method, path: &str) -> Result<RequestBuilder, String> {
    let r = client()?.request(method, format!("{}{path}", at()));
    Ok(match account() {
        Some(a) => r.bearer_auth(a.token),
        None => r,
    })
}

fn form(r: RequestBuilder, fields: &[(&str, &str)]) -> RequestBuilder {
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
    r.header("Content-Type", "application/x-www-form-urlencoded").body(body)
}

/// What went wrong, in words.
async fn trouble(r: Response) -> String {
    let status = r.status();
    let said = timeout(Duration::from_secs(10), r.text()).await.ok().and_then(Result::ok).unwrap_or_default();
    let v: Value = serde_json::from_str(&said).unwrap_or(Value::Null);
    let said = [&v["error"], &v["error_description"], &v["global"][0]].iter().find_map(|x| x.as_str()).map(letter_like).unwrap_or_default();
    match status {
        StatusCode::TOO_MANY_REQUESTS => "Lichess asks for a minute’s pause. Try again after that.".into(),
        StatusCode::UNAUTHORIZED => "Lichess doesn’t know this sign-in any more. Link the account again in Settings.".into(),
        _ if !said.is_empty() => format!("Lichess says: {said}"),
        s => format!("Lichess answered with an error ({}).", s.as_u16()),
    }
}

/// Somebody else's words, on one line and not too many.
fn letter_like(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(160).collect()
}

/// Asks once and waits for the answer. One question at a time, as Lichess wants.
async fn ask(r: RequestBuilder) -> Result<Value, String> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = TURN.lock().await;
    let r = timeout(Duration::from_secs(25), r.send()).await.ok().and_then(Result::ok).ok_or("Lichess can’t be reached just now.")?;
    if !r.status().is_success() {
        return Err(trouble(r).await);
    }
    let text = timeout(Duration::from_secs(25), r.text()).await.ok().and_then(Result::ok).ok_or("Lichess’s answer was cut off.")?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// Reads a stream line by line. True: it ended by itself.
async fn stream<F: Future<Output = bool>>(mut r: Response, mut line: impl FnMut(Value) -> F) -> bool {
    let mut held: Vec<u8> = vec![];
    loop {
        match timeout(SILENCE, r.chunk()).await {
            Ok(Ok(Some(b))) => held.extend_from_slice(&b),
            Ok(Ok(None)) => return true,
            _ => return false,
        }
        while let Some(n) = held.iter().position(|b| *b == b'\n') {
            let one: Vec<u8> = held.drain(..=n).collect();
            if let Ok(v) = serde_json::from_slice::<Value>(&one)
                && !line(v).await
            {
                return true;
            }
        }
        if held.len() > 512 * 1024 {
            return false;
        }
    }
}

// ── linking an account ───────────────────────────────────────────────────────

fn random() -> String {
    let mut b = [0u8; 36];
    getrandom::fill(&mut b).expect("the system's random numbers");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub fn link() {
    if linking() || account().is_some() {
        return;
    }
    let t = go(async {
        let r = sign_in().await;
        let _ = on_ui(move || {
            LINKING.with(|l| l.borrow_mut().take());
            match r {
                Ok(a) => {
                    write_account(&a);
                    toast::say(&format!("Linked as {}.", a.name));
                    if let Ok(mut x) = ACCOUNT.lock() {
                        *x = Some(a);
                    }
                    WARNED.with(|w| w.set(false));
                    start();
                }
                Err(e) => toast::bad(&e),
            }
            show_account();
        })
        .await;
    });
    LINKING.with(|l| *l.borrow_mut() = Some(t));
    show_account();
}

pub fn give_up_linking() {
    if let Some(t) = LINKING.with(|l| l.borrow_mut().take()) {
        t.abort();
        show_account();
    }
}

async fn sign_in() -> Result<Account, String> {
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|_| "There’s no port free for the sign-in to come back to.")?;
    let port = door.local_addr().map_err(|e| e.to_string())?.port();
    let back = format!("http://localhost:{port}/");
    let (verifier, state) = (random(), random());
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut to = url::Url::parse(&format!("{}/oauth", at())).map_err(|e| e.to_string())?;
    to.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", CLIENT)
        .append_pair("redirect_uri", &back)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &challenge)
        .append_pair("scope", SCOPES)
        .append_pair("state", &state);
    let to = to.to_string();
    if tubcal_core::driven() {
        // a script has no browser: it goes there itself
        go(async move {
            let Ok(c) = client() else { return };
            let Ok(r) = c.get(&to).send().await else { return };
            if let Some(next) = r.headers().get("location").and_then(|l| l.to_str().ok()) {
                let _ = c.get(next).send().await;
            }
        });
    } else {
        let _ = slint::invoke_from_event_loop(move || actions::open_web(&to));
    }
    let code = timeout(Duration::from_secs(300), async {
        loop {
            let Ok((sock, _)) = door.accept().await else { continue };
            if let Ok(Some(r)) = timeout(Duration::from_secs(10), answer_browser(sock, port, &state)).await {
                return r;
            }
        }
    })
    .await
    .map_err(|_| "The sign-in took too long. Try again.")??;
    let fields = [("grant_type", "authorization_code"), ("code", code.as_str()), ("code_verifier", &verifier), ("redirect_uri", &back), ("client_id", CLIENT)];
    let v = ask(form(client()?.post(format!("{}/api/token", at())), &fields)).await?;
    let token = v["access_token"].as_str().filter(|t| !t.is_empty() && t.len() < 4096).ok_or("Lichess gave no key.")?.to_string();
    let v = ask(client()?.get(format!("{}/api/account", at())).bearer_auth(&token)).await?;
    match (v["id"].as_str(), v["username"].as_str()) {
        (Some(id), Some(name)) => Ok(Account { token, id: id.into(), name: letter::plain(name) }),
        _ => Err("Lichess didn’t say which account that is.".into()),
    }
}

/// What the browser brings back: the code, or that you said no.
fn brought(head: &str, port: u16, state: &str) -> Option<Result<String, String>> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    if first.next()? != "GET" {
        return None;
    }
    let query = first.next()?.strip_prefix("/?")?;
    // a page elsewhere that found the port can't answer for Lichess
    let host = lines.filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("host"))?.1.trim().to_string();
    if host != format!("localhost:{port}") {
        return None;
    }
    let q: HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    if q.get("state").map(String::as_str) != Some(state) {
        return None;
    }
    match q.get("code").filter(|c| !c.is_empty()) {
        Some(c) => Some(Ok(c.clone())),
        None => q.get("error").map(|_| Err("Lichess wasn’t allowed to link the account.".into())),
    }
}

async fn answer_browser(mut sock: tokio::net::TcpStream, port: u16, state: &str) -> Option<Result<String, String>> {
    let mut head = String::new();
    {
        let mut r = BufReader::new((&mut sock).take(16 * 1024));
        while !head.ends_with("\r\n\r\n") {
            if r.read_line(&mut head).await.ok()? == 0 {
                return None;
            }
        }
    }
    let got = brought(&head, port, state);
    let words = match &got {
        Some(Ok(_)) => "The account is linked. You can close this tab and go back to Tubcal.",
        Some(Err(_)) => "Nothing was linked. You can close this tab.",
        None => "",
    };
    let page = format!("<!DOCTYPE html><html lang=en><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Tubcal</title><style>body{{font:16px/1.6 sans-serif;padding:0 24px;background:#1d1e20;color:#d9d4ca;display:grid;place-items:center;height:90vh;margin:0}}</style><p>{words}</p></html>");
    let status = if got.is_some() { "200 OK" } else { "404 Not Found" };
    let out = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = sock.write_all(out.as_bytes()).await;
    let _ = sock.shutdown().await;
    got
}

/// `wait`: the module goes, so the key has to be handed back before it does.
pub fn unlink(wait: bool) {
    let Some(a) = account() else { return };
    let give_back = client().map(|c| c.delete(format!("{}/api/token", at())).bearer_auth(a.token));
    if let Ok(mut t) = TASKS.lock() {
        t.drain().for_each(|(_, t)| t.abort());
    }
    if let Ok(mut x) = ACCOUNT.lock() {
        *x = None;
    }
    let _ = std::fs::remove_file(path());
    let (tx, rx) = std::sync::mpsc::channel();
    if let Ok(r) = give_back {
        go(async move {
            let _ = ask(r).await;
            let _ = tx.send(());
        });
        if wait {
            let _ = rx.recv_timeout(Duration::from_secs(4));
        }
    }
    show_account();
    room::relist();
}

// ── listening ────────────────────────────────────────────────────────────────

fn ours(game: &str) -> String {
    format!("lichess-{game}")
}

/// Ids go into addresses: only what Lichess's look like.
fn id_of(v: &Value) -> Option<String> {
    v.as_str().filter(|s| (4..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())).map(str::to_string)
}

async fn listen() {
    let mut wait = 5;
    loop {
        let r = match request(Method::GET, "/api/stream/event") {
            Ok(r) => timeout(Duration::from_secs(25), r.send()).await.ok().and_then(Result::ok),
            Err(_) => return,
        };
        match r {
            Some(r) if r.status() == StatusCode::UNAUTHORIZED => {
                let _ = on_ui(signed_out).await;
                return;
            }
            Some(r) if r.status().is_success() => {
                wait = 5;
                let _ = on_ui(catch_up).await;
                stream(r, |v| async move { on_ui(move || event(&v)).await.is_some() }).await;
            }
            Some(r) if r.status() == StatusCode::TOO_MANY_REQUESTS => wait = wait.max(90),
            _ => {}
        }
        sleep(Duration::from_secs(wait)).await;
        wait = (wait * 2).min(300);
    }
}

fn signed_out() {
    if !WARNED.with(|w| w.replace(true)) {
        toast::bad("Lichess doesn’t know this sign-in any more. Link the account again in Settings.");
    }
    if let Ok(mut x) = ACCOUNT.lock() {
        *x = None;
    }
    let _ = std::fs::remove_file(path());
    show_account();
}

/// Connected again: what happened in the games meanwhile.
fn catch_up() {
    let (on, waiting): (Vec<_>, Vec<_>) = keep::with(|k| {
        let mut v: Vec<(i64, String, bool)> = k
            .games
            .iter()
            .filter(|g| g.over.is_none())
            .filter_map(|g| if let Foe::Lichess { game } = &g.foe { Some((g.at, game.clone(), g.tie.joined)) } else { None })
            .collect();
        v.sort_by_key(|g| std::cmp::Reverse(g.0));
        v.into_iter().partition(|g| g.2)
    });
    for (_, game, _) in on {
        follow(&game);
    }
    // challenges: Lichess tells of those that still stand; ask after the others
    for (_, game, _) in waiting {
        go(async move {
            let Ok(r) = request(Method::GET, &format!("/api/challenge/{game}/show")) else { return };
            let said = ask(r).await;
            let _ = on_ui(move || {
                let id = ours(&game);
                match said {
                    Ok(v) => match v["status"].as_str() {
                        Some("accepted") => started(&game),
                        Some("declined") => declined(&game),
                        Some("canceled") => drop_challenge(&id),
                        _ => {}
                    },
                    // it's not there any more
                    Err(e) if e.contains("404") || e.contains("ot found") => drop_challenge(&id),
                    Err(_) => {}
                }
            })
            .await;
        });
    }
}

fn drop_challenge(id: &str) {
    if keep::game(id).is_none_or(|g| g.tie.joined) {
        return;
    }
    keep::drop_game(id);
    if table::shown().as_deref() == Some(id) {
        nav::go("chess");
    }
    room::relist();
}

fn declined(game: &str) {
    let id = ours(game);
    let Some(g) = keep::game(&id).filter(|g| !g.tie.joined && g.over.is_none()) else { return };
    keep::edit(&id, |g| g.over = Some(Over { how: How::Declined, won: None }));
    tell(&id, &format!("{} can’t play now", words::they(&g)), "");
    table::changed(&id, false);
}

fn started(game: &str) {
    let id = ours(game);
    // yours to tell about only when they answered you, not when you answered them
    let fresh = keep::edit(&id, |g| {
        let mine = !std::mem::take(&mut g.asked);
        !std::mem::replace(&mut g.tie.joined, true) && mine
    });
    let_go(&format!("challenge {game}"));
    follow(game);
    table::changed(&id, false);
    if fresh == Some(true) {
        let g = keep::game(&id);
        if let Some(g) = g {
            tell(&id, &format!("{} sat down at the board", words::they(&g)), if g.your_turn() { "It’s your move." } else { "" });
        }
    }
}

/// Something on the big stream.
fn event(v: &Value) {
    match v["type"].as_str() {
        Some("gameStart") => {
            let g = &v["game"];
            let Some(game) = id_of(&g["gameId"]) else { return };
            let id = ours(&game);
            if keep::game(&id).is_none() {
                // one you began with a friend somewhere else
                let plain = g["variant"]["key"].as_str() == Some("standard") && g["source"].as_str() == Some("friend") && g["compat"]["board"].as_bool() != Some(false);
                if !plain || keep::is_gone(&id) {
                    return;
                }
                let name = letter::plain(g["opponent"]["username"].as_str().unwrap_or_default());
                let mut n = Game::new(id, Foe::Lichess { game: game.clone() }, name, g["color"].as_str() == Some("white"), fmt::now());
                n.tie.joined = true;
                keep::put(n);
                room::relist();
            }
            started(&game);
        }
        Some("gameFinish") => {
            if let Some(game) = id_of(&v["game"]["gameId"]).filter(|g| keep::game(&ours(g)).is_some_and(|g| g.over.is_none())) {
                follow(&game);
            }
        }
        Some("challenge") => {
            let c = &v["challenge"];
            let Some(game) = id_of(&c["id"]) else { return };
            let id = ours(&game);
            let mine = account().is_some_and(|a| c["challenger"]["id"].as_str() == Some(&a.id));
            let plain = c["variant"]["key"].as_str() == Some("standard") && v["compat"]["board"].as_bool() != Some(false);
            if mine || !plain || keep::game(&id).is_some() || keep::is_gone(&id) {
                return;
            }
            // the colour that's left for you
            let white = c["finalColor"].as_str() == Some("black");
            let mut g = Game::new(id, Foe::Lichess { game: game.clone() }, letter::plain(c["challenger"]["name"].as_str().unwrap_or_default()), white, fmt::now());
            g.asked = true;
            LIVE.with(|l| l.borrow_mut().entry(game).or_default().pace = pace_of(&c["timeControl"]));
            invited(g);
        }
        Some("challengeCanceled") => {
            if let Some(game) = id_of(&v["challenge"]["id"]) {
                drop_challenge(&ours(&game));
            }
        }
        Some("challengeDeclined") => {
            if let Some(game) = id_of(&v["challenge"]["id"]) {
                declined(&game);
            }
        }
        _ => {}
    }
}

/// "10 minutes each", "3 minutes each, 2 s more a move"; both in seconds.
fn each(limit: u64, more: u64) -> String {
    let time = match (limit / 60, limit % 60) {
        (0, s) => format!("{s} seconds"),
        (m, 0) => fmt::plural_of(m as usize, "minute", "minutes"),
        (m, s) => format!("{m}:{s:02}"),
    };
    if more > 0 { format!("{time} each, {more} s more a move") } else { format!("{time} each") }
}

fn pace_of(t: &Value) -> String {
    match t["type"].as_str() {
        Some("correspondence") => {
            let n = t["daysPerTurn"].as_u64().unwrap_or(1) as usize;
            format!("{} a move", fmt::plural_of(n, "day", "days"))
        }
        Some("clock") => each(t["limit"].as_u64().unwrap_or(0), t["increment"].as_u64().unwrap_or(0)),
        _ => "no clock".into(),
    }
}

// ── one game ─────────────────────────────────────────────────────────────────

/// Keeps up with a game, until it's over.
fn follow(game: &str) {
    if TASKS.lock().is_ok_and(|t| t.iter().filter(|(k, t)| k.starts_with("game ") && !t.is_finished()).count() >= FOLLOWED) {
        return;
    }
    let game = game.to_string();
    hold(&format!("game {game}"), move || async move {
        let mut wait = 3;
        loop {
            let Ok(r) = request(Method::GET, &format!("/api/board/game/stream/{game}")) else { return };
            match timeout(Duration::from_secs(25), r.send()).await.ok().and_then(Result::ok) {
                Some(r) if r.status().is_success() => {
                    wait = 3;
                    let g = game.clone();
                    stream(r, move |v| {
                        let g = g.clone();
                        async move { on_ui(move || state(&g, &v)).await.unwrap_or(false) }
                    })
                    .await;
                }
                Some(r) if r.status() == StatusCode::NOT_FOUND => return,
                Some(r) if r.status() == StatusCode::TOO_MANY_REQUESTS => wait = wait.max(90),
                _ => {}
            }
            let id = ours(&game);
            if on_ui(move || keep::game(&id).is_none_or(|g| g.over.is_some())).await.unwrap_or(true) {
                return;
            }
            sleep(Duration::from_secs(wait)).await;
            wait = (wait * 2).min(300);
        }
    });
}

/// The moves as this side writes them. The server may write castling as the king
/// taking its rook.
fn as_ours(moves: &str) -> Vec<String> {
    rules::Line::play(Chess::default(), moves.split_whitespace()).moves.into_iter().map(rules::uci).collect()
}

fn how(status: &str) -> Option<How> {
    Some(match status {
        "created" | "started" => return None,
        "mate" => How::Mate,
        "resign" => How::Resigned,
        "stalemate" => How::Stalemate,
        "draw" => How::Agreed,
        "outoftime" => How::Time,
        "insufficientMaterialClaim" => How::Material,
        "aborted" | "noStart" => How::Declined,
        _ => How::Left,
    })
}

/// A line of a game's stream. False: that was the last there is to hear.
fn state(game: &str, v: &Value) -> bool {
    let id = ours(game);
    let s = match v["type"].as_str() {
        Some("gameFull") => {
            let me = account().map(|a| a.id).unwrap_or_default();
            let white = v["white"]["id"].as_str() == Some(&me);
            let other = &v[if white { "black" } else { "white" }];
            let name = letter::plain(other["name"].as_str().or(other["id"].as_str()).unwrap_or_default());
            if v["variant"]["key"].as_str().is_some_and(|k| k != "standard") || v["initialFen"].as_str().is_some_and(|f| f != "startpos") {
                keep::drop_game(&id);
                room::relist();
                return false;
            }
            keep::edit(&id, |g| {
                g.white = white;
                g.tie.joined = true;
                if !name.is_empty() {
                    g.name = name;
                }
            });
            LIVE.with(|l| {
                let mut l = l.borrow_mut();
                let l = l.entry(game.into()).or_default();
                l.timed = v["clock"].is_object();
                l.pace = match (v["clock"]["initial"].as_u64(), v["daysPerTurn"].as_u64()) {
                    (Some(ms), _) => each(ms / 1000, v["clock"]["increment"].as_u64().unwrap_or(0) / 1000),
                    (_, Some(d)) => format!("{} a move", fmt::plural_of(d as usize, "day", "days")),
                    _ => "no clock".into(),
                };
            });
            &v["state"]
        }
        Some("gameState") => v,
        Some("opponentGone") => {
            LIVE.with(|l| l.borrow_mut().entry(game.into()).or_default().gone = v["gone"].as_bool() == Some(true));
            table::reseat();
            return true;
        }
        _ => return true,
    };
    let Some(before) = keep::game(&id) else { return false };
    if before.over.is_some() {
        return false;
    }
    if let (Some(w), Some(b)) = (s["wtime"].as_u64(), s["btime"].as_u64()) {
        LIVE.with(|l| {
            let mut l = l.borrow_mut();
            let l = l.entry(game.into()).or_default();
            l.clocks = Some(([w, b], Instant::now()));
            l.gone = false;
        });
    }
    let mut moves = as_ours(s["moves"].as_str().unwrap_or_default());
    // yours may still be on its way there
    if let Some(m) = SENT.with(|x| x.borrow().get(game).cloned())
        && before.moves.len() == moves.len() + 1
        && before.moves.last() == Some(&m)
        && before.moves.starts_with(&moves)
    {
        moves = before.moves.clone();
    }
    let over = how(s["status"].as_str().unwrap_or("started"));
    let winner = s["winner"].as_str().map(|w| w == "white");
    let says = |k: &str| s[k].as_bool() == Some(true);
    let Some((after, moved, asks)) = keep::edit(&id, |g| {
        let n = moves.len();
        let moved = n > g.moves.len() && (n % 2 == 1) != g.white;
        if g.moves != moves {
            g.moves = moves;
            g.seen = g.seen.min(n);
            g.at = fmt::now();
        }
        let of = |white: bool| {
            let (d, b) = if white { ("wdraw", "wtakeback") } else { ("bdraw", "btakeback") };
            // back to where it's their move again
            let to = if (n % 2 == 0) == white { n.saturating_sub(2) } else { n.saturating_sub(1) };
            if says(d) {
                Ask::Draw(n)
            } else if says(b) {
                Ask::Back(to)
            } else {
                Ask::Nothing
            }
        };
        let was = g.tie.theirs;
        (g.tie.mine, g.tie.theirs) = (of(g.white), of(!g.white));
        if let Some(how) = over {
            let line = g.line();
            g.settle(&line);
            let (won, how) = (winner.map(|w| w == g.white), if winner.is_none() && matches!(how, How::Resigned | How::Left) { How::Agreed } else { how });
            if g.over.is_none() {
                g.over = Some(Over { how, won });
            }
            g.tie.mine = Ask::Nothing;
            g.tie.theirs = Ask::Nothing;
            g.at = fmt::now();
        }
        (g.clone(), moved, g.tie.theirs != was && g.tie.theirs != Ask::Nothing)
    }) else {
        return false;
    };
    table::changed(&id, moved);
    let they = words::they(&after);
    if after.over.is_some() {
        let (title, line) = words::ended(&after);
        tell(&id, &title, &format!("{they}: {line}"));
        return false;
    }
    if asks {
        tell(&id, &format!("{they} {}", if matches!(after.tie.theirs, Ask::Draw(_)) { "offers a draw" } else { "would like a move back" }), "");
    } else if moved {
        tell(&id, &format!("{they} played {}", after.line().words.last().cloned().unwrap_or_default()), "It’s your move.");
    }
    true
}

pub fn play(game: &str, uci: &str) {
    SENT.with(|s| s.borrow_mut().insert(game.into(), uci.into()));
    let (game, uci) = (game.to_string(), uci.to_string());
    go(async move {
        let r = match request(Method::POST, &format!("/api/board/game/{game}/move/{uci}")) {
            Ok(r) => ask(r).await,
            Err(e) => Err(e),
        };
        let _ = on_ui(move || {
            SENT.with(|s| s.borrow_mut().remove(&game));
            if let Err(e) = r {
                // it isn't on the board there: not here either
                let id = ours(&game);
                keep::edit(&id, |g| {
                    if g.over.is_none() && g.moves.last() == Some(&uci) {
                        g.moves.pop();
                        g.seen = g.seen.min(g.moves.len());
                    }
                });
                table::changed(&id, false);
                toast::bad(&e);
            }
        })
        .await;
    });
}

/// "resign", "abort", "draw/yes", "takeback/no".
pub fn say(game: &str, what: &str) {
    let r = request(Method::POST, &format!("/api/board/game/{game}/{what}"));
    ask_and_tell(r);
}

fn ask_and_tell(r: Result<RequestBuilder, String>) {
    go(async move {
        let r = match r {
            Ok(r) => ask(r).await,
            Err(e) => Err(e),
        };
        if let Err(e) = r {
            let _ = on_ui(move || toast::bad(&e)).await;
        }
    });
}

pub fn cancel(game: &str) {
    let_go(&format!("challenge {game}"));
    ask_and_tell(request(Method::POST, &format!("/api/challenge/{game}/cancel")));
}

pub fn accept(game: &str) {
    let game = game.to_string();
    go(async move {
        let r = match request(Method::POST, &format!("/api/challenge/{game}/accept")) {
            Ok(r) => ask(r).await,
            Err(e) => Err(e),
        };
        let _ = on_ui(move || match r {
            Ok(_) => {
                let id = ours(&game);
                keep::edit(&id, |g| {
                    g.asked = false;
                    g.tie.joined = true;
                    g.at = fmt::now();
                });
                follow(&game);
                sit_down(&id);
            }
            Err(e) => toast::bad(&e),
        })
        .await;
    });
}

pub fn decline(game: &str) {
    ask_and_tell(request(Method::POST, &format!("/api/challenge/{game}/decline")));
}

/// Challenges somebody to a casual game.
pub fn challenge(to: &str, side: &str, pace: &str, done: impl FnOnce(Result<String, String>) + 'static) {
    let color = if side == "either" { "random" } else { side }.to_string();
    let minutes: Option<u32> = pace.parse().ok();
    let days = pace == "days";
    let to = to.to_string();
    let (tx, rx) = tokio::sync::oneshot::channel();
    go(async move {
        let limit = minutes.map(|m| (m * 60).to_string()).unwrap_or_default();
        let mut fields = vec![("rated", "false"), ("color", color.as_str())];
        if days {
            fields.push(("days", "3"));
        }
        if minutes.is_some() {
            // it stands for as long as this connection does
            fields.extend([("clock.limit", limit.as_str()), ("clock.increment", "0"), ("keepAliveStream", "true")]);
        }
        let r = match request(Method::POST, &format!("/api/challenge/{to}")) {
            Ok(r) => form(r, &fields),
            Err(e) => {
                let _ = tx.send(Err(e));
                return;
            }
        };
        if minutes.is_none() {
            let _ = tx.send(ask(r).await);
            return;
        }
        let r = match timeout(Duration::from_secs(25), r.send()).await {
            Ok(Ok(r)) if r.status().is_success() => r,
            Ok(Ok(r)) => {
                let _ = tx.send(Err(trouble(r).await));
                return;
            }
            _ => {
                let _ = tx.send(Err("Lichess can’t be reached just now.".into()));
                return;
            }
        };
        let mut tx = Some(tx);
        let mut game = String::new();
        stream(r, |v| {
            if let Some(tx) = tx.take() {
                game = id_of(&v["id"]).or_else(|| id_of(&v["challenge"]["id"])).unwrap_or_default();
                let _ = tx.send(Ok(v));
                return std::future::ready(true);
            }
            if v["done"].as_str() == Some("declined") {
                let g = game.clone();
                let _ = slint::invoke_from_event_loop(move || declined(&g));
            }
            std::future::ready(v["done"].is_null())
        })
        .await;
    });
    let _ = slint::spawn_local(async move {
        done(match rx.await {
            Ok(Ok(v)) => sent(&v).ok_or_else(|| "Lichess answered in a way this Tubcal doesn’t know.".to_string()),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("Lichess can’t be reached just now.".into()),
        });
    });
}

/// A challenge that stands: a game that waits.
fn sent(v: &Value) -> Option<String> {
    let c = if v["challenge"].is_object() { &v["challenge"] } else { v };
    let game = id_of(&c["id"])?;
    let id = ours(&game);
    if keep::game(&id).is_none() {
        let name = letter::plain(c["destUser"]["name"].as_str().unwrap_or_default());
        let white = c["finalColor"].as_str().or(c["color"].as_str()) == Some("white");
        keep::put(Game::new(id.clone(), Foe::Lichess { game: game.clone() }, name, white, fmt::now()));
    }
    LIVE.with(|l| l.borrow_mut().entry(game).or_default().pace = pace_of(&c["timeControl"]));
    start();
    Some(id)
}

// ── at the table ─────────────────────────────────────────────────────────────

fn known<T>(game: &str, f: impl FnOnce(&Live) -> T) -> Option<T> {
    LIVE.with(|l| l.borrow().get(game).map(f))
}

pub fn here(game: &str) -> i32 {
    if known(game, |l| l.gone) == Some(true) { 2 } else { 0 }
}

pub fn pace(game: &str) -> String {
    known(game, |l| l.pace.clone()).unwrap_or_default()
}

pub fn clocked(game: &str) -> bool {
    known(game, |l| l.timed && l.clocks.is_some()) == Some(true)
}

/// What's left on a side's clock, and whether that's little.
pub fn clock(game: &str, white: bool, g: &Game) -> (String, bool) {
    let Some((left, since)) = known(game, |l| l.clocks.filter(|_| l.timed)).flatten() else { return Default::default() };
    let mut ms = left[usize::from(!white)];
    // it runs for whose move it is, from the second move on
    if g.over.is_none() && g.moves.len() >= 2 && (g.moves.len() % 2 == 0) == white {
        ms = ms.saturating_sub(since.elapsed().as_millis() as u64);
    }
    let s = ms.div_ceil(1000);
    let text = if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) };
    (text, s < 30)
}

/// Whose games are known here, for the tests' own server.
#[cfg(debug_assertions)]
pub fn drive(what: &str) {
    match what {
        "link" => link(),
        "unlink" => unlink(false),
        "list" => {
            let known: std::collections::HashSet<String> = LIVE.with(|l| l.borrow().keys().cloned().collect());
            println!("lichess: {} linked {:?} games {known:?}", at(), me());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn castling_reads_either_way() {
        let there = as_ours("e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1h1 f8c5");
        assert_eq!(there, as_ours("e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1g1 f8c5"));
        assert_eq!((there.len(), there[6].as_str()), (8, "e1g1"));
    }

    #[test]
    fn only_lichess_can_answer_the_sign_in() {
        let ask = |path: &str, host: &str| brought(&format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n"), 8123, "s");
        assert_eq!(ask("/?code=abc&state=s", "localhost:8123"), Some(Ok("abc".into())));
        assert!(matches!(ask("/?error=access_denied&state=s", "localhost:8123"), Some(Err(_))));
        for (p, h) in [("/?code=abc&state=x", "localhost:8123"), ("/?code=abc", "localhost:8123"), ("/?code=abc&state=s", "evil.example"), ("/favicon.ico", "localhost:8123"), ("/?state=s", "localhost:8123")] {
            assert_eq!(ask(p, h), None, "{p} {h}");
        }
    }

    #[test]
    fn the_time_to_think_is_said_in_words() {
        assert_eq!(pace_of(&serde_json::json!({ "type": "clock", "limit": 600, "increment": 0, "show": "10+0" })), "10 minutes each");
        assert_eq!(pace_of(&serde_json::json!({ "type": "clock", "limit": 90, "increment": 1 })), "1:30 each, 1 s more a move");
        assert_eq!(pace_of(&serde_json::json!({ "type": "correspondence", "daysPerTurn": 3 })), "3 days a move");
        assert_eq!(pace_of(&serde_json::json!({ "type": "unlimited" })), "no clock");
    }

    #[test]
    fn ids_are_only_letters_and_numbers() {
        assert_eq!(id_of(&"iCy8DD3K".into()).as_deref(), Some("iCy8DD3K"));
        for bad in ["", "../../x", "a/b/c/d", "iCy8DD3KiCy8DD3KiCy8DD3K"] {
            assert_eq!(id_of(&bad.into()), None, "{bad}");
        }
    }
}

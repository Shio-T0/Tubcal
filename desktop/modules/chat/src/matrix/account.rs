//! Signing in, starting an account and stopping it.

use super::engine::{self, Event, Line_, Live, rules, tell, words};
use super::vault::{self, Account, Session};
use super::{rooms, verify};
use futures_util::StreamExt;
use matrix_sdk::authentication::oauth::registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType};
use matrix_sdk::authentication::oauth::ClientRegistrationData;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::encryption::{BackupDownloadStrategy, EncryptionSettings};
use matrix_sdk::ruma::api::client::filter::{FilterDefinition, LazyLoadOptions, RoomEventFilter, RoomFilter};
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
use matrix_sdk::ruma::presence::PresenceState;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::cross_process_lock::CrossProcessLockConfig;
use matrix_sdk::sliding_sync::{Version, VersionBuilder};
use matrix_sdk::utils::UrlOrQuery;
use matrix_sdk::utils::local_server::{LocalServerBuilder, LocalServerIpAddress, LocalServerResponse};
use matrix_sdk::{Client, SqliteStoreConfig};
use matrix_sdk_base::crypto::CollectStrategy;
use matrix_sdk_ui::sync_service::{State, SyncService};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

/// What a device is called where others can see it. Nothing about the computer.
pub const DEVICE: &str = "Tubcal";
const SITE: &str = "https://github.com/Shio-T0/Tubcal";

/// How a server lets people in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doors {
    pub homeserver: String,
    /// Through the browser: the server's own page.
    pub browser: bool,
    pub password: bool,
}

/// A client on its way to being signed in, and the folder it's writing in.
pub struct Entry {
    client: Client,
    id: String,
    key: String,
    doors: Doors,
    oauth: bool,
}

static ENTRY: tokio::sync::Mutex<Option<Entry>> = tokio::sync::Mutex::const_new(None);
/// Ends the wait for the browser.
static WAIT: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);

/// A server on this computer may be spoken to without TLS; no other may.
pub(super) fn on_this_computer(u: &Url) -> bool {
    match u.host() {
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn safe(u: &Url) -> Result<(), String> {
    if u.scheme() == "https" || (u.scheme() == "http" && on_this_computer(u)) {
        Ok(())
    } else {
        Err("That server’s connection isn’t encrypted, so Tubcal won’t sign in there.".into())
    }
}

/// What someone typed as their server: a name, an address, or their whole
/// Matrix ID.
pub fn server_of(typed: &str) -> String {
    let t = typed.trim();
    if t.starts_with('@') {
        return t.split_once(':').map(|(_, s)| s.to_string()).unwrap_or_default();
    }
    t.trim_end_matches('/').to_string()
}

/// What every request from here has in common.
pub(super) fn plain(loopback: bool) -> Result<matrix_sdk::reqwest::ClientBuilder, String> {
    let b = matrix_sdk::reqwest::Client::builder();
    // Android's own list of authorities is only reached through Java
    #[cfg(phone)]
    let b = b.tls_backend_preconfigured(crate::tls()?);
    #[cfg(not(phone))]
    let b = b.tls_version_min(matrix_sdk::reqwest::tls::Version::TLS_1_2);
    Ok(b.user_agent(DEVICE).https_only(!loopback).referer(false).connect_timeout(Duration::from_secs(20)))
}

fn http(loopback: bool) -> Result<matrix_sdk::reqwest::Client, String> {
    plain(loopback)?
        .http2_keep_alive_interval(Duration::from_secs(30))
        .http2_keep_alive_timeout(Duration::from_secs(15))
        // a phone's radio sleeps when nothing is asked
        .http2_keep_alive_while_idle(cfg!(not(phone)))
        .build()
        .map_err(|e| e.to_string())
}

fn builder(id: &str, key: &[u8], loopback: bool) -> Result<matrix_sdk::ClientBuilder, String> {
    let (at, cache) = (vault::dir().join(id), vault::cache().join(id));
    vault::private_dir(&vault::dir())?;
    vault::private_dir(&at)?;
    vault::private_dir(&vault::cache())?;
    vault::private_dir(&cache)?;
    let r = rules();
    let store = SqliteStoreConfig::new(&at).key(Some(key)).pool_max_size(6);
    Ok(Client::builder()
        .http_client(http(loopback)?)
        .sqlite_store_with_config_and_cache_path(store, Some(&cache))
        // the vault sees to it that there's only one. Otherwise the SDK takes a
        // lock on disk for each message it reads, and opening a chat takes seconds
        .cross_process_store_config(CrossProcessLockConfig::SingleProcess)
        .handle_refresh_tokens()
        // a sync brings only the newest of many messages: what lies between them and
        // the last one you read is fetched, or the count of new ones is too low
        .with_enable_automatic_back_pagination(true)
        // the address you gave is the one that's used
        .respect_login_well_known(false)
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: true,
            backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
            auto_enable_backups: true,
        })
        .with_room_key_recipient_strategy(if r.strict { CollectStrategy::IdentityBasedStrategy } else { CollectStrategy::AllDevices })
        // what was said before someone came stays between those who were there
        .with_enable_share_history_on_invite(false))
}

/// Finds a server and asks how it lets people in.
pub async fn look(typed: String) -> Result<Doors, String> {
    give_up().await;
    let server = server_of(&typed);
    if server.is_empty() {
        return Err("Enter your server, for example matrix.org.".into());
    }
    let loopback = Url::parse(&server).is_ok_and(|u| on_this_computer(&u));
    if server.starts_with("http://") && !loopback {
        return Err("That server’s connection isn’t encrypted, so Tubcal won’t sign in there.".into());
    }
    let (id, key) = (vault::new_id()?, vault::new_key()?);
    let raw = Account { id: id.clone(), key: key.clone(), ..blank() }.store_key()?;
    let made = builder(&id, &raw, loopback)?
        .server_name_or_homeserver_url(&server)
        .sliding_sync_version_builder(VersionBuilder::Discover)
        .build()
        .await;
    let client = match made {
        Ok(c) => c,
        // a server without the quick sync says no here: ask again without it
        Err(matrix_sdk::ClientBuildError::SlidingSyncVersion(_)) => {
            clear(&id);
            builder(&id, &raw, loopback)?
                .server_name_or_homeserver_url(&server)
                .sliding_sync_version_builder(VersionBuilder::None)
                .build()
                .await
                .map_err(|e| build_words(&server, &e))?
        }
        Err(e) => {
            clear(&id);
            return Err(build_words(&server, &e));
        }
    };
    let home = client.homeserver();
    if let Err(e) = safe(&home) {
        clear(&id);
        return Err(e);
    }
    let mut doors = Doors { homeserver: home.to_string(), ..Default::default() };
    let oauth = client.oauth().server_metadata().await.is_ok();
    match client.matrix_auth().get_login_types().await {
        Ok(t) => {
            for f in t.flows {
                match f {
                    LoginType::Password(_) => doors.password = true,
                    LoginType::Sso(_) => doors.browser = true,
                    _ => {}
                }
            }
        }
        Err(e) if !oauth => {
            clear(&id);
            return Err(engine::http_words(&e));
        }
        Err(_) => {}
    }
    doors.browser |= oauth;
    if !doors.browser && !doors.password {
        clear(&id);
        return Err("Tubcal doesn’t support this server’s sign-in methods.".into());
    }
    *ENTRY.lock().await = Some(Entry { client, id, key, doors: doors.clone(), oauth });
    Ok(doors)
}

fn blank() -> Account {
    Account {
        id: String::new(),
        user: String::new(),
        homeserver: String::new(),
        name: String::new(),
        sliding: String::new(),
        key: String::new(),
        doubt: vec![],
        session: Session::Password {
            session: matrix_sdk::authentication::matrix::MatrixSession {
                meta: matrix_sdk::SessionMeta { user_id: matrix_sdk::ruma::owned_user_id!("@nobody:localhost"), device_id: "".into() },
                tokens: matrix_sdk::SessionTokens { access_token: String::new(), refresh_token: None },
            },
        },
    }
}

fn build_words(server: &str, e: &matrix_sdk::ClientBuildError) -> String {
    use matrix_sdk::ClientBuildError as B;
    match e {
        B::InvalidServerName | B::Url(_) => format!("“{server}” isn’t a server’s name."),
        B::AutoDiscovery(_) => format!("There’s no Matrix server at {server}, or it can’t be reached."),
        B::Http(h) => engine::http_words(h),
        other => engine::short(&other.to_string()),
    }
}

fn clear(id: &str) {
    let _ = std::fs::remove_dir_all(vault::dir().join(id));
    let _ = std::fs::remove_dir_all(vault::cache().join(id));
}

/// You closed the sign-in: nothing of it stays.
pub async fn give_up() {
    if let Some(a) = WAIT.lock().ok().and_then(|mut w| w.take()) {
        a.abort();
    }
    if let Some(e) = ENTRY.lock().await.take() {
        let id = e.id.clone();
        drop(e);
        clear(&id);
    }
}

/// Folders of a sign-in that never finished (Tubcal was closed in the middle).
pub fn sweep() {
    let known: Vec<String> = vault::accounts().into_iter().map(|a| a.id).collect();
    for root in [vault::dir(), vault::cache()] {
        let Ok(list) = std::fs::read_dir(root) else { continue };
        for f in list.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            let ours = name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit());
            if ours && f.path().is_dir() && !known.contains(&name) {
                let _ = std::fs::remove_dir_all(f.path());
            }
        }
    }
}

/// With a name and a password.
pub async fn password(user: String, password: String) -> Result<String, String> {
    let g = ENTRY.lock().await;
    let e = g.as_ref().ok_or("Choose your server first.")?;
    let login = e.client.matrix_auth().login_username(user.trim(), &password).initial_device_display_name(DEVICE).request_refresh_token();
    login.send().await.map_err(|e| match &e {
        matrix_sdk::Error::Http(h) if matches!(h.client_api_error_kind(), Some(matrix_sdk::ruma::api::error::ErrorKind::Forbidden)) => {
            "That name and password don’t go together.".to_string()
        }
        e => words(e),
    })?;
    drop(g);
    finish().await
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Tubcal</title>\
<style>body{margin:0;min-height:100vh;display:grid;place-items:center;background:#eeeae2;color:#222326;font:17px/1.6 serif}\
@media(prefers-color-scheme:dark){body{background:#1d1e21;color:#ebe7df}}p{max-width:26em;padding:2em;text-align:center}</style>\
<p>You can close this page and go back to Tubcal.</p>";

/// Through the browser. The server's page sends the answer to a port on this
/// computer that's only open while Tubcal waits for it.
pub async fn browser() -> Result<String, String> {
    let wait = tokio::spawn(async {
        let g = ENTRY.lock().await;
        let e = g.as_ref().ok_or("Choose your server first.")?;
        if e.oauth { through_oauth(e).await } else { through_sso(e).await }
    });
    if let Ok(mut w) = WAIT.lock() {
        *w = Some(wait.abort_handle());
    }
    match wait.await {
        Ok(r) => r?,
        Err(_) => return Err(String::new()), // you gave up
    }
    finish().await
}

fn open(url: &str) -> Result<(), String> {
    let u = Url::parse(url).map_err(|_| "The server gave no address to sign in at.")?;
    safe(&u)?;
    engine::browse(u.as_str())
}

async fn through_oauth(e: &Entry) -> Result<(), String> {
    let server = LocalServerBuilder::new()
        .ip_address(LocalServerIpAddress::Localhostv4)
        .response(LocalServerResponse::Html(DONE_PAGE.into()));
    let (back, answer) = server.spawn().await.map_err(|e| format!("Tubcal couldn’t wait for the browser: {e}"))?;
    // servers let the port differ from the one that was registered
    let mut plain = back.clone();
    let _ = plain.set_port(None);
    let site = Url::parse(SITE).expect("an address");
    let mut meta = ClientMetadata::new(
        ApplicationType::Native,
        vec![OAuthGrantType::AuthorizationCode { redirect_uris: vec![plain] }],
        Localized::new(site, []),
    );
    meta.client_name = Some(Localized::new(DEVICE.to_string(), []));
    let meta = Raw::new(&meta).map_err(|e| e.to_string())?;
    let auth = e
        .client
        .oauth()
        .login(back, None, Some(ClientRegistrationData::new(meta)), None)
        .build()
        .await
        .map_err(|e| engine::short(&e.to_string()))?;
    open(auth.url.as_str())?;
    let q = answer.await.ok_or("The browser sign-in didn’t finish.")?;
    e.client.oauth().finish_login(UrlOrQuery::Query(q.0)).await.map_err(|e| words(&e))
}

/// How the quick sync is written down for the next start, which may be without
/// a connection to ask again.
fn quick_words(v: &Version) -> &'static str {
    match v {
        Version::Stable => "stable",
        Version::Unstable => "unstable",
        Version::None => "",
    }
}

async fn through_sso(e: &Entry) -> Result<(), String> {
    let server = LocalServerBuilder::new()
        .ip_address(LocalServerIpAddress::Localhostv4)
        .response(LocalServerResponse::Html(DONE_PAGE.into()));
    e.client
        .matrix_auth()
        .login_sso(|url| async move { open(&url).map_err(|w| matrix_sdk::Error::UnknownError(w.into())) })
        .server_builder(server)
        .initial_device_display_name(DEVICE)
        .request_refresh_token()
        .send()
        .await
        .map(|_| ())
        .map_err(|e| words(&e))
}

/// Signed in: the account goes in the vault, and starts.
async fn finish() -> Result<String, String> {
    let e = ENTRY.lock().await.take().ok_or("The sign-in was closed.")?;
    let session = e.client.session().and_then(Session::of).ok_or("The server didn’t sign you in.")?;
    let user = e.client.user_id().ok_or("The server didn’t say who you are.")?.to_string();
    if let Some(old) = vault::accounts().into_iter().find(|a| a.user == user) {
        // signed in twice: the new device isn't needed
        let _ = e.client.logout().await;
        let id = e.id.clone();
        drop(e);
        clear(&id);
        return if engine::live(&old.id).is_some_and(|l| l.line() != Line_::SignedOut) {
            Err(format!("{user} is already signed in here."))
        } else {
            vault::remove(&old.id)?;
            Err("The account’s old session was removed. Sign in again.".into())
        };
    }
    let account = Account {
        id: e.id.clone(),
        user: user.clone(),
        homeserver: e.doors.homeserver.clone(),
        name: String::new(),
        sliding: quick_words(&e.client.sliding_sync_version()).into(),
        key: e.key.clone(),
        doubt: vec![],
        session,
    };
    vault::put(account.clone())?;
    // a new account's identity is made as it signs in, while the password is at
    // hand. Nothing starts before that: two at once would undo each other
    let _ = tokio::time::timeout(Duration::from_secs(20), e.client.encryption().wait_for_e2ee_initialization_tasks()).await;
    let live = run(account, e.client).await?;
    Ok(live.id.clone())
}

/// Starts every account that isn't running.
pub async fn start_all() {
    sweep();
    for a in vault::accounts() {
        if engine::live(&a.id).is_none() {
            let (id, user) = (a.id.clone(), a.user.clone());
            if let Err(e) = start(a).await {
                eprintln!("tubcal: chat: an account didn't start: {e}");
                tell(Event::Say(format!("{user} didn’t start: {e}")));
                broken(id, e);
            }
        }
    }
    tell(Event::Accounts);
}

static BROKEN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn broken(id: String, why: String) {
    if let Ok(mut b) = BROKEN.lock() {
        b.retain(|x| x.0 != id);
        b.push((id, why));
    }
}

/// Why an account isn't running, if it isn't.
pub fn why(id: &str) -> Option<String> {
    BROKEN.lock().ok()?.iter().find(|x| x.0 == id).map(|x| x.1.clone())
}

pub async fn start(a: Account) -> Result<Arc<Live>, String> {
    if let Ok(mut b) = BROKEN.lock() {
        b.retain(|x| x.0 != a.id);
    }
    let home = Url::parse(&a.homeserver).map_err(|_| "Its server’s address is damaged.")?;
    safe(&home)?;
    let client = builder(&a.id, &a.store_key()?, on_this_computer(&home))?
        .homeserver_url(&home)
        .sliding_sync_version_builder(match a.sliding.as_str() {
            "stable" => VersionBuilder::Stable,
            "unstable" => VersionBuilder::Unstable,
            _ => VersionBuilder::None,
        })
        .build()
        .await
        .map_err(|e| build_words(&a.homeserver, &e))?;
    client.restore_session(a.session.clone().auth()).await.map_err(|e| words(&e))?;
    run(a, client).await
}

/// Stops an account and starts it with the settings as they are now.
pub async fn again(id: &str) -> Result<(), String> {
    let Some(l) = engine::take(id) else { return Ok(()) };
    stop(&l).await;
    drop(l);
    let a = vault::accounts().into_iter().find(|a| a.id == id).ok_or("That account isn’t signed in here.")?;
    start(a).await.map(|_| ())
}

async fn run(a: Account, client: Client) -> Result<Arc<Live>, String> {
    let user = client.user_id().ok_or("Its session is damaged.")?.to_owned();
    // new tokens go in the vault before they're used
    let (id, id2) = (a.id.clone(), a.id.clone());
    client
        .set_session_callbacks(
            Box::new(move |_| {
                let a = vault::accounts().into_iter().find(|a| a.id == id).ok_or("no such account")?;
                Ok(match a.session {
                    Session::Password { session } => session.tokens,
                    Session::OAuth { session } => session.user.tokens,
                })
            }),
            Box::new(move |c| {
                if let Some(s) = c.session().and_then(Session::of) {
                    vault::change(&id2, |a| a.session = s)?;
                }
                Ok(())
            }),
        )
        .map_err(|e| words(&e))?;
    let live = Arc::new(Live {
        id: a.id.clone(),
        user,
        client: client.clone(),
        sync: Default::default(),
        spaces: Default::default(),
        line: Mutex::new(Line_::Starting),
        cards: Default::default(),
        trees: Default::default(),
        tasks: Default::default(),
        verified: Mutex::new(""),
        also: Mutex::new(None),
        looking: Mutex::new(None),
        calling: Mutex::new(None),
        beside: Mutex::new(None),
        calls: Default::default(),
        back: tokio::sync::Notify::new(),
        recovery: Mutex::new(""),
    });
    engine::add(live.clone());
    super::media::keep_tidy(&live);
    rooms::watch(&live);
    super::letters::watch(&live);
    #[cfg(not(phone))]
    super::whisper::listen(&live);
    super::calls::watch(&live);
    verify::watch(&live).await;
    signed_out(&live);
    keep_sending(&live);
    if !a.sliding.is_empty() {
        quick(&live).await?;
    } else {
        slow(&live);
    }
    let l = live.clone();
    live.keep(engine::go(async move { later(l).await }));
    Ok(live)
}

/// The quick sync: the rooms you look at first.
async fn quick(live: &Arc<Live>) -> Result<(), String> {
    let s = SyncService::builder(live.client.clone()).with_offline_mode().build().await.map_err(|e| engine::short(&e.to_string()))?;
    let s = Arc::new(s);
    let mut state = s.state();
    let (l, svc) = (live.clone(), s.clone());
    live.keep(engine::go(async move {
        let mut now = state.get();
        let mut tries = 0u32;
        loop {
            match now {
                State::Running => {
                    tries = 0;
                    l.set_line(Line_::Running);
                }
                State::Offline => l.set_line(Line_::Offline),
                State::Idle => {}
                State::Terminated | State::Error(_) => {
                    if l.line() == Line_::SignedOut {
                        return;
                    }
                    l.set_line(Line_::Offline);
                    tries += 1;
                    tokio::time::sleep(Duration::from_secs(u64::from(tries.min(6)) * 5)).await;
                    if !*engine::resting().borrow() {
                        svc.start().await;
                    }
                }
            }
            match state.next().await {
                Some(n) => now = n,
                None => return,
            }
        }
    }));
    let mut held = live.sync.lock().await;
    if !*engine::resting().borrow() {
        s.start().await;
    }
    *held = Some(s);
    Ok(())
}

/// The older sync, for servers without the quick one.
fn slow(live: &Arc<Live>) {
    let l = live.clone();
    live.keep(engine::go(async move {
        let mut room = RoomFilter::default();
        let mut state = RoomEventFilter::default();
        state.lazy_load_options = LazyLoadOptions::Enabled { include_redundant_members: false };
        room.state = state;
        let mut filter = FilterDefinition::default();
        filter.room = room;
        let settings = SyncSettings::default().timeout(Duration::from_secs(30)).set_presence(PresenceState::Offline).filter(filter.into());
        let mut tries = 0u32;
        let mut rest = engine::resting();
        loop {
            let _ = rest.wait_for(|on| !on).await;
            let mut stream = Box::pin(l.client.sync_stream(settings.clone()).await);
            loop {
                let r = tokio::select! {
                    r = stream.next() => r,
                    _ = rest.wait_for(|on| *on) => None,
                };
                let Some(r) = r else { break };
                match r {
                    Ok(_) => {
                        tries = 0;
                        l.set_line(Line_::Running);
                    }
                    Err(e) => {
                        if l.line() == Line_::SignedOut {
                            return;
                        }
                        if matches!(&e, matrix_sdk::Error::Http(h) if h.client_api_error_kind().is_none()) {
                            l.set_line(Line_::Offline);
                        }
                        tries += 1;
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(u64::from(tries.min(6)) * 5)).await;
        }
    }));
}

/// A room whose message didn't get through sends nothing more until it's told to
/// go on: when the connection is back, or after a pause when only that failed.
/// The first time also takes up what an earlier run left unsent.
fn keep_sending(live: &Arc<Live>) {
    let l = live.clone();
    let mut wrong = live.client.send_queue().subscribe_errors();
    live.keep(engine::go(async move {
        super::letters::unstick(&l, None).await;
        let (mut tries, mut last) = (0u32, std::time::Instant::now());
        loop {
            tokio::select! {
                _ = l.back.notified() => tries = 0,
                r = wrong.recv() => {
                    match r {
                        Ok(e) if !e.is_recoverable => {
                            super::letters::unstick(&l, Some((&e.room_id, &e.error))).await;
                            continue;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                        _ => {}
                    }
                    if last.elapsed() > Duration::from_secs(600) {
                        tries = 0;
                    }
                    last = std::time::Instant::now();
                    let pause = Duration::from_secs((5u64 << tries.min(5)).min(120));
                    tries += 1;
                    tokio::select! {
                        _ = tokio::time::sleep(pause) => {}
                        _ = l.back.notified() => tries = 0,
                    }
                }
            }
            if l.line() == Line_::Running {
                l.client.send_queue().set_enabled(true).await;
            }
        }
    }));
}

/// The server says the session is over.
fn signed_out(live: &Arc<Live>) {
    let l = live.clone();
    let mut rx = live.client.subscribe_to_session_changes();
    live.keep(engine::go(async move {
        while let Ok(c) = rx.recv().await {
            if let matrix_sdk::SessionChange::UnknownToken(_) = c {
                l.set_line(Line_::SignedOut);
                if let Some(s) = l.sync.lock().await.as_ref() {
                    s.stop().await;
                }
            }
        }
    }));
}

/// What can wait until the account is up.
async fn later(l: Arc<Live>) {
    // the name on the vault's door, for the next start
    if let Ok(n) = l.client.account().get_display_name().await {
        let n = n.unwrap_or_default();
        if vault::accounts().iter().any(|a| a.id == l.id && a.name != n) {
            let _ = vault::change(&l.id, |a| a.name = n);
            tell(Event::Accounts);
        }
    }
    // has the server learnt the quick sync, or lost it? For the next start.
    let has = l.client.available_sliding_sync_versions().await;
    let native = if has.iter().any(|v| matches!(v, Version::Stable)) { "stable" } else { has.first().map(quick_words).unwrap_or("") };
    if vault::accounts().iter().any(|a| a.id == l.id && a.sliding != native) && l.line() == Line_::Running {
        let _ = vault::change(&l.id, |a| a.sliding = native.into());
    }
}

pub async fn stop(l: &Arc<Live>) {
    #[cfg(not(phone))]
    super::calls::session::end(&l.id).await;
    if let Some(s) = l.sync.lock().await.take() {
        s.stop().await;
    }
    if let Ok(mut t) = l.tasks.lock() {
        for t in t.drain(..) {
            t.abort();
        }
    }
}

/// Signs an account out: the server forgets this device, and this computer
/// forgets the account.
pub async fn sign_out(id: String) -> Result<(), String> {
    let mut left = Ok(());
    if let Some(l) = engine::take(&id) {
        stop(&l).await;
        if l.line() != Line_::SignedOut {
            let bye = tokio::time::timeout(Duration::from_secs(12), l.client.logout()).await;
            if !matches!(bye, Ok(Ok(()))) {
                left = Err("Signed out here, but the server couldn’t be reached. Remove the device “Tubcal” from another Matrix app.".into());
            }
        }
    }
    // the stores let go of their files when the last of the client is gone
    tokio::time::sleep(Duration::from_millis(200)).await;
    vault::remove(&id)?;
    tell(Event::Accounts);
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_a_name_an_address_or_a_whole_id() {
        assert_eq!(server_of(" matrix.org "), "matrix.org");
        assert_eq!(server_of("@anna:example.org"), "example.org");
        assert_eq!(server_of("@anna:example.org:8448"), "example.org:8448");
        assert_eq!(server_of("https://chat.example.org/"), "https://chat.example.org");
    }

    #[test]
    fn only_this_computer_goes_without_tls() {
        for ok in ["https://matrix.org", "http://localhost:8008", "http://127.0.0.1:8008", "http://[::1]:8008"] {
            assert!(safe(&Url::parse(ok).unwrap()).is_ok(), "{ok}");
        }
        for no in ["http://matrix.org", "http://192.168.1.4:8008", "http://localhost.example.org", "ftp://localhost"] {
            assert!(safe(&Url::parse(no).unwrap()).is_err(), "{no}");
        }
    }

    #[test]
    fn a_device_says_nothing_about_the_computer() {
        assert_eq!(DEVICE, "Tubcal");
    }
}

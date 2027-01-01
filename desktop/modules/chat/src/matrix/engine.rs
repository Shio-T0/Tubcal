//! The runtime, and the accounts that are running in it.

use super::rooms::{Card, Space};
use super::talk::Line;
use super::verify::Check;
use matrix_sdk::Client;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId, RoomId};
use matrix_sdk_ui::spaces::SpaceService;
use matrix_sdk_ui::sync_service::SyncService;
use std::future::Future;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};
use std::time::SystemTime;
use tokio::runtime::Runtime;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// How the room is set, as far as this side needs to know. Everything that
/// tells others something about you starts off.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rules {
    /// Others see how far you've read.
    pub receipts: bool,
    /// Others see that you're writing.
    pub typing: bool,
    /// Messages only go to devices their owner has confirmed.
    pub strict: bool,
    /// Where a picture was taken, and with what, is taken out before it's sent.
    pub strip: bool,
    /// Invitations show the picture their sender chose.
    pub invite_pictures: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { receipts: false, typing: false, strict: true, strip: true, invite_pictures: false }
    }
}

static RULES: RwLock<Option<Rules>> = RwLock::new(None);

pub fn rules() -> Rules {
    RULES.read().ok().and_then(|r| *r).unwrap_or_default()
}

pub fn set_rules(r: Rules) {
    if let Ok(mut x) = RULES.write() {
        *x = Some(r);
    }
}

/// How an account is doing.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Line_ {
    Starting,
    Running,
    /// No way to the server at the moment. It keeps trying.
    Offline,
    /// The server ended the session: sign in again.
    SignedOut,
}

/// What can be told to the interface.
pub enum Event {
    /// An account came, went or changed.
    Accounts,
    Rooms(String, Vec<Card>),
    Spaces(String, Vec<Space>),
    /// The open conversation: its lines, and whether there's more above.
    Lines { talk: u64, lines: Vec<(String, Arc<Line>)>, more: bool, loading: bool },
    Typing { talk: u64, names: Vec<String> },
    /// Something new was said, here or by you.
    Ripple { talk: u64, mine: bool },
    Verify(Option<Check>),
    /// Somebody's identity is new, or not what it was, as this account sees it.
    Identities(String),
    Notice(Notice),
    /// From another module here to the same one at a friend's, or back.
    Letters(Vec<super::letters::Letter>),
    /// Said to this device by another.
    #[cfg(not(phone))]
    Whisper(super::whisper::Whisper),
    /// The calls going on in an account's conversations, all of them each time.
    Calls(String, Vec<super::calls::Going>),
    /// Somebody calls; and a call that rang doesn't any more.
    Ring(super::calls::Ring),
    Quiet(String),
    /// One of yours couldn't go out, and why.
    Unsent { account: String, room: String, body: serde_json::Value, why: String },
    Say(String),
}

/// Something worth telling the desktop about.
#[derive(Clone, Debug)]
pub struct Notice {
    pub account: String,
    pub room: String,
    pub room_name: String,
    pub who: String,
    pub direct: bool,
    pub words: String,
    pub invite: bool,
}

/// An account that's signed in and running.
pub struct Live {
    pub id: String,
    pub user: OwnedUserId,
    pub client: Client,
    pub sync: tokio::sync::Mutex<Option<Arc<SyncService>>>,
    pub spaces: tokio::sync::OnceCell<SpaceService>,
    pub line: Mutex<Line_>,
    pub cards: Mutex<Vec<Card>>,
    pub trees: Mutex<Vec<Space>>,
    pub tasks: Mutex<Vec<JoinHandle<()>>>,
    /// This device: "yes", "no" or "" while it isn't known.
    pub verified: Mutex<&'static str>,
    /// A room followed as closely as the open one: a check goes on in it.
    pub also: Mutex<Option<OwnedRoomId>>,
    pub looking: Mutex<Option<OwnedRoomId>>,
    /// The one you're in a call in.
    pub calling: Mutex<Option<OwnedRoomId>>,
    /// The one beside what you're watching.
    pub beside: Mutex<Option<OwnedRoomId>>,
    pub calls: super::calls::Board,
    /// Rung each time the connection is there again.
    pub back: tokio::sync::Notify,
    pub recovery: Mutex<&'static str>,
}

impl Live {
    pub fn room(&self, id: &str) -> Result<matrix_sdk::Room, String> {
        let id = RoomId::parse(id).map_err(|_| "That isn’t a room’s address.".to_string())?;
        self.client.get_room(&id).ok_or_else(|| "That conversation is no longer here.".into())
    }

    pub fn line(&self) -> Line_ {
        self.line.lock().map(|l| l.clone()).unwrap_or(Line_::Starting)
    }

    pub fn set_line(&self, l: Line_) {
        if let Ok(mut x) = self.line.lock() {
            if *x == l {
                return;
            }
            if l == Line_::Running {
                self.back.notify_one();
            }
            *x = l;
        }
        tell(Event::Accounts);
    }

    pub fn keep(&self, t: JoinHandle<()>) {
        if let Ok(mut x) = self.tasks.lock() {
            x.push(t);
        }
    }

    /// The server sends more of the rooms you're in, and first.
    pub async fn look_at(&self, room: &OwnedRoomId) {
        if let Ok(mut l) = self.looking.lock() {
            *l = Some(room.clone());
        }
        self.look().await;
    }

    pub async fn look_also(&self, room: Option<OwnedRoomId>) {
        if let Ok(mut l) = self.also.lock() {
            *l = room;
        }
        self.look().await;
    }

    #[cfg(not(phone))]
    pub async fn calls_in(&self, room: Option<OwnedRoomId>) {
        if let Ok(mut l) = self.calling.lock() {
            *l = room;
        }
        self.look().await;
    }

    #[cfg(not(phone))]
    pub async fn look_beside(&self, room: Option<OwnedRoomId>) {
        if let Ok(mut l) = self.beside.lock() {
            *l = room;
        }
        self.look().await;
    }

    async fn look(&self) {
        let mut rooms: Vec<OwnedRoomId> = vec![];
        for m in [&self.looking, &self.also, &self.calling, &self.beside] {
            if let Some(r) = m.lock().ok().and_then(|l| l.clone()).filter(|r| !rooms.contains(r)) {
                rooms.push(r);
            }
        }
        let rooms: Vec<&RoomId> = rooms.iter().map(|r| &**r).collect();
        if let Some(s) = self.sync.lock().await.as_ref() {
            s.room_list_service().set_room_subscriptions(&rooms).await;
        }
    }
}

static LIVES: RwLock<Vec<Arc<Live>>> = RwLock::new(Vec::new());

pub fn lives() -> Vec<Arc<Live>> {
    LIVES.read().map(|l| l.clone()).unwrap_or_default()
}

pub fn live(id: &str) -> Option<Arc<Live>> {
    lives().into_iter().find(|l| l.id == id)
}

pub fn need(id: &str) -> Result<Arc<Live>, String> {
    live(id).ok_or_else(|| "That account isn’t running.".into())
}

pub fn add(l: Arc<Live>) {
    if let Ok(mut x) = LIVES.write() {
        x.retain(|o| o.id != l.id);
        x.push(l);
    }
    tell(Event::Accounts);
}

pub fn take(id: &str) -> Option<Arc<Live>> {
    let mut x = LIVES.write().ok()?;
    let at = x.iter().position(|l| l.id == id)?;
    Some(x.remove(at))
}

static RT: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();
static HANDLE: OnceLock<tokio::runtime::Handle> = OnceLock::new();

/// The runtime, started the first time anyone needs it: a Tubcal with nobody
/// signed in has no threads waiting for messages.
pub fn rt() -> tokio::runtime::Handle {
    HANDLE
        .get_or_init(|| {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(3)
                .max_blocking_threads(24)
                .thread_name("tubcal-chat")
                .thread_stack_size(4 * 1024 * 1024)
                .enable_all()
                .build()
                .expect("threads for the chats");
            let h = rt.handle().clone();
            let _ = RT.set(Mutex::new(Some(rt)));
            h
        })
        .clone()
}

pub fn go(f: impl Future<Output = ()> + Send + 'static) -> JoinHandle<()> {
    rt().spawn(f)
}

/// Runs something over there and hands the answer back here, on the interface
/// thread.
#[cfg(not(phone))]
pub fn ask<T: Send + 'static>(f: impl Future<Output = T> + Send + 'static, done: impl FnOnce(T) + 'static) {
    let h = rt().spawn(f);
    let _ = slint::spawn_local(async move {
        if let Ok(v) = h.await {
            done(v);
        }
    });
}

/// Tells the interface.
#[cfg(not(phone))]
pub fn tell(e: Event) {
    let _ = slint::invoke_from_event_loop(move || crate::chat::on_event(e));
}

/// On a phone the interface is Kotlin's: `chat` passes it on from any thread.
#[cfg(phone)]
pub fn tell(e: Event) {
    crate::chat::on_event(e);
}

/// Opens a page of the server's in your browser.
pub fn browse(url: &str) -> Result<(), String> {
    #[cfg(not(phone))]
    return open::that_detached(url).map_err(|_| "Your browser didn’t open.".into());
    #[cfg(phone)]
    {
        crate::chat::browse(url);
        Ok(())
    }
}

/// Whether the connections rest. A phone lets go of them while nobody's looking;
/// what waits to be read stays with the server.
static REST: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));

pub fn resting() -> watch::Receiver<bool> {
    REST.subscribe()
}

/// Lets go of the connections, or takes them up again. Said when they're already
/// up, it looks at once instead of when it would have.
#[cfg(phone)]
pub async fn rest(on: bool) {
    REST.send_replace(on);
    for l in lives() {
        if let Some(s) = l.sync.lock().await.as_ref() {
            if on { s.stop().await } else { s.start().await }
        }
    }
}

/// What was said before this isn't told of: it's in the list. Nothing here means
/// from when the account started.
static NEWS: Mutex<Option<SystemTime>> = Mutex::new(None);

pub fn news_from() -> Option<SystemTime> {
    NEWS.lock().ok().and_then(|n| *n)
}

/// A phone is asleep more than it's awake: what came meanwhile is news too.
#[cfg(phone)]
pub fn set_news_from(t: SystemTime) {
    if let Ok(mut n) = NEWS.lock() {
        *n = Some(t);
    }
}

/// Tubcal is closing: say goodbye to the servers, for a moment at most.
pub fn shutdown() {
    if HANDLE.get().is_none() {
        return;
    }
    let all: Vec<_> = LIVES.write().map(|mut l| l.drain(..).collect()).unwrap_or_default();
    let Some(rt) = RT.get().and_then(|r| r.lock().ok()?.take()) else { return };
    rt.block_on(async {
        let stop = async {
            for l in all {
                super::account::stop(&l).await;
            }
        };
        let _ = tokio::time::timeout(std::time::Duration::from_millis(1500), stop).await;
    });
    rt.shutdown_timeout(std::time::Duration::from_millis(500));
}

/// What went wrong, in words.
pub fn words(e: &matrix_sdk::Error) -> String {
    use matrix_sdk::Error as E;
    match e {
        E::Http(h) => http_words(h),
        E::AuthenticationRequired => "You’re signed out of this account.".into(),
        E::NoOlmMachine => "Encryption isn’t ready yet. Try again in a moment.".into(),
        E::WrongRoomState(_) => "You’re no longer in this conversation.".into(),
        other => {
            let s = other.to_string();
            if let Some(w) = session_words(&s) { w.into() } else { short(&s) }
        }
    }
}

/// Why a message didn't go out when the reason is a key that can't be shared.
pub fn session_words(s: &str) -> Option<&'static str> {
    if s.contains("unverified device") || s.contains("device is not verified") || s.contains("cross-signing") || s.contains("Cross-signing") || s.contains("cross signing") || s.contains("Own verification is required") {
        Some("Confirm this device first. Messages only go out from confirmed ones.")
    } else if s.contains("changed their identity") || s.contains("previously verified") || s.contains("verified user") {
        Some("Not sent: someone here is no longer verified. Open their profile, then send it again.")
    } else if s.contains("Media content disappeared") {
        Some("The file is no longer on this computer. Delete this message and attach it again.")
    } else {
        None
    }
}

pub fn http_words(h: &matrix_sdk::HttpError) -> String {
    use matrix_sdk::ruma::api::error::ErrorKind as K;
    // it was given a password, and asks again
    if h.as_uiaa_response().is_some() {
        return "That isn’t your account’s password.".into();
    }
    if let Some(k) = h.client_api_error_kind() {
        return match k {
            K::Forbidden => server_words(h).unwrap_or_else(|| "The server doesn’t allow that.".into()),
            K::LimitExceeded(_) => "The server is limiting requests. Try again in a minute.".into(),
            K::NotFound => "The server doesn’t have that.".into(),
            K::TooLarge => "That’s too big for this server.".into(),
            K::UserDeactivated => "This account was closed.".into(),
            K::UnknownToken(_) => "You’re signed out of this account.".into(),
            _ => server_words(h).unwrap_or_else(|| "The server refused.".into()),
        };
    }
    let s = h.to_string();
    if s.contains("error sending request") || s.contains("dns") || s.contains("connect") || s.contains("timed out") || s.contains("timeout") {
        "The server can’t be reached.".into()
    } else {
        short(&s)
    }
}

/// The sentence the server gave, if it gave one worth showing.
fn server_words(h: &matrix_sdk::HttpError) -> Option<String> {
    let e = h.as_client_api_error()?;
    let matrix_sdk::ruma::api::error::ErrorBody::Standard(b) = &e.body else { return None };
    let m = b.message.trim().to_string();
    (!m.is_empty() && m.len() < 200).then(|| format!("The server says: {m}"))
}

pub fn short(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 180 { s.chars().take(180).chain("…".chars()).collect() } else { s }
}

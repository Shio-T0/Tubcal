//! The call you're in, on this device. It says in the room that you're there and
//! takes it back, hands your key to the others and theirs to whoever plays the
//! sound, and gets a pass for each server that carries somebody. One at a time.
//!
//! Your homeserver is asked beforehand to say that you left (a delayed event), and
//! told every few seconds to wait: a computer that stops isn't in the call for hours.

use super::keys::{Heard, Holder, Own, Share, Whose, fresh};
use super::passes::{self, Asker, Pass};
use super::wire::{self, Carrier, Member};
use super::{allowed, now_ms, who};
use crate::matrix::engine::{self, Line_, Live, rules, session_words, words};
use crate::matrix::{media, verify};
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::EncryptionInfo;
use matrix_sdk::ruma::api::client::delayed_events::{DelayParameters, delayed_state_event, update_delayed_event};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::{AnyToDeviceEvent, AnyToDeviceEventContent, StateEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{DeviceId, OwnedRoomId, RoomId, UserId};
use matrix_sdk_base::crypto::CollectStrategy;
use serde_json::{Value, json, value::to_raw_value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tubcal_core::calls::{Line, Media, Seat, Stage, Way};
use update_delayed_event::UpdateAction;

/// After this long without a word from here, the server says you left.
const SILENT: Duration = Duration::from_secs(20);
const WORD: Duration = Duration::from_secs(5);
/// How long you're in without saying it again: with a server that says you left by
/// itself, and with one that doesn't.
const LASTS: i64 = 4 * 3600 * 1000;
const LASTS_ALONE: i64 = 3600 * 1000;
/// A new key is used once it has had time to arrive.
const ARRIVES: Duration = Duration::from_secs(5);
/// Between two people it's over when the other has been gone for this long.
const GONE: Duration = Duration::from_secs(3);
/// Somebody's key should be here by then.
const KEY_LATE: Duration = Duration::from_secs(10);

enum Do {
    Join,
    Leave,
    Broken(u32),
    Key(Whose, u8, Vec<u8>),
    Refused(String, String),
    Found(Result<Vec<Carrier>, String>),
    /// A pass came, or didn't.
    Pass(u32, Result<Pass, String>),
    Again(u32),
    /// A key went out: who didn't get it for want of a connection, and who can't have it.
    Shared { missed: Vec<Holder>, shut: Vec<Holder> },
    Use(u8, Vec<u8>),
    /// Look at everything once more.
    Look,
}

/// The end of it that others hold.
pub struct Session {
    account: String,
    room: OwnedRoomId,
    tx: UnboundedSender<Do>,
    rx: Mutex<Option<UnboundedReceiver<Do>>>,
    inside: AtomicBool,
    done: tokio::sync::watch::Sender<bool>,
}

static NOW: Mutex<Option<Arc<Session>>> = Mutex::new(None);

fn now() -> Option<Arc<Session>> {
    NOW.lock().ok()?.clone()
}

/// This device is in that room's call.
pub fn is_in(account: &str, room: &RoomId) -> bool {
    now().is_some_and(|s| s.account == account && *s.room == *room && s.inside.load(Ordering::Relaxed))
}

pub(super) fn refused(account: &str, room: &RoomId, ring: &str, by: &str) {
    if let Some(s) = now().filter(|s| s.account == account && *s.room == *room) {
        s.tell(Do::Refused(ring.into(), by.into()));
    }
}

/// Leaves the call an account is in, and waits until that's said. For when the
/// account stops.
pub async fn end(account: &str) {
    let Some(s) = now().filter(|s| s.account == account) else { return };
    let mut done = s.done.subscribe();
    s.tell(Do::Leave);
    let _ = tokio::time::timeout(Duration::from_millis(1200), done.wait_for(|d| *d)).await;
}

/// Keys come from device to device, for the call you're in.
pub(super) fn listen(live: &Arc<Live>) {
    let id = live.id.clone();
    live.client.add_event_handler(move |raw: Raw<AnyToDeviceEvent>, info: Option<EncryptionInfo>| {
        let id = id.clone();
        async move {
            let kind = raw.get_field::<String>("type").ok().flatten();
            if kind.as_deref() != Some(wire::KEYS) {
                return;
            }
            // one that came in the clear could be anybody's
            let (Some(i), Some(s)) = (info, now().filter(|s| s.account == id)) else { return };
            let (Ok(Some(sender)), Ok(Some(c))) = (raw.get_field::<String>("sender"), raw.get_field::<Value>("content")) else { return };
            let Some(k) = wire::key_heard(&sender, &c) else { return };
            let theirs = i.sender.as_str() == sender && i.sender_device.as_ref().is_none_or(|d| d.as_str() == k.device);
            if theirs && k.room == s.room.as_str() {
                s.tell(Do::Key(Whose { user: sender, device: k.device, member: k.member }, k.index, k.key));
            }
        }
    });
}

impl Session {
    pub fn new(account: &str, room: &str) -> Result<Arc<Session>, String> {
        let room = RoomId::parse(room).map_err(|_| "That isn’t a room’s address.")?;
        let (tx, rx) = unbounded_channel();
        Ok(Arc::new(Session { account: account.into(), room, tx, rx: Mutex::new(Some(rx)), inside: AtomicBool::new(false), done: Default::default() }))
    }

    fn tell(&self, d: Do) {
        let _ = self.tx.send(d);
    }

    /// Begins, now that there's somebody to play the sound.
    pub fn run(self: &Arc<Self>, media: Arc<dyn Media>, direct: bool, video: bool) {
        let Some(rx) = self.rx.lock().ok().and_then(|mut r| r.take()) else { return };
        let before = NOW.lock().ok().and_then(|mut n| n.replace(self.clone()));
        if let Some(b) = before {
            b.tell(Do::Leave);
        }
        let s = self.clone();
        engine::go(async move {
            match Actor::new(&s, media.clone(), direct, video) {
                Ok(mut a) => {
                    let why = a.run(rx).await;
                    s.inside.store(false, Ordering::Relaxed);
                    a.l.calls_in(None).await;
                    media.over(why);
                }
                Err(e) => media.over(Some(e)),
            }
            if let Ok(mut n) = NOW.lock()
                && n.as_ref().is_some_and(|x| Arc::ptr_eq(x, &s))
            {
                *n = None;
            }
            s.done.send_replace(true);
        });
    }
}

impl Line for Session {
    fn join(&self) {
        self.tell(Do::Join);
    }
    fn leave(&self) {
        self.tell(Do::Leave);
    }
    fn broken(&self, way: u32) {
        self.tell(Do::Broken(way));
    }
}

/// The way to a server that carries somebody.
struct Path {
    id: u32,
    /// What it's called: people name one server in more than one way.
    names: Vec<Carrier>,
    /// Where it turned out to be.
    at: Option<String>,
    mine: bool,
    tries: u32,
    /// When it last broke, and how often in a row.
    broke: Option<(Instant, u32)>,
    why: Option<String>,
}

impl Path {
    fn goes_to(&self, c: &Carrier) -> bool {
        self.names.iter().any(|n| n.same(c))
    }
}

/// Two ways to one server, known by its address: which of them stays. A server lets one
/// name in once, and two would throw each other out for ever. The number that goes.
fn one_way(paths: &mut Vec<Path>, id: u32, at: &str) -> Option<u32> {
    let twin = paths.iter().find(|p| p.id != id && p.at.as_deref() == Some(at))?.id;
    // yours stays, else the one that's already there
    let (stays, goes) = match paths.iter().any(|p| p.id == id && p.mine) {
        true => (id, twin),
        false => (twin, id),
    };
    let gone = paths.remove(paths.iter().position(|p| p.id == goes)?);
    paths.iter_mut().find(|p| p.id == stays)?.names.extend(gone.names);
    Some(goes)
}

/// How long to wait before it's tried again: not at all the first time, then longer and
/// longer while it keeps breaking.
fn pause(broke: &mut Option<(Instant, u32)>) -> Duration {
    let n = broke.filter(|(t, _)| t.elapsed() < Duration::from_secs(60)).map_or(0, |(_, n)| n + 1);
    *broke = Some((Instant::now(), n));
    if n == 0 { Duration::ZERO } else { Duration::from_secs((1u64 << n.min(5)).min(30)) }
}

struct Actor {
    l: Arc<Live>,
    room: Room,
    s: Arc<Session>,
    media: Arc<dyn Media>,
    direct: bool,
    video: bool,
    sealed: bool,
    asker: Asker,
    /// The servers of your homeserver's, and the one you speak through.
    ours: Vec<Carrier>,
    found: bool,
    /// Why it isn't known who carries calls.
    unfound: Option<String>,
    carrier: Option<Carrier>,
    inside: bool,
    own: Own,
    heard: Heard,
    /// One round of keys is on its way; another is wanted after it.
    sharing: bool,
    share_again: bool,
    shut: Vec<Holder>,
    paths: Vec<Path>,
    next: u32,
    /// The event the server sends when it hears nothing more from here.
    later: Option<String>,
    later_old: bool,
    word: Instant,
    /// Your own event: when it was sent, since when you're in, until when it says so.
    said: Instant,
    shown: bool,
    since: Option<i64>,
    until: i64,
    lasts: i64,
    /// The ring that went out, and until when it rings.
    ring: Option<(String, i64)>,
    met: bool,
    gone: Option<Instant>,
    first_seen: HashMap<String, Instant>,
    seats: Vec<Seat>,
    stage: Option<Stage>,
    people: HashMap<String, super::Person>,
}

impl Actor {
    fn new(s: &Arc<Session>, media: Arc<dyn Media>, direct: bool, video: bool) -> Result<Actor, String> {
        let l = engine::need(&s.account)?;
        let room = l.room(s.room.as_str())?;
        let device = l.client.device_id().ok_or("You’re signed out of this account.")?.to_string();
        let member = wire::member_id(l.user.as_str(), &device);
        Ok(Actor {
            sealed: room.encryption_state().is_encrypted(),
            asker: Asker { live: l.clone(), room: s.room.clone(), device, member },
            l,
            room,
            s: s.clone(),
            media,
            direct,
            video,
            ours: vec![],
            found: false,
            unfound: None,
            carrier: None,
            inside: false,
            own: Own::new(now_ms(), fresh),
            heard: Heard::default(),
            sharing: false,
            share_again: false,
            shut: vec![],
            paths: vec![],
            next: 1,
            later: None,
            later_old: false,
            word: Instant::now(),
            said: Instant::now(),
            shown: false,
            since: None,
            until: 0,
            lasts: LASTS,
            ring: None,
            met: false,
            gone: None,
            first_seen: HashMap::new(),
            seats: vec![],
            stage: None,
            people: HashMap::new(),
        })
    }

    /// Something that takes a while, told of when it's done.
    fn soon(&self, after: Duration, d: Do) {
        let s = self.s.clone();
        engine::go(async move {
            tokio::time::sleep(after).await;
            s.tell(d);
        });
    }

    fn me(&self) -> (&str, &str) {
        (self.l.user.as_str(), &self.asker.device)
    }

    /// Everybody in it, and whether you are, as the room has it.
    fn there(&self) -> (Vec<Member>, Option<Member>) {
        let (user, device) = self.me();
        let (mine, others): (Vec<_>, Vec<_>) = self.l.calls.of(&self.s.room).into_iter().partition(|m| m.user == user && m.device == device);
        (others, mine.into_iter().next())
    }

    /// Until it's over. The answer is why, if that isn't plain.
    async fn run(&mut self, mut rx: UnboundedReceiver<Do>) -> Option<String> {
        self.l.calls_in(Some(self.s.room.clone())).await;
        let (l, s) = (self.l.clone(), self.s.clone());
        engine::go(async move { s.tell(Do::Found(passes::servers(&l).await)) });
        let mut turn = self.l.calls.changes();
        let mut wanted = false;
        self.look().await;
        loop {
            let tick = Duration::from_millis(if self.inside { 500 } else { 5000 });
            let d = tokio::select! {
                d = rx.recv() => match d { Some(d) => d, None => return self.exit(None).await },
                _ = turn.changed() => Do::Look,
                _ = tokio::time::sleep(tick) => Do::Look,
            };
            match d {
                Do::Join => wanted = true,
                Do::Leave => return self.exit(None).await,
                Do::Found(l) => {
                    match l {
                        Ok(l) => self.ours = l,
                        Err(e) => self.unfound = Some(e),
                    }
                    self.found = true;
                    // said before you've pressed anything
                    if let Err(e) = self.options() {
                        return self.exit(Some(e)).await;
                    }
                    self.through();
                }
                Do::Key(w, i, k) => {
                    // the one who's in, or on the way in: nobody else's is kept
                    if let Ok(u) = <&UserId>::try_from(w.user.as_str())
                        && self.room.get_member_no_sync(u).await.ok().flatten().is_none_or(|m| matches!(m.membership(), matrix_sdk::ruma::events::room::member::MembershipState::Join))
                    {
                        self.heard.put(w, i, k);
                    }
                }
                Do::Refused(ring, by) => {
                    if self.direct && !self.met && self.ring.as_ref().is_some_and(|r| r.0 == ring) {
                        let name = self.person(&by).await.name;
                        return self.exit(Some(format!("{name} can’t talk now."))).await;
                    }
                }
                Do::Pass(id, r) => self.passed(id, r),
                Do::Broken(id) => {
                    if let Some(p) = self.paths.iter_mut().find(|p| p.id == id) {
                        match pause(&mut p.broke) {
                            Duration::ZERO => self.ask(id),
                            t => self.soon(t, Do::Again(id)),
                        }
                    }
                }
                Do::Again(id) => self.ask(id),
                Do::Shared { missed, shut } => {
                    self.sharing = false;
                    self.own.missed(&missed);
                    self.shut.extend(shut);
                    if !missed.is_empty() {
                        self.soon(Duration::from_secs(3), Do::Look);
                    }
                    if std::mem::take(&mut self.share_again) {
                        self.share();
                    }
                }
                Do::Use(i, k) => {
                    // the newest by now may be another
                    if self.own.now().0 == i {
                        self.use_key(i, &k);
                    }
                }
                Do::Look => {}
            }
            if wanted && self.found && !self.inside {
                wanted = false;
                if let Err(e) = self.enter().await {
                    return self.exit(Some(e)).await;
                }
            }
            if self.inside
                && let Err(e) = self.keep().await
            {
                return self.exit(Some(e)).await;
            }
            self.look().await;
            if self.gone.is_some_and(|t| t.elapsed() >= GONE) {
                return self.exit(None).await;
            }
        }
    }

    // ── in ──────────────────────────────────────────────────────────────────

    async fn enter(&mut self) -> Result<(), String> {
        self.media.stage(Stage::Joining);
        if self.l.line() == Line_::SignedOut {
            return Err("You’re signed out of this account.".into());
        }
        if self.sealed && rules().strict && self.l.verified.lock().is_ok_and(|v| *v == "no") {
            return Err("Confirm this device first: calls only go to and from confirmed ones.".into());
        }
        if verify::held(&self.l, &self.room).await {
            return Err("Somebody here is no longer verified. Open their profile first.".into());
        }
        if !allowed(&self.l, &self.room).await {
            return Err("Whoever runs this conversation doesn’t let you call here.".into());
        }
        let (others, _) = self.there();
        let options = self.options()?;
        let mut last = String::new();
        let mut open = None;
        for c in options.into_iter().take(4) {
            let ours = self.is_ours(&c);
            match self.asker.pass(&c, true, ours).await {
                Ok(p) => {
                    open = Some((c, p));
                    break;
                }
                Err(e) => last = e,
            }
        }
        let Some((c, pass)) = open else { return Err(last) };
        self.carrier = Some(c.clone());
        self.through();
        self.leave_later().await;
        let event = self.say_here().await?;
        self.inside = true;
        self.s.inside.store(true, Ordering::Relaxed);
        // your own way first, or the look round would go there a second time for the others,
        // and a server lets one name in once
        let id = self.path(c, true);
        self.paths.iter_mut().filter(|p| p.id == id).for_each(|p| p.at = Some(pass.url.clone()));
        // then the seats: a key is only taken for somebody who's there
        self.look().await;
        let (i, k) = self.own.now();
        let k = k.to_vec();
        self.use_key(i, &k);
        self.media.way(Way { id, url: pass.url, pass: pass.jwt, mine: true });
        if others.is_empty() {
            let at = now_ms();
            let mut w = String::new();
            match self.room.send_raw(wire::RING, wire::ring(&event, self.direct, self.video, at)).await {
                Ok(r) => self.ring = Some((r.response.event_id.to_string(), at + wire::RINGS)),
                Err(e) => w = words(&e),
            }
            if !w.is_empty() {
                engine::tell(engine::Event::Say(format!("You’re in the call, but the others weren’t called: {w}")));
            }
        }
        Ok(())
    }

    /// Who could carry it: your own server's, else the one somebody in it already uses.
    fn options(&self) -> Result<Vec<Carrier>, String> {
        let mut l = self.ours.clone();
        l.extend(self.there().0.iter().filter_map(|m| m.carrier().cloned()));
        if l.is_empty() {
            return Err(self.unfound.clone().unwrap_or_else(|| "Your Matrix server doesn’t carry calls. Its owner can add that (it’s called MatrixRTC).".into()));
        }
        Ok(l)
    }

    fn is_ours(&self, c: &Carrier) -> bool {
        self.ours.iter().any(|o| o.same(c))
    }

    /// The servers that carry it, by name: yours and the others'.
    fn through(&self) {
        let mut l: Vec<String> = vec![];
        let (others, _) = self.there();
        let first = self.carrier.as_ref().or(self.ours.first());
        for c in first.into_iter().chain(others.iter().filter_map(|m| m.carrier())) {
            let h = c.host();
            if !h.is_empty() && !l.contains(&h) {
                l.push(h);
            }
        }
        self.media.through(l.join(", "));
    }

    /// Says in the room that you're here.
    async fn say_here(&mut self) -> Result<String, String> {
        let Some(c) = &self.carrier else { return Err(String::new()) };
        self.lasts = if self.later.is_some() { LASTS } else { LASTS_ALONE };
        let now = now_ms();
        let expires = self.since.map_or(self.lasts, |t| now - t + self.lasts);
        let (user, device) = self.me();
        let content = wire::here(user, device, self.s.room.as_str(), c, self.video, expires, self.since);
        let key = wire::state_key(user, device);
        let r = self.room.send_state_event_raw(wire::MEMBER, &key, content).await.map_err(|e| words(&e))?;
        self.said = Instant::now();
        self.shown = false;
        self.until = now + self.lasts;
        Ok(r.event_id.to_string())
    }

    // ── staying ─────────────────────────────────────────────────────────────

    /// Has the server say that you left, unless it hears from here in time. Many
    /// can't: then your event runs out by itself.
    async fn leave_later(&mut self) {
        self.later = None;
        // one that doesn't know it would take the event for one to be sent now
        let can = self.l.client.unstable_features().await.is_ok_and(|f| f.iter().any(|f| f.as_str() == "org.matrix.msc4140"));
        if !can {
            return;
        }
        let (user, device) = self.me();
        let empty = Raw::from_json(to_raw_value(&json!({})).expect("an empty object"));
        let q = delayed_state_event::msc4140::Request::new_raw(
            self.s.room.clone(),
            wire::state_key(user, device),
            StateEventType::from(wire::MEMBER),
            DelayParameters::Timeout { timeout: SILENT },
            empty,
        );
        self.later = self.l.client.send(q).await.ok().map(|r| r.delay_id);
        self.word = Instant::now();
    }

    async fn delayed(&mut self, a: UpdateAction) -> Result<(), matrix_sdk::HttpError> {
        let Some(id) = self.later.clone() else { return Ok(()) };
        if !self.later_old {
            match self.l.client.send(update_delayed_event::msc4140_v2::Request::new(id.clone(), a.clone())).await {
                Err(e) if matches!(e.client_api_error_kind(), Some(ErrorKind::Unrecognized)) => self.later_old = true,
                r => return r.map(|_| ()),
            }
        }
        self.l.client.send(update_delayed_event::msc4140_v1::Request::new(id, a)).await.map(|_| ())
    }

    /// What has to be said again so that you stay in.
    async fn keep(&mut self) -> Result<(), String> {
        if self.l.line() == Line_::SignedOut {
            return Err("You’re signed out of this account.".into());
        }
        let mut again = false;
        if self.later.is_some() && self.word.elapsed() >= WORD {
            self.word = Instant::now();
            let r = tokio::time::timeout(Duration::from_secs(4), self.delayed(UpdateAction::Restart)).await;
            if let Ok(Err(e)) = r
                && matches!(e.client_api_error_kind(), Some(ErrorKind::NotFound))
            {
                // it was sent: for a while nothing got through from here
                self.leave_later().await;
                again = true;
            }
        }
        let (_, mine) = self.there();
        match mine {
            Some(m) => {
                self.shown = true;
                self.since.get_or_insert(m.since);
            }
            // it was there, and isn't any more
            None if self.shown && self.said.elapsed() > Duration::from_secs(3) => again = true,
            None => {}
        }
        if self.until - now_ms() < self.lasts / 4 {
            // said again before it runs out, with the time you came
            self.until = now_ms() + self.lasts;
            again = true;
        }
        if again {
            if !self.shown {
                self.since = None;
            }
            if let Err(e) = self.say_here().await {
                // no connection right now: once more in a moment
                self.said = Instant::now();
                self.shown = true;
                eprintln!("tubcal: chat: a call couldn't say it's still there: {e}");
            }
        }
        Ok(())
    }

    // ── the others ──────────────────────────────────────────────────────────

    async fn person(&mut self, id: &str) -> super::Person {
        if let Some(p) = self.people.get(id) {
            return p.clone();
        }
        let p = who(&self.room, id).await;
        self.people.insert(id.into(), p.clone());
        p
    }

    async fn look(&mut self) {
        let (others, _) = self.there();
        self.met |= self.inside && !others.is_empty();
        let mut seats = vec![];
        if self.inside {
            let (user, device) = (self.l.user.to_string(), self.asker.device.clone());
            let p = self.person(&user).await;
            let names = wire::names(&user, &device, &self.asker.member);
            seats.push(self.seat(&user, &device, p, names, true));
        }
        self.first_seen.retain(|k, _| others.iter().any(|m| seat_id(&m.user, &m.device) == *k));
        for m in &others {
            let id = seat_id(&m.user, &m.device);
            let seen = *self.first_seen.entry(id).or_insert_with(Instant::now);
            let p = self.person(&m.user).await;
            let mut seat = self.seat(&m.user, &m.device, p, wire::names(&m.user, &m.device, &m.id), false);
            if self.inside {
                (seat.trouble, seat.far) = (self.trouble(m, seen), self.far(m));
            }
            seats.push(seat);
        }
        if seats != self.seats {
            // who left takes their keys along
            let gone: Vec<Whose> = self.seats.iter().filter(|s| !s.mine && !seats.iter().any(|n| n.id == s.id)).filter_map(|s| s.id.split_once('|')).map(|(d, u)| Whose { user: u.into(), device: d.into(), member: wire::member_id(u, d) }).collect();
            for g in gone {
                self.heard.forget(&g);
            }
            self.seats = seats.clone();
            self.media.seats(seats);
            self.through();
        }
        if !self.inside {
            return;
        }
        if self.sealed {
            for m in &others {
                let w = Whose { user: m.user.clone(), device: m.device.clone(), member: m.id.clone() };
                for (i, k) in self.heard.take(&w) {
                    self.media.key(&wire::names(&m.user, &m.device, &m.id), i, &k);
                }
            }
        }
        self.share();
        self.ways(&others);
        // where it stands
        let ringing = self.ring.as_ref().is_some_and(|r| r.1 > now_ms()) && !self.met;
        let stage = match others.is_empty() {
            false => Stage::On,
            true if ringing => Stage::Ringing,
            true => Stage::Alone,
        };
        if self.stage != Some(stage) {
            self.stage = Some(stage);
            self.media.stage(stage);
        }
        self.gone = match self.direct && self.met && others.is_empty() {
            true => self.gone.or_else(|| Some(Instant::now())),
            false => None,
        };
    }

    fn seat(&self, user: &str, device: &str, p: super::Person, names: Vec<String>, mine: bool) -> Seat {
        let face = p.avatar.as_deref().map(|a| media::face(&self.s.account, a)).unwrap_or_default();
        Seat { id: seat_id(user, device), who: user.into(), name: p.name, face, mine, names, ..Seat::default() }
    }

    /// Why somebody and you can't hear each other.
    fn trouble(&self, m: &Member, seen: Instant) -> String {
        if self.shut.iter().any(|h| h.user == m.user && h.device == m.device && h.since == m.since) {
            return "Their device isn’t confirmed, so it can’t hear you.".into();
        }
        let w = Whose { user: m.user.clone(), device: m.device.clone(), member: m.id.clone() };
        if self.sealed && seen.elapsed() > KEY_LATE && !self.heard.has(&w) {
            return "Their key hasn’t come yet, so you can’t hear them.".into();
        }
        String::new()
    }

    fn far(&self, m: &Member) -> String {
        match m.carrier() {
            Some(c) => self.paths.iter().find(|p| p.goes_to(c)).and_then(|p| p.why.clone()).unwrap_or_default(),
            None => "Their app speaks through a server Tubcal can’t use.".into(),
        }
    }

    // ── keys ────────────────────────────────────────────────────────────────

    fn use_key(&self, index: u8, key: &[u8]) {
        if self.sealed {
            let (user, device) = self.me();
            self.media.key(&wire::names(user, device, &self.asker.member), index, key);
            self.media.seal_with(index);
        }
    }

    /// Hands your key to whoever should have it, and a new one when it's time.
    fn share(&mut self) {
        if !self.sealed {
            return;
        }
        if self.sharing {
            self.share_again = true;
            return;
        }
        let (others, _) = self.there();
        let there: Vec<Holder> = others.iter().map(|m| Holder { user: m.user.clone(), device: m.device.clone(), since: m.since }).collect();
        self.shut.retain(|h| there.contains(h));
        let Some(share) = self.own.next(&there, now_ms()) else { return };
        if share.new {
            self.shut.clear();
        }
        self.sharing = true;
        let (l, s, device) = (self.l.clone(), self.s.clone(), self.asker.device.clone());
        engine::go(async move {
            let (missed, shut) = give(&l, &s.room, &device, &share).await;
            s.tell(Do::Shared { missed, shut });
            if share.new {
                tokio::time::sleep(ARRIVES).await;
                s.tell(Do::Use(share.index, share.key));
            }
        });
    }

    // ── the servers ─────────────────────────────────────────────────────────

    fn path(&mut self, carrier: Carrier, mine: bool) -> u32 {
        let id = self.next;
        self.next += 1;
        self.paths.push(Path { id, names: vec![carrier], at: None, mine, tries: 0, broke: None, why: None });
        id
    }

    /// Everybody is heard through the server they speak through.
    fn ways(&mut self, others: &[Member]) {
        let mut idle = vec![];
        self.paths.retain(|p| {
            let used = p.mine || others.iter().any(|m| m.carrier().is_some_and(|c| p.goes_to(c)));
            if !used {
                idle.push(p.id);
            }
            used
        });
        for id in idle {
            self.media.unway(id);
        }
        for c in others.iter().filter_map(|m| m.carrier()) {
            // a room full of invented servers doesn't make this computer call them all
            if !self.paths.iter().any(|p| p.goes_to(c)) && self.paths.len() < 12 {
                let id = self.path(c.clone(), false);
                self.ask(id);
            }
        }
    }

    fn ask(&mut self, id: u32) {
        let Some(p) = self.paths.iter().find(|p| p.id == id) else { return };
        let (asker, c, mine, ours, s) = (self.asker.clone(), p.names[0].clone(), p.mine, self.is_ours(&p.names[0]), self.s.clone());
        engine::go(async move {
            let r = asker.pass(&c, mine, ours).await;
            s.tell(Do::Pass(id, r));
        });
    }

    fn passed(&mut self, id: u32, r: Result<Pass, String>) {
        let Some(p) = self.paths.iter_mut().find(|p| p.id == id) else { return };
        match r {
            Ok(pass) => {
                p.tries = 0;
                p.why = None;
                p.at = Some(pass.url.clone());
                let mine = p.mine;
                if let Some(goes) = one_way(&mut self.paths, id, &pass.url) {
                    self.media.unway(goes);
                    if goes == id {
                        return;
                    }
                }
                self.media.way(Way { id, url: pass.url, pass: pass.jwt, mine });
            }
            Err(e) => {
                p.why = Some(e);
                p.tries += 1;
                let pause = Duration::from_secs((1u64 << p.tries.min(5)).min(30));
                self.soon(pause, Do::Again(id));
            }
        }
    }

    // ── out ─────────────────────────────────────────────────────────────────

    async fn exit(&mut self, why: Option<String>) -> Option<String> {
        if self.inside {
            self.inside = false;
            self.s.inside.store(false, Ordering::Relaxed);
            // the server has the words ready
            if self.later.is_some() && self.delayed(UpdateAction::Send).await.is_ok() {
                self.later = None;
                return why;
            }
        } else if self.later.is_some() {
            let _ = self.delayed(UpdateAction::Cancel).await;
            return why;
        } else {
            return why;
        }
        let (user, device) = self.me();
        let key = wire::state_key(user, device);
        for pause in [0, 1, 4] {
            tokio::time::sleep(Duration::from_secs(pause)).await;
            if self.room.send_state_event_raw(wire::MEMBER, &key, json!({})).await.is_ok() {
                break;
            }
        }
        why
    }
}

fn seat_id(user: &str, device: &str) -> String {
    format!("{device}|{user}")
}

/// Sends a key from device to device. The answer: who's to be asked again, and
/// whose device may not have it.
async fn give(l: &Live, room: &RoomId, device: &str, share: &Share) -> (Vec<Holder>, Vec<Holder>) {
    let e = l.client.encryption();
    let (mut devices, mut shut) = (vec![], vec![]);
    for h in &share.to {
        let Ok(u) = <&UserId>::try_from(h.user.as_str()) else { continue };
        let d = <&DeviceId>::from(h.device.as_str());
        let mut got = e.get_device(u, d).await.ok().flatten();
        if got.is_none() {
            // one that's new, or somebody never written to
            let _ = e.request_user_identity(u).await;
            got = e.get_device(u, d).await.ok().flatten();
        }
        match got {
            Some(d) => devices.push(d),
            None => shut.push(h.clone()),
        }
    }
    if devices.is_empty() {
        return (vec![], shut);
    }
    let content = wire::key_said(l.user.as_str(), device, room.as_str(), share.index, &share.key);
    let Ok(raw) = to_raw_value(&content) else { return (vec![], shut) };
    let raw: Raw<AnyToDeviceEventContent> = Raw::from_json(raw);
    let how = if rules().strict { CollectStrategy::IdentityBasedStrategy } else { CollectStrategy::AllDevices };
    match e.encrypt_and_send_raw_to_device(devices.iter().collect(), wire::KEYS, raw, how).await {
        Ok(failed) => {
            shut.extend(share.to.iter().filter(|h| failed.iter().any(|(u, d)| u.as_str() == h.user && d.as_str() == h.device)).cloned());
            (vec![], shut)
        }
        Err(e) => {
            let e = words(&e);
            eprintln!("tubcal: chat: a call's key didn't go out: {e}");
            if session_words(&e).is_some() { (vec![], share.to.clone()) } else { (share.to.clone(), shut) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_server_under_two_names_is_gone_to_once() {
        let named = |url: Option<&str>, service: Option<&str>| Carrier { url: url.map(Into::into), server: None, service: service.map(Into::into) };
        let path = |id, c: &Carrier, at: Option<&str>, mine| Path { id, names: vec![c.clone()], at: at.map(Into::into), mine, tries: 0, broke: None, why: None };
        let (a, b) = (named(Some("wss://sfu.example.org"), None), named(None, Some("https://jwt.example.org")));
        // somebody else's comes later: yours is used
        let mut l = vec![path(1, &a, Some("wss://sfu.example.org"), true), path(2, &b, None, false)];
        assert_eq!(one_way(&mut l, 2, "wss://sfu.example.org"), Some(2));
        assert!(l.len() == 1 && l[0].mine && l[0].goes_to(&a) && l[0].goes_to(&b));
        // yours comes later: it takes the other's place
        let mut l = vec![path(1, &b, Some("wss://sfu.example.org"), false), path(2, &a, None, true)];
        assert_eq!(one_way(&mut l, 2, "wss://sfu.example.org"), Some(1));
        assert!(l.len() == 1 && l[0].mine && l[0].goes_to(&a) && l[0].goes_to(&b));
        // two servers stay two
        let mut l = vec![path(1, &a, Some("wss://sfu.example.org"), true), path(2, &b, None, false)];
        assert_eq!((one_way(&mut l, 2, "wss://other.example.org"), l.len()), (None, 2));
    }

    #[test]
    fn a_server_that_keeps_breaking_is_asked_less_and_less() {
        let mut b = None;
        let l: Vec<u64> = (0..7).map(|_| pause(&mut b).as_secs()).collect();
        assert_eq!(l, [0, 2, 4, 8, 16, 30, 30]);
    }
}

//! What carries a call: the connections to its servers, what goes out and what comes
//! in. One task looks after a whole call. After everything that happens it looks at all
//! of it again (`tidy`) instead of keeping account of every change.
//!
//! What it's strict about:
//! - Nobody is heard or seen who isn't in the call by Matrix's account of it (`Seat`).
//! - In an encrypted call nothing goes out before its key is set, and what comes in
//!   without encryption isn't played.

use crate::frames::{self, As};
use crate::sound::{self, Sound};
use futures_util::StreamExt;
use livekit::e2ee::key_provider::{KeyDerivationAlgorithm, KeyProvider, KeyProviderOptions};
use livekit::e2ee::{E2eeOptions, EncryptionType};
use livekit::options::{AudioEncoding, TrackPublishOptions, VideoCodec, VideoEncoding, VideoPreset};
use livekit::prelude::*;
use livekit::track::TrackDimension;
use livekit::webrtc::native::frame_cryptor::EncryptionState;
use livekit::webrtc::prelude::{I420Buffer, RtcVideoSource, VideoBuffer, VideoFrame, VideoResolution, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_stream::native::NativeVideoStream;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tubcal_core::calls::{Seat, Way};

/// Your own tile's name, and what the pictures on it go by.
pub const ME: &str = "me";

pub fn camera_of(seat: &str) -> String {
    format!("{seat}/camera")
}
pub fn screen_of(seat: &str) -> String {
    format!("{seat}/screen")
}

/// How somebody is right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub seat: String,
    /// The server has them too.
    pub here: bool,
    pub mic: bool,
    pub camera: bool,
    pub screen: bool,
    pub speaking: bool,
    /// Their connection is poor.
    pub weak: bool,
    pub trouble: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Making,
    Up,
    /// It was there, and comes back by itself.
    Again,
}

/// What the window hears.
pub enum Say {
    Faces { faces: Vec<Face>, link: Link, strangers: bool },
    /// Something of yours didn't go out.
    Failed(&'static str),
    Broken(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mine {
    Mic,
    Camera,
    Screen,
}

enum Do {
    Way(Way),
    Unway(u32),
    Seats(Vec<Seat>),
    Key(Vec<String>, u8, Vec<u8>),
    SealWith(u8),
    /// What of yours should go out has changed.
    Look,
    ScreenIs(u32, u32),
    End,
    // what its own tasks tell it
    Connected(u32, u64, Box<RoomResult<(Room, UnboundedReceiver<RoomEvent>)>>),
    Late(u32, u64),
    Event(u32, u64, Box<RoomEvent>),
    Published(u32, u64, Mine, Box<RoomResult<LocalTrackPublication>>),
}

/// What you want to go out. The window writes it, and a microphone that's turned off
/// is off at once, whatever the engine is waiting for.
#[derive(Default)]
struct Out {
    mic: bool,
    camera: bool,
    screen: bool,
    live: Option<LocalTrackPublication>,
    camera_to: Option<NativeVideoSource>,
    screen_to: Option<NativeVideoSource>,
}

type Sizes = HashMap<String, (u32, u32)>;

/// The window's hold on a call that's running.
#[derive(Clone)]
pub struct Engine {
    tx: UnboundedSender<Do>,
    out: Arc<Mutex<Out>>,
    sizes: Arc<Mutex<Sizes>>,
    sound: Arc<Sound>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn rt() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        let made = tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_name("tubcal-call").enable_all().build();
        made.expect("no threads for calls")
    })
}

fn clock() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as i64
}

fn send(to: &Option<NativeVideoSource>, b: I420Buffer) {
    if let Some(s) = to {
        s.capture_frame(&VideoFrame { rotation: VideoRotation::VideoRotation0, timestamp_us: clock(), frame_metadata: None, buffer: b });
    }
}

impl Engine {
    /// `sealed`: what goes out is encrypted, and so is what comes in.
    pub fn start(sealed: bool, sound: Arc<Sound>, say: impl Fn(Say) + Send + 'static) -> Engine {
        let (tx, rx) = unbounded_channel();
        let e = Engine { tx, out: Arc::default(), sizes: Arc::default(), sound };
        rt().spawn(Call::new(e.clone(), sealed, Box::new(say)).run(rx));
        e
    }

    fn tell(&self, d: Do) {
        let _ = self.tx.send(d);
    }
    pub fn way(&self, w: Way) {
        self.tell(Do::Way(w));
    }
    pub fn unway(&self, id: u32) {
        self.tell(Do::Unway(id));
    }
    pub fn seats(&self, s: Vec<Seat>) {
        self.tell(Do::Seats(s));
    }
    pub fn key(&self, names: &[String], index: u8, key: &[u8]) {
        self.tell(Do::Key(names.to_vec(), index, key.to_vec()));
    }
    pub fn seal_with(&self, index: u8) {
        self.tell(Do::SealWith(index));
    }
    pub fn mic(&self, on: bool) {
        let _in = rt().enter();
        let live = {
            let mut o = held(&self.out);
            o.mic = on;
            if let Some(p) = &o.live {
                if on { p.unmute() } else { p.mute() }
            }
            o.live.is_some()
        };
        if live {
            self.sound.open(on);
        }
        self.tell(Do::Look);
    }
    pub fn camera(&self, on: bool) {
        let mut o = held(&self.out);
        o.camera = on;
        if !on {
            o.camera_to = None;
        }
        drop(o);
        self.tell(Do::Look);
    }
    pub fn screen(&self, on: bool) {
        let mut o = held(&self.out);
        o.screen = on;
        if !on {
            o.screen_to = None;
        }
        drop(o);
        self.tell(Do::Look);
    }
    /// A picture from your camera: to your own tile, and out if it's wanted.
    pub fn from_camera(&self, mut b: I420Buffer) {
        let key = camera_of(ME);
        let size = held(&self.sizes).get(&key).copied();
        if let Some(size) = size {
            frames::show(&key, frames::pixels(&mut b, VideoRotation::VideoRotation0, size, As::Mirror));
        }
        send(&held(&self.out).camera_to, b);
    }
    pub fn from_screen(&self, b: I420Buffer) {
        let (w, h) = (b.width(), b.height());
        let o = held(&self.out);
        if o.screen && o.screen_to.is_none() {
            // how it's sent depends on how large it is, so the first picture begins it
            self.tell(Do::ScreenIs(w, h));
        }
        send(&o.screen_to, b);
    }
    /// How large each picture is on the window, in its own pixels. One that isn't here
    /// isn't seen, and isn't fetched.
    pub fn sizes(&self, s: Sizes) {
        let mut now = held(&self.sizes);
        if *now != s {
            *now = s;
            drop(now);
            self.tell(Do::Look);
        }
    }
    pub fn end(&self) {
        let _in = rt().enter();
        let mut o = held(&self.out);
        if let Some(p) = &o.live {
            p.mute();
        }
        *o = Out::default();
        drop(o);
        self.tell(Do::End);
    }
}

struct Joined {
    way: Way,
    /// Another number each time it's connected, so that news of the last one is known as old.
    turn: u64,
    room: Option<Arc<Room>>,
    tasks: Vec<JoinHandle<()>>,
    link: Link,
}

struct Call {
    e: Engine,
    say: Box<dyn Fn(Say) + Send>,
    keys: Option<KeyProvider>,
    index: u8,
    keyed: bool,
    seats: Vec<Seat>,
    joined: HashMap<u32, Joined>,
    turns: u64,
    /// What's on its way out, what's out, and what didn't go.
    going: HashSet<Mine>,
    out: HashMap<Mine, LocalTrackPublication>,
    failed: HashSet<Mine>,
    screen: Option<(u32, u32)>,
    /// Pictures that come in, by their track.
    films: HashMap<TrackSid, JoinHandle<()>>,
    /// Since when somebody's sound can't be opened.
    shut: HashMap<ParticipantIdentity, Instant>,
    unknown: HashMap<ParticipantIdentity, Instant>,
    said: Option<(Vec<Face>, Link, bool)>,
}

/// A key or a name can come a little later than the person it belongs to.
const PATIENCE: Duration = Duration::from_secs(6);

impl Call {
    fn new(e: Engine, sealed: bool, say: Box<dyn Fn(Say) + Send>) -> Call {
        let mut o = KeyProviderOptions::default();
        (o.key_ring_size, o.ratchet_window_size) = (256, 10);
        o.key_derivation_algorithm = KeyDerivationAlgorithm::HKDF;
        Call {
            e,
            say,
            keys: sealed.then(|| KeyProvider::new(o)),
            index: 0,
            keyed: false,
            seats: vec![],
            joined: HashMap::new(),
            turns: 0,
            going: HashSet::new(),
            out: HashMap::new(),
            failed: HashSet::new(),
            screen: None,
            films: HashMap::new(),
            shut: HashMap::new(),
            unknown: HashMap::new(),
            said: None,
        }
    }

    async fn run(mut self, mut rx: UnboundedReceiver<Do>) {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                d = rx.recv() => match d {
                    None | Some(Do::End) => break,
                    Some(d) => self.take(d),
                },
                _ = tick.tick() => {}
            }
            // what came at the same moment is looked at once
            while let Ok(d) = rx.try_recv() {
                if matches!(d, Do::End) {
                    return self.close().await;
                }
                self.take(d);
            }
            self.tidy();
        }
        self.close().await;
    }

    async fn close(mut self) {
        for (_, f) in self.films.drain() {
            f.abort();
        }
        let rooms: Vec<_> = self.joined.drain().collect();
        for (_, j) in rooms {
            drop_room(j).await;
        }
    }

    fn take(&mut self, d: Do) {
        match d {
            Do::Way(w) => self.connect(w),
            Do::Unway(id) => self.leave(id),
            Do::Seats(s) => self.seats = s,
            Do::Key(names, index, key) => {
                if let Some(k) = &self.keys {
                    let mine = self.seats.iter().any(|s| s.mine && s.names.iter().any(|n| names.contains(n)));
                    self.keyed |= mine;
                    for n in names {
                        k.set_key(&n.clone().into(), i32::from(index), key.clone());
                        self.shut.remove(&ParticipantIdentity::from(n));
                    }
                }
            }
            Do::SealWith(i) => {
                self.index = i;
                self.seal();
            }
            Do::Look => {
                let o = held(&self.e.out);
                // turned off and on again, it's tried again
                self.failed.retain(|m| match m {
                    Mine::Mic => o.mic,
                    Mine::Camera => o.camera,
                    Mine::Screen => o.screen,
                });
                if !o.screen {
                    self.screen = None;
                }
            }
            Do::ScreenIs(w, h) => self.screen = Some((w, h)),
            Do::Connected(id, turn, r) => self.connected(id, turn, *r),
            Do::Late(id, turn) => self.broke(id, turn),
            Do::Event(id, turn, ev) => self.event(id, turn, *ev),
            Do::Published(id, turn, what, r) => self.published(id, turn, what, *r),
            Do::End => {}
        }
    }

    // ── connections ─────────────────────────────────────────────────────────

    fn connect(&mut self, way: Way) {
        self.leave(way.id);
        self.turns += 1;
        let (id, turn, tx) = (way.id, self.turns, self.e.tx.clone());
        let mut o = RoomOptions::default();
        (o.auto_subscribe, o.adaptive_stream, o.dynacast) = (false, true, true);
        o.encryption = self.keys.clone().map(|key_provider| E2eeOptions { encryption_type: EncryptionType::Gcm, key_provider });
        let (url, pass) = (way.url.clone(), way.pass.clone());
        let task = tokio::spawn(async move {
            match tokio::time::timeout(Duration::from_secs(25), Room::connect(&url, &pass, o)).await {
                Ok(r) => {
                    let _ = tx.send(Do::Connected(id, turn, Box::new(r)));
                }
                Err(_) => {
                    let _ = tx.send(Do::Late(id, turn));
                }
            }
        });
        self.joined.insert(id, Joined { way, turn, room: None, tasks: vec![task], link: Link::Making });
    }

    fn connected(&mut self, id: u32, turn: u64, r: RoomResult<(Room, UnboundedReceiver<RoomEvent>)>) {
        let (room, mut events) = match r {
            Ok(r) => r,
            Err(e) => {
                eprintln!("tubcal: calls: not connected: {}", short(&e));
                return self.broke(id, turn);
            }
        };
        let Some(j) = self.joined.get_mut(&id).filter(|j| j.turn == turn) else {
            tokio::spawn(async move { room.close().await });
            return;
        };
        let tx = self.e.tx.clone();
        j.room = Some(Arc::new(room));
        j.link = Link::Up;
        j.tasks.push(tokio::spawn(async move {
            while let Some(ev) = events.recv().await {
                if tx.send(Do::Event(id, turn, Box::new(ev))).is_err() {
                    break;
                }
            }
        }));
    }

    fn broke(&mut self, id: u32, turn: u64) {
        if self.joined.get(&id).is_some_and(|j| j.turn == turn) {
            self.leave(id);
            (self.say)(Say::Broken(id));
        }
    }

    fn leave(&mut self, id: u32) {
        let Some(j) = self.joined.remove(&id) else { return };
        if j.way.mine {
            self.forget_mine();
        }
        tokio::spawn(drop_room(j));
    }

    /// What was out isn't any more, and goes out again on the next connection.
    fn forget_mine(&mut self) {
        self.out.clear();
        self.going.clear();
        let mut o = held(&self.e.out);
        (o.live, o.camera_to, o.screen_to) = (None, None, None);
    }

    fn event(&mut self, id: u32, turn: u64, ev: RoomEvent) {
        let Some(j) = self.joined.get_mut(&id).filter(|j| j.turn == turn) else { return };
        match ev {
            RoomEvent::Reconnecting => j.link = Link::Again,
            RoomEvent::Reconnected => j.link = Link::Up,
            RoomEvent::Disconnected { reason } => {
                if reason != DisconnectReason::ClientInitiated.into() {
                    eprintln!("tubcal: calls: the connection ended: {reason:?}");
                }
                self.broke(id, turn);
            }
            RoomEvent::LocalTrackRepublished { publication, .. } => {
                // it has a new lock, which begins with the first key again
                if let Some(p) = self.out.values_mut().find(|p| p.source() == publication.source()) {
                    *p = publication.clone();
                }
                if publication.source() == TrackSource::Microphone {
                    held(&self.e.out).live = Some(publication);
                }
                self.seal();
            }
            RoomEvent::TrackSubscribed { track: RemoteTrack::Video(t), publication, participant } => {
                let seat = self.seat_of(&participant.identity());
                if let Some(seat) = seat {
                    self.film(t, publication, seat);
                }
            }
            RoomEvent::TrackUnsubscribed { publication, .. } => {
                if let Some(f) = self.films.remove(&publication.sid()) {
                    f.abort();
                }
            }
            RoomEvent::E2eeStateChanged { participant, state } => {
                let who = participant.identity();
                match state {
                    EncryptionState::Ok | EncryptionState::KeyRatcheted => {
                        self.shut.remove(&who);
                    }
                    EncryptionState::MissingKey | EncryptionState::DecryptionFailed => {
                        self.shut.entry(who).or_insert_with(Instant::now);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // ── what comes in ───────────────────────────────────────────────────────

    fn seat_of(&self, who: &ParticipantIdentity) -> Option<String> {
        self.seats.iter().find(|s| !s.mine && s.names.iter().any(|n| *n == who.0)).map(|s| s.id.clone())
    }

    fn film(&mut self, t: RemoteVideoTrack, p: RemoteTrackPublication, seat: String) {
        let screen = p.source() == TrackSource::Screenshare;
        let key = if screen { screen_of(&seat) } else { camera_of(&seat) };
        let sizes = self.e.sizes.clone();
        let sid = p.sid();
        let task = tokio::spawn(async move {
            let mut s = NativeVideoStream::new(t.rtc_track());
            while let Some(f) = s.next().await {
                let size = held(&sizes).get(&key).copied();
                if let Some(size) = size {
                    let how = if screen { As::Whole } else { As::Face };
                    frames::show(&key, frames::pixels(&mut f.buffer.to_i420(), f.rotation, size, how));
                }
            }
        });
        if let Some(old) = self.films.insert(sid, task) {
            old.abort();
        }
    }

    /// Everything as it should be, from whatever it is.
    fn tidy(&mut self) {
        let sizes = held(&self.e.sizes).clone();
        let sealed = self.keys.is_some();
        let mut faces: HashMap<String, Face> =
            self.seats.iter().filter(|s| !s.mine).map(|s| (s.id.clone(), Face { seat: s.id.clone(), ..Face::default() })).collect();
        let mut there = HashSet::new();
        let rooms: Vec<Arc<Room>> = self.joined.values().filter_map(|j| j.room.clone()).collect();
        for room in &rooms {
            for (who, p) in room.remote_participants() {
                let Some(seat) = self.seat_of(&who) else {
                    // it's there, but nobody in the conversation says that it's them
                    for t in p.track_publications().values().filter(|t| t.is_desired()) {
                        t.set_subscribed(false);
                    }
                    there.insert(who.clone());
                    self.unknown.entry(who).or_insert_with(Instant::now);
                    continue;
                };
                let Some(f) = faces.get_mut(&seat) else { continue };
                f.here = true;
                f.speaking |= p.is_speaking();
                f.weak |= matches!(p.connection_quality(), ConnectionQuality::Poor | ConnectionQuality::Lost);
                if self.shut.get(&who).is_some_and(|t| t.elapsed() > PATIENCE) {
                    f.trouble = Some("Their key hasn’t come, so they can’t be heard yet.");
                }
                for t in p.track_publications().values() {
                    if sealed && t.encryption_type() == EncryptionType::None {
                        f.trouble = Some("What they send isn’t encrypted, so it isn’t played.");
                        if t.is_desired() {
                            t.set_subscribed(false);
                        }
                        continue;
                    }
                    let want = match t.source() {
                        TrackSource::Camera => {
                            f.camera |= !t.is_muted();
                            size_of(&sizes, &camera_of(&seat), t)
                        }
                        TrackSource::Screenshare => {
                            f.screen |= !t.is_muted();
                            size_of(&sizes, &screen_of(&seat), t)
                        }
                        TrackSource::Microphone => {
                            f.mic |= !t.is_muted();
                            true
                        }
                        TrackSource::ScreenshareAudio => true,
                        TrackSource::Unknown => false,
                    };
                    if t.is_desired() != want {
                        t.set_subscribed(want);
                    }
                }
            }
        }
        self.unknown.retain(|w, _| there.contains(w));
        let strangers = self.unknown.values().any(|t| t.elapsed() > PATIENCE * 2);
        self.publish();

        let mine = self.joined.values().find(|j| j.way.mine);
        let link = mine.map(|j| j.link).unwrap_or_default();
        let me = mine.and_then(|j| j.room.as_ref()).map(|r| r.local_participant());
        let (mic, camera, screen) = {
            let o = held(&self.e.out);
            (o.mic, o.camera, o.screen)
        };
        let mut all: Vec<Face> = self.seats.iter().filter_map(|s| faces.remove(&s.id)).collect();
        all.push(Face {
            seat: ME.into(),
            here: link == Link::Up,
            mic,
            camera,
            screen,
            speaking: mic && me.as_ref().is_some_and(|m| m.is_speaking()),
            weak: me.is_some_and(|m| matches!(m.connection_quality(), ConnectionQuality::Poor | ConnectionQuality::Lost)),
            trouble: None,
        });
        let now = (all, link, strangers);
        if self.said.as_ref() != Some(&now) {
            self.said = Some(now.clone());
            (self.say)(Say::Faces { faces: now.0, link: now.1, strangers: now.2 });
        }
    }

    // ── what goes out ───────────────────────────────────────────────────────

    /// Every lock of yours takes the key that counts now.
    fn seal(&self) {
        for room in self.joined.values().filter(|j| j.way.mine).filter_map(|j| j.room.as_ref()) {
            let me = room.local_participant().identity();
            for ((who, _), lock) in room.e2ee_manager().frame_cryptors() {
                if who == me {
                    lock.set_key_index(i32::from(self.index));
                }
            }
        }
    }

    fn publish(&mut self) {
        let Some((id, turn, room)) = self.joined.values().find(|j| j.way.mine && j.link == Link::Up).and_then(|j| Some((j.way.id, j.turn, j.room.clone()?))) else {
            return;
        };
        // not a sound before there's a key for it
        if self.keys.is_some() && !self.keyed {
            return;
        }
        let want = {
            let o = held(&self.e.out);
            // a microphone that was on stays there, muted: it's back at once
            [(Mine::Mic, o.mic || self.out.contains_key(&Mine::Mic)), (Mine::Camera, o.camera), (Mine::Screen, o.screen && self.screen.is_some())]
        };
        for (what, on) in want {
            if on && !self.out.contains_key(&what) && !self.going.contains(&what) && !self.failed.contains(&what) {
                self.going.insert(what);
                let (track, options) = self.made(what);
                let (me, tx) = (room.local_participant(), self.e.tx.clone());
                tokio::spawn(async move {
                    let r = me.publish_track(track, options).await;
                    let _ = tx.send(Do::Published(id, turn, what, Box::new(r)));
                });
            } else if !on && let Some(p) = self.out.remove(&what) {
                let me = room.local_participant();
                tokio::spawn(async move {
                    let _ = me.unpublish_track(&p.sid()).await;
                });
            }
        }
    }

    /// A track of yours, muted until it has its key.
    fn made(&self, what: Mine) -> (LocalTrack, TrackPublishOptions) {
        let mut o = TrackPublishOptions { video_codec: VideoCodec::VP8, red: false, dtx: true, ..TrackPublishOptions::default() };
        let film = |w: u32, h: u32, screen: bool| {
            let s = NativeVideoSource::new(VideoResolution { width: w, height: h }, screen);
            let t = LocalVideoTrack::create_video_track(if screen { "screen" } else { "camera" }, RtcVideoSource::Native(s.clone()));
            t.mute();
            (s, LocalTrack::Video(t))
        };
        let rate = |max_bitrate: u64, max_framerate: f64| Some(VideoEncoding { max_bitrate, max_framerate });
        match what {
            Mine::Mic => {
                let t = LocalAudioTrack::create_audio_track("microphone", sound::source());
                t.mute();
                (o.source, o.audio_encoding) = (TrackSource::Microphone, Some(AudioEncoding { max_bitrate: 48_000 }));
                (LocalTrack::Audio(t), o)
            }
            Mine::Camera => {
                let (s, t) = film(1280, 720, false);
                held(&self.e.out).camera_to = Some(s);
                (o.source, o.video_encoding) = (TrackSource::Camera, rate(1_700_000, 30.0));
                o.simulcast_layers = Some(vec![VideoPreset::new(320, 180, 160_000, 20.0), VideoPreset::new(640, 360, 450_000, 20.0)]);
                (t, o)
            }
            Mine::Screen => {
                let (w, h) = self.screen.unwrap_or((1920, 1080));
                let (s, t) = film(w, h, true);
                held(&self.e.out).screen_to = Some(s);
                (o.source, o.video_encoding) = (TrackSource::Screenshare, rate(5_000_000, 30.0));
                let (sw, sh) = frames::fit(w, h, (960, 540));
                o.simulcast_layers = Some(vec![VideoPreset::new(sw, sh, 625_000, 15.0)]);
                (t, o)
            }
        }
    }

    fn published(&mut self, id: u32, turn: u64, what: Mine, r: RoomResult<LocalTrackPublication>) {
        if self.joined.get(&id).is_none_or(|j| j.turn != turn) {
            return;
        }
        self.going.remove(&what);
        let p = match r {
            Ok(p) => p,
            Err(e) => {
                eprintln!("tubcal: calls: {what:?} not sent: {}", short(&e));
                self.failed.insert(what);
                (self.say)(Say::Failed(match what {
                    Mine::Mic => "The others can’t hear you: the server didn’t take your sound.",
                    Mine::Camera => "The server didn’t take your camera’s picture.",
                    Mine::Screen => "The server didn’t take your screen.",
                }));
                return;
            }
        };
        self.out.insert(what, p.clone());
        self.seal();
        let mut o = held(&self.e.out);
        match what {
            Mine::Mic => {
                if o.mic {
                    p.unmute();
                }
                o.live = Some(p);
                let on = o.mic;
                drop(o);
                self.e.sound.open(on);
            }
            // turned off in the meantime, the next look takes it back
            Mine::Camera if o.camera => p.unmute(),
            Mine::Screen if o.screen => p.unmute(),
            _ => {}
        }
    }
}

async fn drop_room(j: Joined) {
    if let Some(r) = &j.room {
        let _ = tokio::time::timeout(Duration::from_secs(4), r.close()).await;
    }
    for t in j.tasks {
        t.abort();
    }
}

/// Whether a picture is seen, and if so the server hears how large.
fn size_of(sizes: &Sizes, key: &str, t: &RemoteTrackPublication) -> bool {
    let Some((w, h)) = sizes.get(key).copied() else { return false };
    if t.is_subscribed() && t.track().is_some() && t.dimension() != TrackDimension(w, h) {
        t.update_video_dimensions(TrackDimension(w, h));
    }
    true
}

/// A server's words can hold an address with a pass in it: only what kind it was.
fn short(e: &RoomError) -> String {
    let s = format!("{e}");
    match s.find("://").or(s.find("access_token")) {
        Some(i) => s[..i].trim_end_matches(|c: char| c.is_ascii_alphanumeric()).to_string(),
        None => s.chars().take(160).collect(),
    }
}

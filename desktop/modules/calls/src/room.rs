//! The call's window: before it, in it, and small in a corner while you look at
//! something else. On the interface's thread. Who's in the call comes from Chat, the
//! sound and the pictures from the engine; here they're put together.

use crate::camera::{self, Camera};
use crate::engine::{Engine, Face, Link, ME, Say, camera_of, screen_of};
use crate::frames::Pixels;
use crate::layout::{self, Rect};
use crate::screen::{self, Screen, What};
use crate::sound::{Device, Devices, Sound};
use crate::{Calls, Choice, Thing, Tile, fmt, images, local, pool, shell, toast, ui};
use crate::store::ss;
use serde_json::json;
use slint::{ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tubcal_core::calls::{self, Call, Line, Media, Seat, Stage, Way};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Ask,
    On,
    Small,
    Over,
}

struct Session {
    turn: u64,
    call: Call,
    line: Arc<dyn Line>,
    engine: Engine,
    sound: Arc<Sound>,
    view: View,
    stage: Stage,
    since: Option<Instant>,
    seats: Vec<Seat>,
    faces: Vec<Face>,
    link: Link,
    mic: bool,
    camera: Option<Camera>,
    screen: Option<Screen>,
    pinned: Option<String>,
    area: (f32, f32),
    films: HashMap<String, Image>,
    word: Option<Instant>,
    looking: Rc<Cell<bool>>,
    tick: Timer,
}

thread_local! {
    static NOW: RefCell<Option<Session>> = const { RefCell::new(None) };
    static TURNS: Cell<u64> = const { Cell::new(0) };
    static TILES: Rc<VecModel<Tile>> = Rc::new(VecModel::default());
}

fn page() -> Calls<'static> {
    ui().global::<Calls>()
}

/// Something of the call there is. Nothing, when there's none.
fn with<T>(f: impl FnOnce(&mut Session) -> T) -> Option<T> {
    NOW.with(|n| n.borrow_mut().as_mut().map(f))
}

/// From another thread, for the call it was about and no later one.
fn later(turn: u64, f: impl FnOnce() + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if with(|s| s.turn) == Some(turn) {
            f();
        }
    });
}

fn kept(what: &str) -> String {
    local::get("calls")[what].as_str().unwrap_or_default().to_string()
}

fn keep(what: &str, id: &str) {
    let mut c = local::get("calls");
    if !c.is_object() {
        c = json!({});
    }
    c[what] = json!(id);
    local::set("calls", c);
}

// ── what Chat sees of it ────────────────────────────────────────────────────

pub struct Desk;

impl calls::Engine for Desk {
    fn begin(&self, call: Call, line: Arc<dyn Line>) -> Arc<dyn Media> {
        begin(call, line)
    }
    fn now(&self) -> Option<String> {
        with(|s| (s.view != View::Over).then(|| s.call.key.clone())).flatten()
    }
    fn show(&self) {
        grow();
    }
    fn hang_up(&self) {
        leave();
    }
    fn covers(&self) -> bool {
        with(|s| s.view != View::Small).unwrap_or(false)
    }
    fn key(&self, text: &str, ctrl: bool) -> bool {
        key(text, ctrl)
    }
}

struct Told {
    turn: u64,
    engine: Engine,
}

impl Media for Told {
    fn stage(&self, stage: Stage) {
        later(self.turn, move || staged(stage));
    }
    fn through(&self, server: String) {
        later(self.turn, move || page().set_server(ss(server)));
    }
    fn seats(&self, seats: Vec<Seat>) {
        self.engine.seats(seats.clone());
        later(self.turn, move || {
            with(|s| s.seats = seats);
            arrange();
        });
    }
    fn way(&self, way: Way) {
        self.engine.way(way);
    }
    fn unway(&self, id: u32) {
        self.engine.unway(id);
    }
    fn key(&self, names: &[String], index: u8, key: &[u8]) {
        self.engine.key(names, index, key);
    }
    fn seal_with(&self, index: u8) {
        self.engine.seal_with(index);
    }
    fn over(&self, why: Option<String>) {
        later(self.turn, move || over(why));
    }
}

pub fn init() {
    static DESK: Desk = Desk;
    calls::offer(&DESK);
    let p = page();
    p.set_tiles(ModelRc::from(TILES.with(|t| t.clone())));
    p.on_placed(|w, h| {
        if with(|s| std::mem::replace(&mut s.area, (w, h)) != (w, h)) == Some(true) {
            arrange();
        }
    });
    p.on_go(go);
    p.on_leave(leave);
    p.on_toggle_mic(toggle_mic);
    p.on_toggle_camera(toggle_camera);
    p.on_toggle_screen(toggle_screen);
    p.on_open_panel(|w| open_panel(&w));
    p.on_pick(|what, id| pick(&what, &id));
    p.on_share(|k| share(&k));
    p.on_pin(|id| pin(&id));
    p.on_shrink(shrink);
    p.on_grow(grow);
}

// ── a call begins ───────────────────────────────────────────────────────────

fn begin(call: Call, line: Arc<dyn Line>) -> Arc<dyn Media> {
    leave();
    let turn = TURNS.with(|t| {
        t.set(t.get() + 1);
        t.get()
    });
    let sound = Arc::new(Sound::start(
        move |there| {
            if !there {
                later(turn, || say("This computer has no sound that Tubcal can use."));
            }
        },
        move |d| later(turn, move || devices(d)),
    ));
    sound.mic(&kept("mic"));
    sound.speaker(&kept("speaker"));
    sound.look();
    let engine = Engine::start(call.sealed, sound.clone(), move |s| later(turn, move || heard(s)));
    let (at_once, camera) = (call.at_once, call.camera);
    let p = page();
    p.set_name(ss(&call.name));
    p.set_direct(call.direct);
    p.set_going(call.going);
    p.set_sealed(call.sealed);
    p.set_crest(calls::mark(&call.mark));
    p.set_face(images::get(&call.face, images::Size::Face));
    images::when(&call.face, images::Size::Face, move |i| {
        if with(|s| s.turn) == Some(turn) {
            page().set_face(i);
        }
    });
    p.set_server("".into());
    p.set_word("".into());
    p.set_time("".into());
    p.set_panel("".into());
    p.set_strangers(false);
    p.set_mic(true);
    p.set_camera(false);
    p.set_screen(false);
    p.set_has_own(false);
    p.set_alone(true);
    p.set_more(0);
    TILES.with(|t| t.set_vec(vec![]));
    let tick = Timer::default();
    tick.start(TimerMode::Repeated, Duration::from_secs(1), second);
    let session = Session {
        turn,
        call,
        line,
        engine: engine.clone(),
        sound,
        view: View::Ask,
        stage: Stage::Joining,
        since: None,
        seats: vec![],
        faces: vec![],
        link: Link::Making,
        mic: true,
        camera: None,
        screen: None,
        pinned: None,
        area: (0.0, 0.0),
        films: HashMap::new(),
        word: None,
        looking: Rc::default(),
        tick,
    };
    NOW.with(|n| *n.borrow_mut() = Some(session));
    look(View::Ask);
    crate::take_keys();
    if camera {
        toggle_camera();
    }
    if at_once {
        go();
    }
    arrange();
    Arc::new(Told { turn, engine })
}

/// You pressed Call, or Join.
fn go() {
    let Some(line) = with(|s| (s.view == View::Ask).then(|| s.line.clone())).flatten() else { return };
    shell::sounds("calls");
    with(|s| s.engine.mic(s.mic));
    look(View::On);
    open_panel("");
    line.join();
    arrange();
}

fn look(v: View) {
    with(|s| s.view = v);
    page().set_view(match v {
        View::Ask => "ask".into(),
        View::On => "on".into(),
        View::Small => "small".into(),
        View::Over => "over".into(),
    });
    calls::changed();
}

fn staged(stage: Stage) {
    with(|s| {
        s.stage = stage;
        if stage == Stage::On && s.since.is_none() {
            s.since = Some(Instant::now());
        }
    });
    second();
    arrange();
}

/// The call is let go of, whoever ended it.
fn end() -> Option<Session> {
    let s = NOW.with(|n| n.borrow_mut().take())?;
    s.looking.set(false);
    s.tick.stop();
    s.engine.end();
    page().set_view("".into());
    page().set_own(Image::default());
    TILES.with(|t| t.set_vec(vec![]));
    calls::changed();
    Some(s)
}

/// You leave, or close what's left of it.
pub fn leave() {
    if let Some(s) = end()
        && s.view != View::Over
    {
        s.line.leave();
    }
}

fn over(why: Option<String>) {
    let long = with(|s| s.since.map(|t| t.elapsed().as_secs())).flatten();
    match (why, with(|s| s.view)) {
        // it never began: the window says why, and stays until you've read it
        (Some(w), Some(View::On | View::Ask)) if long.is_none() => {
            with(|s| {
                (s.camera, s.screen) = (None, None);
                s.engine.end();
                s.tick.stop();
            });
            page().set_line(ss(w));
            look(View::Over);
        }
        (why, _) => {
            end();
            let lasted = long.map(|l| format!("The call has ended · {}", fmt::length(l as f64))).unwrap_or_else(|| "The call has ended.".into());
            toast::say(&why.unwrap_or(lasted));
        }
    }
}

// ── what you press ──────────────────────────────────────────────────────────

fn toggle_mic() {
    if let Some(on) = with(|s| {
        s.mic = !s.mic;
        if s.view != View::Ask {
            s.engine.mic(s.mic);
        }
        s.mic
    }) {
        page().set_mic(on);
        arrange();
    }
}

fn toggle_camera() {
    let Some(on) = with(|s| s.camera.is_none()) else { return };
    if on {
        open_camera();
    } else {
        with(|s| {
            s.camera = None;
            s.engine.camera(false);
            s.films.remove(&camera_of(ME));
        });
        page().set_has_own(false);
        page().set_own(Image::default());
    }
    page().set_camera(on);
    arrange();
}

fn open_camera() {
    with(|s| {
        let (turn, e) = (s.turn, s.engine.clone());
        // the last one is let go of first: some can only be opened once
        s.camera = None;
        s.camera = Some(Camera::open(&kept("camera"), move |b| e.from_camera(b), move |why| {
            later(turn, move || {
                if with(|s| s.camera.is_some()) == Some(true) {
                    toggle_camera();
                }
                say(&why);
            });
        }));
        s.engine.camera(true);
    });
}

fn toggle_screen() {
    match with(|s| s.screen.is_some()) {
        Some(true) => stop_sharing(),
        Some(false) if screen::asks_itself() => begin_sharing(What::Asked),
        Some(false) => open_panel(if page().get_panel() == "share" { "" } else { "share" }),
        None => {}
    }
}

fn stop_sharing() {
    with(|s| {
        s.screen = None;
        s.engine.screen(false);
    });
    page().set_screen(false);
    arrange();
}

fn begin_sharing(what: What) {
    with(|s| {
        let (turn, e) = (s.turn, s.engine.clone());
        e.screen(true);
        s.screen = Some(Screen::share(what, move |b| e.from_screen(b), move |why| {
            later(turn, move || {
                stop_sharing();
                if let Some(w) = why {
                    say(&w);
                }
            });
        }));
    });
    page().set_screen(true);
    arrange();
}

/// "screen:12", "window:34"
fn share(key: &str) {
    open_panel("");
    let Some((kind, id)) = key.split_once(':').and_then(|(k, id)| Some((k, id.parse::<u64>().ok()?))) else { return };
    begin_sharing(if kind == "window" { What::Window(id) } else { What::Screen(id) });
}

fn thing(s: screen::Source) -> Thing {
    let (key, window) = match s.what {
        What::Window(id) => (format!("window:{id}"), true),
        What::Screen(id) => (format!("screen:{id}"), false),
        What::Asked => (String::new(), false),
    };
    Thing { key: ss(key), name: ss(s.name), picture: s.picture.map(Image::from_rgba8).unwrap_or_default(), window }
}

fn open_panel(what: &str) {
    let p = page();
    with(|s| s.looking.set(false));
    p.set_panel(what.into());
    match what {
        "devices" => {
            with(|s| s.sound.look());
            let turn = with(|s| s.turn);
            pool::bg(camera::list, move |all| {
                if with(|s| s.turn) == turn {
                    let is = kept("camera");
                    let is = if all.iter().any(|d| d.id == is) { is } else { all.first().map(|d| d.id.clone()).unwrap_or_default() };
                    page().set_cameras(choices(all.into_iter().map(|d| (d.id, d.name))));
                    page().set_camera_is(ss(is));
                }
            });
        }
        "share" => {
            p.set_things(ModelRc::default());
            p.set_looking(true);
            let Some(turn) = with(|s| s.turn) else { return };
            // the thread that looks can't see this one's state, so it asks a flag
            let open = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let o = open.clone();
            with(|s| s.looking.set(true));
            screen::look(move |all| {
                let o2 = o.clone();
                later(turn, move || {
                    if with(|s| s.looking.get()) != Some(true) {
                        o2.store(false, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    let p = page();
                    p.set_looking(false);
                    p.set_things(ModelRc::new(VecModel::from(all.into_iter().map(thing).collect::<Vec<_>>())));
                });
                open.load(std::sync::atomic::Ordering::Relaxed)
            });
        }
        _ => p.set_things(ModelRc::default()),
    }
}

fn choices(all: impl Iterator<Item = (String, String)>) -> ModelRc<Choice> {
    ModelRc::new(VecModel::from(all.map(|(k, n)| Choice { key: ss(k), label: ss(n), ..Choice::default() }).collect::<Vec<_>>()))
}

fn devices(d: Devices) {
    let is = |what: &str, all: &[Device]| {
        let k = kept(what);
        if all.iter().any(|d| d.id == k) { k } else { all.first().map(|d| d.id.clone()).unwrap_or_default() }
    };
    let p = page();
    p.set_mic_is(ss(is("mic", &d.mics)));
    p.set_speaker_is(ss(is("speaker", &d.speakers)));
    if d.mics.is_empty() {
        say("There’s no microphone, so the others won’t hear you.");
    }
    p.set_mics(choices(d.mics.into_iter().map(|d| (d.id, d.name))));
    p.set_speakers(choices(d.speakers.into_iter().map(|d| (d.id, d.name))));
}

fn pick(what: &str, id: &str) {
    keep(what, id);
    let p = page();
    match what {
        "mic" => {
            with(|s| s.sound.mic(id));
            p.set_mic_is(id.into());
        }
        "speaker" => {
            with(|s| s.sound.speaker(id));
            p.set_speaker_is(id.into());
        }
        "camera" => {
            p.set_camera_is(id.into());
            if with(|s| s.camera.is_some()) == Some(true) {
                open_camera();
            }
        }
        _ => {}
    }
}

fn pin(id: &str) {
    with(|s| s.pinned = if s.pinned.as_deref() == Some(id) { None } else { Some(id.to_string()) });
    arrange();
}

fn shrink() {
    if with(|s| s.view) == Some(View::On) {
        open_panel("");
        look(View::Small);
        arrange();
        crate::take_keys();
    }
}

fn grow() {
    if with(|s| s.view) == Some(View::Small) {
        look(View::On);
        arrange();
        crate::take_keys();
    }
}

/// Back, and Esc: what's open closes first, then the call goes small.
pub fn back() -> bool {
    if !page().get_panel().is_empty() {
        open_panel("");
        return true;
    }
    match with(|s| s.view) {
        Some(View::On) => shrink(),
        Some(View::Ask | View::Over) => leave(),
        _ => return false,
    }
    true
}

fn key(text: &str, ctrl: bool) -> bool {
    use slint::platform::Key;
    if crate::keys::is(text, Key::Escape) {
        back();
        return true;
    }
    let ask = with(|s| s.view) == Some(View::Ask);
    match text {
        _ if ctrl => return false,
        "m" => toggle_mic(),
        "v" => toggle_camera(),
        "s" if !ask => toggle_screen(),
        "d" => open_panel(if page().get_panel() == "devices" { "" } else { "devices" }),
        t if ask && crate::keys::is(t, Key::Return) => go(),
        _ => {}
    }
    // nothing under it moves
    true
}

// ── what's seen ─────────────────────────────────────────────────────────────

/// A line over the call, for a while.
fn say(what: &str) {
    page().set_word(what.into());
    with(|s| s.word = Some(Instant::now()));
}

fn second() {
    let Some((since, word, turn)) = with(|s| (s.since, s.word, s.turn)) else { return };
    if word.is_some_and(|t| t.elapsed() > Duration::from_secs(9)) {
        with(|s| s.word = None);
        page().set_word("".into());
    }
    if let Some(t) = since {
        page().set_time(ss(fmt::length(t.elapsed().as_secs() as f64)));
    }
    let _ = turn;
}

fn heard(s: Say) {
    match s {
        Say::Faces { faces, link, strangers } => {
            with(|n| (n.faces, n.link) = (faces, link));
            page().set_strangers(strangers);
            arrange();
        }
        Say::Failed(why) => {
            say(why);
            // what didn't go out isn't on
            if why.contains("camera") && with(|s| s.camera.is_some()) == Some(true) {
                toggle_camera();
            } else if why.contains("screen") {
                stop_sharing();
            }
        }
        Say::Broken(id) => {
            if let Some(l) = with(|s| s.line.clone()) {
                l.broken(id);
            }
        }
    }
}

/// Everybody's picture, as it comes (frames.rs).
pub fn pictures(all: HashMap<String, Pixels>) {
    let Some(view) = with(|s| s.view) else { return };
    for (key, px) in all {
        let img = Image::from_rgba8(px);
        let new = with(|s| s.films.insert(key.clone(), img.clone()).is_none()) == Some(true);
        if key == camera_of(ME) {
            page().set_own(img.clone());
            page().set_has_own(true);
        }
        if new && view != View::Ask {
            arrange();
            continue;
        }
        if view == View::Small {
            let mut m = page().get_main();
            if film_of(&m) == key {
                m.film = img;
                page().set_main(m);
            }
            continue;
        }
        TILES.with(|t| {
            if let Some(i) = t.iter().position(|t| film_of(&t) == key)
                && let Some(mut row) = t.row_data(i)
            {
                row.film = img;
                t.set_row_data(i, row);
            }
        });
    }
}

/// What the pictures on a tile go by. A screen's tile is named after it already.
fn film_of(t: &Tile) -> String {
    if t.whole { t.id.to_string() } else { camera_of(&t.id) }
}

/// Why somebody can't be heard or can't hear you, the surest reason first.
fn trouble(seat: &Seat, f: Option<&Face>) -> String {
    let here = f.is_some_and(|f| f.here);
    match (seat.trouble.is_empty(), here || seat.far.is_empty()) {
        (false, _) => seat.trouble.clone(),
        (_, false) => seat.far.clone(),
        _ => f.and_then(|f| f.trouble).unwrap_or_default().to_string(),
    }
}

/// Everybody, and every screen, before they have a place.
fn everybody(s: &Session) -> Vec<Tile> {
    let face = |id: &str| s.faces.iter().find(|f| f.seat == id);
    let of = |id: String, seat: &Seat, name: String, f: Option<&Face>| {
        let film = f.filter(|f| f.camera).and_then(|_| s.films.get(&camera_of(&id)).cloned());
        Tile {
            name: ss(name),
            face: images::get(&seat.face, images::Size::Face),
            crest: calls::mark(&seat.who),
            filmed: film.is_some(),
            film: film.unwrap_or_default(),
            here: f.is_some_and(|f| f.here),
            mic: f.is_some_and(|f| f.mic),
            speaking: f.is_some_and(|f| f.speaking),
            weak: f.is_some_and(|f| f.weak),
            trouble: ss(trouble(seat, f)),
            id: ss(id),
            ..Tile::default()
        }
    };
    let mut out = vec![];
    for seat in s.seats.iter().filter(|s| !s.mine) {
        let f = face(&seat.id);
        if f.is_some_and(|f| f.screen) {
            let key = screen_of(&seat.id);
            let film = s.films.get(&key).cloned();
            out.push(Tile {
                id: ss(key),
                name: ss(format!("{}’s screen", seat.name)),
                whole: true,
                here: true,
                mic: true,
                filmed: film.is_some(),
                film: film.unwrap_or_default(),
                ..Tile::default()
            });
        }
        out.push(of(seat.id.clone(), seat, seat.name.clone(), f));
    }
    let me = s.seats.iter().find(|s| s.mine).cloned().unwrap_or_default();
    let name = if s.screen.is_some() { "You, sharing your screen" } else { "You" };
    out.push(Tile { mine: true, ..of(ME.into(), &me, name.into(), face(ME)) });
    out
}

/// A place for everybody. Told apart from the window, so that it can be tried.
fn places(tiles: &mut [Tile], pinned: Option<&str>, area: Rect) -> usize {
    let put = |t: &mut Tile, r: Rect, small: bool| (t.x, t.y, t.w, t.h, t.small) = (r.x, r.y, r.w, r.h, small);
    let large = tiles.iter().position(|t| pinned == Some(t.id.as_str())).or_else(|| tiles.iter().position(|t| t.whole));
    let people = tiles.iter().filter(|t| !t.whole).count();
    if let Some(l) = large {
        let (big, rest) = layout::beside(tiles.len() - 1, area);
        let mut rest = rest.into_iter();
        for (i, t) in tiles.iter_mut().enumerate() {
            t.pinned = pinned == Some(t.id.as_str());
            if i == l { put(t, big, false) } else { put(t, rest.next().unwrap_or_default(), true) }
        }
    } else if people == 2 && tiles.iter().any(|t| !t.mine && t.filmed) {
        // the two of you, and you see them: they have the window
        let (big, corner) = layout::two(area);
        for t in tiles.iter_mut() {
            if t.mine { put(t, corner, true) } else { put(t, big, false) }
        }
    } else {
        let wide = if tiles.iter().any(|t| t.filmed) { 16.0 / 9.0 } else { 1.15 };
        for (t, r) in tiles.iter_mut().zip(layout::grid(people, area, wide)) {
            put(t, r, false);
        }
    }
    tiles.iter().filter(|t| t.w < 1.0).count()
}

fn waiting(s: &Session) -> String {
    match (s.stage, s.link) {
        (Stage::Joining, _) | (_, Link::Making) => "Connecting…".into(),
        (_, Link::Again) => "The connection is coming back…".into(),
        (Stage::Ringing, _) => "Ringing…".into(),
        _ if s.call.direct => format!("{} isn’t here yet.", s.call.name),
        _ => "Nobody else is here yet.".into(),
    }
}

/// "Anna", "Anna and Ben", "Anna, Ben and 3 others"
fn names(all: &[&str]) -> String {
    match all {
        [] => String::new(),
        [a] => a.to_string(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} others", rest.len()),
    }
}

/// What's on the window, from everything that's known.
fn arrange() {
    let Some((view, mut tiles, pinned, area, line, alone, sizes_to)) = with(|s| {
        let others: Vec<&str> = s.seats.iter().filter(|x| !x.mine).map(|x| x.name.as_str()).collect();
        let alone = others.is_empty();
        let line = match s.view {
            View::Ask if !alone => format!("{} {} in it", names(&others), if others.len() == 1 { "is" } else { "are" }),
            View::Ask => (if s.call.camera { "Video call" } else { "Voice call" }).to_string(),
            _ if alone => waiting(s),
            _ if s.link == Link::Again => waiting(s),
            _ if s.call.direct && others.len() == 1 => String::new(),
            _ => format!("{} people", others.len() + 1),
        };
        (s.view, everybody(s), s.pinned.clone(), s.area, line, alone, s.engine.clone())
    }) else {
        return;
    };
    if view == View::Over {
        return;
    }
    let p = page();
    let scale = tubcal_core::ui().window().scale_factor();
    let px = |w: f32, h: f32| ((w * scale).round().max(2.0) as u32, (h * scale).round().max(2.0) as u32);
    let mut sizes = HashMap::new();
    match view {
        View::Ask => {
            sizes.insert(camera_of(ME), px(534.0, 300.0));
        }
        View::Small => {
            // a screen first, then whoever speaks, then whoever there is
            let main = tiles
                .iter()
                .find(|t| t.whole)
                .or_else(|| tiles.iter().find(|t| !t.mine && t.speaking))
                .or_else(|| tiles.iter().find(|t| !t.mine))
                .cloned()
                .unwrap_or_default();
            if !main.id.is_empty() {
                sizes.insert(film_of(&main), px(286.0, 161.0));
            }
            p.set_main(main);
        }
        _ => {
            // alone, your face isn't shown: the one you wait for is
            if alone {
                tiles.retain(|t| t.mine && t.filmed);
            }
            let room = Rect { x: 0.0, y: 0.0, w: area.0, h: area.1 };
            let more = if alone {
                let corner = layout::two(room).1;
                for t in &mut tiles {
                    (t.x, t.y, t.w, t.h, t.small) = (corner.x, corner.y, corner.w, corner.h, true);
                }
                0
            } else {
                places(&mut tiles, pinned.as_deref(), room)
            };
            for t in tiles.iter().filter(|t| t.w > 1.0) {
                sizes.insert(film_of(t), px(t.w, t.h));
            }
            if alone {
                sizes.entry(camera_of(ME)).or_insert(px(260.0, 146.0));
            }
            p.set_more(more as i32);
            update(tiles);
        }
    }
    with(|s| s.films.retain(|k, _| sizes.contains_key(k) || *k == camera_of(ME)));
    sizes_to.sizes(sizes);
    p.set_line(ss(line));
    p.set_alone(alone);
}

/// Row by row, so that somebody who's there already glides to a new place.
fn update(tiles: Vec<Tile>) {
    TILES.with(|m| {
        for (i, t) in tiles.iter().enumerate() {
            match m.row_data(i) {
                Some(old) if old == *t => {}
                Some(_) => m.set_row_data(i, t.clone()),
                None => m.push(t.clone()),
            }
        }
        while m.row_count() > tiles.len() {
            m.remove(m.row_count() - 1);
        }
    });
}

/// A development script's lines: `calls mic|camera|screen|leave|small|large|devices|share <n>|state`.
#[cfg(debug_assertions)]
pub fn drive(cmd: &str, arg: &str) -> bool {
    if cmd != "calls" {
        return false;
    }
    let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
    match what {
        "go" => go(),
        "mic" => toggle_mic(),
        "camera" => toggle_camera(),
        "screen" => toggle_screen(),
        "leave" => leave(),
        "small" => shrink(),
        "large" => grow(),
        "devices" => open_panel("devices"),
        "share" => {
            let n: usize = rest.trim().parse().unwrap_or(0);
            if let Some(t) = page().get_things().row_data(n) {
                share(&t.key);
            }
        }
        "pin" => {
            let n: usize = rest.trim().parse().unwrap_or(0);
            if let Some(t) = TILES.with(|t| t.row_data(n)) {
                pin(&t.id);
            }
        }
        "state" => {
            let p = page();
            println!("call: view={} line={:?} time={} server={:?} word={:?} strangers={}", p.get_view(), p.get_line(), p.get_time(), p.get_server(), p.get_word(), p.get_strangers());
            with(|s| {
                println!("call: stage={:?} link={:?} seats={:?}", s.stage, s.link, s.seats.iter().map(|x| (&x.name, x.mine, &x.trouble, &x.far)).collect::<Vec<_>>());
                s.faces.iter().for_each(|f| println!("call: {f:?}"));
            });
            for t in TILES.with(|t| t.iter().collect::<Vec<_>>()) {
                println!("call: tile {} {:?} filmed={} whole={} at {},{} {}x{} small={}", t.id, t.name, t.filmed, t.whole, t.x, t.y, t.w, t.h, t.small);
            }
        }
        _ => println!("call: ? {arg}"),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: &str, filmed: bool, whole: bool) -> Tile {
        Tile { id: id.into(), filmed, whole, mine: id == ME, ..Tile::default() }
    }
    const ROOM: Rect = Rect { x: 0.0, y: 0.0, w: 1200.0, h: 640.0 };

    #[test]
    fn two_who_only_talk_are_side_by_side_and_a_camera_takes_the_window() {
        let mut t = [tile("a", false, false), tile(ME, false, false)];
        assert_eq!(places(&mut t, None, ROOM), 0);
        assert!(t[0].w == t[1].w && t[0].x < t[1].x && !t[1].small);
        let mut t = [tile("a", true, false), tile(ME, true, false)];
        places(&mut t, None, ROOM);
        assert!(t[0].w == ROOM.w && t[1].small && t[1].x > 800.0);
        // only yours is on: you're not in a corner of an empty window
        let mut t = [tile("a", false, false), tile(ME, true, false)];
        places(&mut t, None, ROOM);
        assert!(t[0].w == t[1].w);
    }

    #[test]
    fn no_way_to_somebody_only_counts_while_they_arent_there() {
        let seat = |trouble: &str, far: &str| Seat { trouble: trouble.into(), far: far.into(), ..Seat::default() };
        let there = Face { here: true, trouble: Some("no key"), ..Face::default() };
        assert_eq!(trouble(&seat("", "no way"), None), "no way");
        assert_eq!(trouble(&seat("", "no way"), Some(&there)), "no key");
        assert_eq!(trouble(&seat("shut", "no way"), Some(&there)), "shut");
        assert_eq!(trouble(&seat("", ""), None), "");
    }

    #[test]
    fn a_screen_is_large_until_you_choose_somebody_else() {
        let all = || [tile("a/screen", true, true), tile("a", true, false), tile("b", false, false), tile(ME, false, false)];
        let mut t = all();
        places(&mut t, None, ROOM);
        assert!(t[0].w > 900.0 && t[1..].iter().all(|t| t.small && t.w < 300.0) && !t[0].pinned);
        let mut t = all();
        places(&mut t, Some("b"), ROOM);
        assert!(t[2].w > 900.0 && t[2].pinned && t[0].small);
        // whoever you chose has left
        let mut t = all();
        places(&mut t, Some("gone"), ROOM);
        assert!(t[0].w > 900.0);
    }

    #[test]
    fn who_is_in_it_in_words() {
        assert_eq!(names(&["Anna"]), "Anna");
        assert_eq!(names(&["Anna", "Ben"]), "Anna and Ben");
        assert_eq!(names(&["Anna", "Ben", "Cem"]), "Anna, Ben and Cem");
        assert_eq!(names(&["Anna", "Ben", "Cem", "Dora", "Emil"]), "Anna, Ben and 3 others");
    }

    #[test]
    fn a_picture_belongs_to_one_tile() {
        assert_eq!(film_of(&tile("x", true, false)), "x/camera");
        assert_eq!(film_of(&tile("x/screen", true, true)), "x/screen");
    }
}

//! The player, as the rooms know it. The player itself is a module (it comes
//! with the rooms that play something), and rooms call it by these names. When
//! it isn't on this computer nothing plays: a YouTube video opens in the
//! browser, and the rest is quiet.

pub mod ladder;

use crate::backend::MovieStream;
use crate::{actions, shell, toast};
use ladder::Want;
use serde_json::Value;
use std::cell::Cell;
use std::path::PathBuf;

/// Subtitles somebody has for what's playing: whose they are, and where.
#[derive(Clone, Debug)]
pub struct Captions {
    pub from: String,
    pub url: String,
    pub lang: String,
    pub label: String,
}

/// The way a room found to play something (`Watcher::find`).
pub struct Found {
    pub item: Value,
    pub start: f64,
    pub movie: Option<MovieStream>,
}

/// What's on, for whoever leads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub id: String,
    pub pos: f64,
    pub dur: f64,
    pub paused: bool,
    /// The first frame, or the one after a jump, isn't there yet.
    pub loading: bool,
    /// It ran out of what was loaded.
    pub buffering: bool,
    /// How much is loaded past where it is, in seconds.
    pub ahead: f64,
    pub ended: bool,
    /// Why it doesn't play, if it can't.
    pub error: String,
}

/// Something you did to the player, before it's done.
pub enum Ask<'a> {
    Play(&'a Value, Option<f64>),
    /// The button: on or off.
    Toggle,
    Pause,
    Go,
    To(f64),
    Speed(f64),
    /// From the start, after the end.
    Again,
    Close,
    /// Something else wants to be heard, or the sleep timer is over: it pauses, and
    /// only here.
    Hush,
}

/// Somebody who decides, while there are others watching: the Anime, in a watch
/// party. What's asked goes to them first.
pub trait Leader {
    /// True: it's been dealt with, and the player leaves it.
    fn asked(&self, what: Ask) -> bool;
}

/// What the player module does for the others.
pub trait Service {
    fn now(&self) -> Option<Now>;
    /// Pauses or goes on, for a leader: nobody's asked.
    fn hold(&self, paused: bool);
    /// Goes to a place, for a leader.
    fn go_to(&self, t: f64);
    /// How fast, for a leader, and a little more or less to catch up (1 is none).
    /// None: your own speed again.
    fn pace(&self, speed: Option<f64>, nudge: f64);
    fn play(&self, item: Value, start: Option<f64>);
    fn play_all(&self, items: Vec<Value>);
    fn play_movie(&self, item: Value, start: f64, source: MovieStream);
    fn open_video(&self, id: &str, t: Option<f64>);
    fn enqueue(&self, item: Value);
    fn is_active(&self) -> bool;
    fn expanded(&self) -> bool;
    fn current_id(&self) -> Option<String>;
    fn minimize(&self);
    fn close(&self);
    fn close_youtube(&self);
    fn close_p2p(&self);
    fn using_alternative(&self) -> bool;
    fn seek_to(&self, t: f64);
    fn next(&self) -> bool;
    fn has_next(&self) -> bool;
    fn queued_first(&self) -> Option<Value>;
    /// What follows by itself, when nothing's queued before it.
    fn line_up(&self, item: Value);
    /// The answer to `Watcher::find`, for the item with this id.
    fn found(&self, id: &str, found: Result<Found, String>);
    /// More subtitles for the item with this id. They're read when they're chosen.
    fn offer_subtitles(&self, id: &str, subs: Vec<Captions>);
    /// Each queued entry, for a room to change its own.
    fn requeue(&self, change: &dyn Fn(&mut Value));
    fn set_chapters(&self, chapters: Vec<(f64, String)>);
    fn set_description(&self, text: &str);
    fn set_episode_quality(&self, want: Want);
    /// The shader that enlarges episodes, for mpv; None: mpv's own scaling.
    fn upscale_episodes(&self, shader: Option<PathBuf>);
    fn restyle_subtitles(&self);
    fn settings_changed(&self);
}

/// A room that goes along with what plays: the Anime with its episodes, the
/// Films with a film's place. Each hears about every item and answers for its own.
pub trait Watcher {
    fn is_mine(&self, item: &Value) -> bool;
    /// It starts (also another of the same show).
    fn started(&self, _item: &Value) {}
    /// Something else plays, or the player closed.
    fn stopped(&self) {}
    /// It has to be found out how to play it. True: the room looks, and answers
    /// with `found`.
    fn find(&self, _item: &Value) -> bool {
        false
    }
    /// What the source said about an episode's stream.
    fn stream(&self, _data: &Value) {}
    /// Ten times a second while it plays.
    fn tick(&self, _pos: f64, _dur: f64) {}
    /// It ended. True: something is counting down, so the player waits.
    fn ended(&self) -> bool {
        false
    }
    /// Your place in it: every few seconds, on a pause and at the end. True: the
    /// room keeps it, so the player doesn't.
    fn progress(&self, _item: &Value, _pos: f64, _dur: f64) -> bool {
        false
    }
    /// This computer drops frames with the shader from `upscale_episodes`.
    fn upscaling_too_slow(&self) {}
    /// Something else plays, or nothing: marks on tiles may have changed.
    fn playing_changed(&self) {}
    /// The name under the picture was pressed.
    fn open_place(&self, _place: &str) -> bool {
        false
    }
}

thread_local! {
    static PLAYER: Cell<Option<&'static dyn Service>> = const { Cell::new(None) };
    static LEADER: Cell<Option<&'static dyn Leader>> = const { Cell::new(None) };
    static WATCHERS: std::cell::RefCell<Vec<&'static dyn Watcher>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn set(player: &'static dyn Service) {
    PLAYER.with(|p| p.set(Some(player)));
}

/// Who's asked first from here on, or nobody.
pub fn lead(leader: Option<&'static dyn Leader>) {
    LEADER.with(|l| l.set(leader));
}

/// The player asks before it does what you said.
pub fn asks(what: Ask) -> bool {
    LEADER.with(|l| l.get()).is_some_and(|l| l.asked(what))
}

pub fn now() -> Option<Now> {
    player().and_then(Service::now)
}

/// Take the buttons in the player's column, which the Anime and the Films share. An
/// episode often starts from one of them, and Slint panics when a handler is replaced
/// while it runs, so they're taken once the press is over.
pub fn take_column(answer: fn()) {
    slint::Timer::single_shot(std::time::Duration::ZERO, answer);
}

pub fn watch(watcher: &'static dyn Watcher) {
    WATCHERS.with(|w| w.borrow_mut().push(watcher));
}

pub fn watchers() -> Vec<&'static dyn Watcher> {
    WATCHERS.with(|w| w.borrow().clone())
}

fn player() -> Option<&'static dyn Service> {
    PLAYER.with(|p| p.get())
}

pub fn here() -> bool {
    player().is_some()
}

/// A YouTube video, on YouTube's own page.
fn on_the_web(id: &str, t: Option<f64>) {
    let at = t.filter(|t| *t >= 1.0).map(|t| format!("&t={}s", t as i64)).unwrap_or_default();
    actions::open_web(&format!("https://www.youtube.com/watch?v={}{at}", crate::api::seg(id)));
}

/// Whether Tubcal can play YouTube: the Videos module finds the streams.
fn youtube() -> bool {
    shell::has("videos")
}

pub fn play(item: Value, start: Option<f64>) {
    let video = crate::store::video_id(&item);
    if !video.is_empty() && !youtube() {
        on_the_web(&video, start);
        return;
    }
    match player() {
        Some(p) => p.play(item, start),
        None => match actions::web_of(&item) {
            Some(url) => actions::open_web(&url),
            None => toast::bad("The player isn't installed. Add a room that uses it in Settings → Modules."),
        },
    }
}

pub fn play_all(items: Vec<Value>) {
    if let Some(p) = player() {
        p.play_all(items);
    }
}

pub fn play_movie(item: Value, start: f64, source: MovieStream) {
    if let Some(p) = player() {
        p.play_movie(item, start, source);
    }
}

pub fn open_video(id: &str, t: Option<f64>) {
    match player().filter(|_| youtube()) {
        Some(p) => p.open_video(id, t),
        None => on_the_web(id, t),
    }
}

pub fn enqueue(item: Value) {
    if let Some(p) = player() {
        p.enqueue(item);
    }
}

pub fn is_active() -> bool {
    player().is_some_and(Service::is_active)
}

/// It covers the window.
pub fn expanded() -> bool {
    player().is_some_and(Service::expanded)
}

pub fn current_id() -> Option<String> {
    player().and_then(Service::current_id)
}

pub fn using_alternative() -> bool {
    player().is_some_and(Service::using_alternative)
}

pub fn next() -> bool {
    player().is_some_and(Service::next)
}

pub fn has_next() -> bool {
    player().is_some_and(Service::has_next)
}

pub fn queued_first() -> Option<Value> {
    player().and_then(Service::queued_first)
}

pub fn requeue(change: impl Fn(&mut Value)) {
    if let Some(p) = player() {
        p.requeue(&change);
    }
}

macro_rules! passed_on {
    ($($name:ident($($arg:ident: $ty:ty),*));* $(;)?) => {
        $(pub fn $name($($arg: $ty),*) {
            if let Some(p) = player() {
                p.$name($($arg),*);
            }
        })*
    };
}

passed_on! {
    hold(paused: bool);
    go_to(t: f64);
    pace(speed: Option<f64>, nudge: f64);
    minimize();
    close();
    close_youtube();
    close_p2p();
    seek_to(t: f64);
    line_up(item: Value);
    found(id: &str, found: Result<Found, String>);
    offer_subtitles(id: &str, subs: Vec<Captions>);
    set_chapters(chapters: Vec<(f64, String)>);
    set_description(text: &str);
    set_episode_quality(want: Want);
    upscale_episodes(shader: Option<PathBuf>);
    restyle_subtitles();
    settings_changed();
}

// ── the window's drawing ────────────────────────────────────────────────────

/// Looks up an OpenGL function by name, as Slint hands it over.
pub type GetProc<'a> = &'a dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void;

/// Something drawn under the interface with OpenGL: the player's picture, the
/// podcasts' sea.
pub trait Painter {
    fn setup(&self, gl: GetProc);
    /// Before the interface is drawn.
    fn paint(&self) {}
    /// After it.
    fn painted(&self) {}
    fn teardown(&self) {}
}

thread_local! {
    static PAINTERS: std::cell::RefCell<Vec<(&'static dyn Painter, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn paint_with(painter: &'static dyn Painter) {
    PAINTERS.with(|p| p.borrow_mut().push((painter, false)));
    slint::ComponentHandle::window(crate::ui()).request_redraw();
}

/// The window's rendering, handed to the painters. One added while the window is
/// open is set up at the next frame.
pub(crate) fn hook(window: &crate::AppWindow) {
    use slint::ComponentHandle;
    use slint::{GraphicsAPI, RenderingState};
    let res = window.window().set_rendering_notifier(move |state, api| {
        let list = |f: &dyn Fn(&mut (&'static dyn Painter, bool))| {
            let mut painters = PAINTERS.with(|p| p.borrow().clone());
            painters.iter_mut().for_each(f);
            PAINTERS.with(|p| {
                for (kept, now) in p.borrow_mut().iter_mut().zip(painters) {
                    kept.1 = now.1;
                }
            });
        };
        match state {
            RenderingState::BeforeRendering => {
                if let GraphicsAPI::NativeOpenGL { get_proc_address } = api {
                    list(&|(p, ready)| {
                        if !*ready {
                            p.setup(get_proc_address);
                            *ready = true;
                        }
                        p.paint();
                    });
                }
            }
            RenderingState::AfterRendering => list(&|(p, ready)| {
                if *ready {
                    p.painted();
                }
            }),
            RenderingState::RenderingTeardown => list(&|(p, ready)| {
                if *ready {
                    p.teardown();
                    *ready = false;
                }
            }),
            _ => {}
        }
    });
    if res.is_err() {
        eprintln!("tubcal: this window can't show video (no OpenGL)");
    }
}

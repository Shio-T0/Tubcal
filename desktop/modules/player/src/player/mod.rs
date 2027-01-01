//! What plays, from where, and what Tubcal remembers about it.
//!
//! YouTube and episode streams use temporary loopback URLs from the backend.
//! History is recorded when an item opens, then progress every 5 s and on pause,
//! stop and end; a video under 95 % picks up 2 s before where you left it.
//! An anime episode's progress (`anime:<id>:<ep>`) is what lets the backend mark
//! it on AniList once you're past 80 %. An episode plays at one of the sizes
//! its source lists (`ladder.rs`), and `steady.rs` watches for the picture
//! stopping for data.

mod ambient;
mod pace;
pub mod steady;
mod subtitles;

use crate::api::{Get, api, query, seg};
use crate::images::{self, Size};
use crate::{Chapter, Choice, Comment, Player, fmt, pool, rich, store, toast, ui};
use tubcal_core::player::ladder::{self, Rung, Want};
use tubcal_core::shell::{self, Control};
use tubcal_core::player::{self, Ask, Captions, Found, GetProc, Now, Painter, Service, Watcher, watchers};
use tubcal_mpv::render::{self, GlRender};
use tubcal_mpv::{EndReason, Event, Mpv, Prop, PropFormat};
use steady::{Look, Steady, Verdict};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tubcal_core::backend::{MoviePlayback, MovieStream};

const PROGRESS_EVERY: Duration = Duration::from_secs(5);
const FADE: f64 = 12.0;
/// After Auto steps down, later episodes start no higher for this long.
const CAP_FOR: Duration = Duration::from_secs(20 * 60);
/// The next episode is looked up when this much of the current one is left
/// (the backend keeps what it found for five minutes).
const WARM_LEFT: f64 = 240.0;
/// A next episode looked up ahead is used for this long.
const WARM_KEEPS: Duration = Duration::from_secs(10 * 60);
/// A jump's first frame is waited for this long.
const JUMP_TAKES: Duration = Duration::from_secs(10);
/// The controls and the pointer rest after this long without a move.
const REST_AFTER: Duration = Duration::from_millis(2600);
/// How often the light around the picture follows the scene.
const GLOW_EVERY: Duration = Duration::from_millis(2500);
/// The most related videos kept for one video (a few slices of YouTube's column).
const RELATED_MAX: usize = 100;

static MPV: OnceLock<Arc<Mpv>> = OnceLock::new();

fn mpv() -> Option<&'static Arc<Mpv>> {
    MPV.get()
}

pub fn request_redraw() {
    let _ = slint::invoke_from_event_loop(|| ui().window().request_redraw());
}

/// What the event thread hears, read by the interface ten times a second.
#[derive(Default, Clone)]
struct Live {
    pos: f64,
    dur: f64,
    paused: bool,
    buffering: bool,
    cache: f64,
    volume: f64,
    muted: bool,
    speed: f64,
    dw: i64,
    dh: i64,
    dropped: i64,
    changed: bool,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Youtube,
    Live,
    Anime,
    /// A film or an episode from the Films & Series room: a stream, an Internet
    /// Archive file or one of yours.
    Film,
}

/// YouTube and its live streams share a playlist. An episode's automatic
/// follow-up belongs only to that episode, even while browsing other rooms.
#[derive(Default)]
struct Queues {
    videos: Vec<Value>,
    episodes: Vec<Value>,
    films: Vec<Value>,
}

impl Queues {
    fn for_kind(&mut self, kind: Kind) -> &mut Vec<Value> {
        match kind {
            Kind::Youtube | Kind::Live => &mut self.videos,
            Kind::Anime => &mut self.episodes,
            Kind::Film => &mut self.films,
        }
    }

    fn start(&mut self, item: &Value) {
        // Jumping to a different episode or show must recompute its successor.
        // Keep the queued language when reopening the same episode.
        let x = item.at("extra");
        self.episodes.retain(|next| {
            let y = next.at("extra");
            x.i("anilist_id").is_some_and(|id| y.i("anilist_id") == Some(id))
                && x.i("episode").and_then(|n| n.checked_add(1)).is_some_and(|n| y.i("episode") == Some(n))
        });
        // A series lines its next episode up again once this one has started.
        if !x.s("plays").is_empty() {
            self.films.clear();
        }
    }
}

struct Playing {
    item: Value,
    movie: Option<MovieStream>,
    transfer: Option<MoviePlayback>,
    film_subs: subtitles::FilmSubs,
    kind: Kind,
    vid: String,
    streams: Vec<Value>,
    itag: String,
    alternative: bool,
    anime: Value,
    /// An episode's sizes, best first, and the one playing.
    rungs: Vec<Rung>,
    rung: usize,
    /// Auto: the rung may step down by itself.
    auto: bool,
}

impl Playing {
    fn stream(&self) -> Option<&Value> {
        self.streams.iter().find(|f| f.s("itag") == self.itag)
    }
}

/// Until the first frame mpv's reported position may still be zero, even
/// when opening a saved position or a timestamped link.
#[derive(Clone, Copy)]
struct YoutubeStart {
    position: f64,
    attempt: Attempt,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Attempt {
    Initial,
    Reopen,
    Refresh,
    Alternative,
    LastBackup,
}

impl YoutubeStart {
    fn backup(self) -> bool {
        matches!(self.attempt, Attempt::Alternative | Attempt::LastBackup)
    }

    fn query(self) -> &'static str {
        match self.attempt {
            Attempt::LastBackup => "?fallback=piped",
            Attempt::Alternative => "?fallback=1",
            Attempt::Refresh => "?refresh=1",
            Attempt::Initial | Attempt::Reopen => "",
        }
    }

    fn next(self) -> Option<Self> {
        let attempt = match self.attempt {
            Attempt::Initial => Attempt::Reopen,
            Attempt::Reopen => Attempt::Refresh,
            Attempt::Refresh => Attempt::Alternative,
            Attempt::Alternative => Attempt::LastBackup,
            Attempt::LastBackup => return None,
        };
        Some(Self { attempt, ..self })
    }
}

fn awaiting_youtube(token: u64, start: Option<YoutubeStart>) -> bool {
    S.with(|s| {
        let s = s.borrow();
        s.token == token && s.youtube_start.map(|v| v.attempt) == start.map(|v| v.attempt)
    })
}

/// An episode looked up before its turn: its stream key, what the source said
/// and its sizes.
struct Warm {
    key: String,
    data: Value,
    rungs: Vec<Rung>,
    at: Instant,
}

#[derive(Clone, Copy, PartialEq)]
enum Sleep {
    Off,
    End,
    At(Instant),
}

/// What a leader wants of the player (`player::Leader`).
#[derive(Clone, Copy, PartialEq)]
struct Led {
    /// Paused, whatever opens next too.
    held: bool,
    speed: Option<f64>,
    /// A little faster or slower, to catch up with the others.
    nudge: f64,
}

struct State {
    playing: Option<Playing>,
    led: Led,
    /// A jump whose first frame isn't there yet.
    jumped: Option<Instant>,
    queues: Queues,
    token: u64,
    entry: Option<i64>,
    loaded: bool,
    youtube_start: Option<YoutubeStart>,
    last_post: Instant,
    last_poke: Instant,
    sleep: Sleep,
    faded_from: Option<f64>,
    want_volume: f64,
    want_speed: f64,
    volume_saved_at: Option<Instant>,
    comments: Rc<VecModel<Comment>>,
    comments_for: String,
    comments_sort: String,
    comments_next: Option<String>,
    chapters: Vec<(f64, f64, String)>,
    last_tab: String,
    retried: Option<(String, Instant)>,
    steady: Steady,
    /// The shader for episodes.
    upscaler: Option<PathBuf>,
    /// mpv has it now, and this is the filter it made pictures smaller with before.
    upscaling: Option<String>,
    pace: pace::Pace,
    /// The height Auto stepped down to, and when.
    auto_cap: Option<(i64, Instant)>,
    /// The subtitle to keep when the same episode opens again (a new size).
    keep_sub: Option<String>,
    /// The subtitles you chose for what's playing.
    sub_wish: Option<subtitles::Wish>,
    /// Its room is finding out how to play it; where it starts once it does.
    finding: Option<f64>,
    warm: Option<Warm>,
    warmed_for: String,
    /// Where the pointer last was over the picture, in the window.
    pointer: Option<(f32, f32)>,
    last_glow: Option<Instant>,
    /// What the clock line last said.
    clock_for: String,
    /// The videos YouTube shows beside the one playing, their rows, the video
    /// they were asked for and the token for the next slice.
    related: Vec<Value>,
    related_rows: ModelRc<crate::Video>,
    related_for: String,
    related_next: Option<String>,
    related_busy: bool,
    /// Nothing lined up: the first related video you haven't seen plays next.
    autoplay: bool,
}

impl State {
    fn next_token(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    fn end_file(&mut self, reason: EndReason) -> bool {
        // When mpv expands a playlist, its first child continues this load.
        self.entry = match reason {
            EndReason::Redirect(child) => child,
            _ => None,
        };
        if self.entry.is_none() {
            if let Some(playing) = self.playing.as_mut() {
                playing.transfer = None;
            }
        }
        std::mem::take(&mut self.loaded)
    }
}

thread_local! {
    static RENDER: RefCell<Option<GlRender>> = const { RefCell::new(None) };
    static S: RefCell<State> = RefCell::new(State {
        playing: None,
        led: Led { held: false, speed: None, nudge: 1.0 },
        jumped: None,
        queues: Queues::default(),
        token: 0,
        entry: None,
        loaded: false,
        youtube_start: None,
        last_post: Instant::now(),
        last_poke: Instant::now(),
        sleep: Sleep::Off,
        faded_from: None,
        want_volume: 1.0,
        want_speed: 1.0,
        volume_saved_at: None,
        comments: Rc::new(VecModel::default()),
        comments_for: String::new(),
        comments_sort: "top".into(),
        comments_next: None,
        chapters: Vec::new(),
        last_tab: String::new(),
        retried: None,
        steady: Steady::new(Instant::now()),
        upscaler: None,
        upscaling: None,
        pace: pace::Pace::default(),
        auto_cap: None,
        keep_sub: None,
        sub_wish: None,
        finding: None,
        warm: None,
        warmed_for: String::new(),
        pointer: None,
        last_glow: None,
        clock_for: String::new(),
        related: Vec::new(),
        related_rows: ModelRc::default(),
        related_for: String::new(),
        related_next: None,
        related_busy: false,
        autoplay: false,
    });
    static TICK: slint::Timer = slint::Timer::default();
}

fn p() -> Player<'static> {
    ui().global::<Player>()
}

// ── starting up ─────────────────────────────────────────────────────────────

pub fn init() {
    if let Some(folder) = crate::modules::folder("mpv") {
        tubcal_mpv::sys::look_in(folder);
    }
    let _ = render::REDRAW.set(request_redraw);
    match Mpv::new() {
        Ok(m) => {
            let m = Arc::new(m);
            for (name, f) in [
                ("time-pos", PropFormat::Double),
                ("duration", PropFormat::Double),
                ("pause", PropFormat::Flag),
                ("paused-for-cache", PropFormat::Flag),
                ("demuxer-cache-time", PropFormat::Double),
                ("volume", PropFormat::Double),
                ("mute", PropFormat::Flag),
                ("speed", PropFormat::Double),
                ("dwidth", PropFormat::Int),
                ("dheight", PropFormat::Int),
                ("frame-drop-count", PropFormat::Int),
            ] {
                m.observe(0, name, f);
            }
            let events = m.clone();
            std::thread::Builder::new()
                .name("tubcal-mpv".into())
                .spawn(move || listen(events))
                .expect("the mpv event thread");
            let _ = MPV.set(m);
        }
        Err(e) => eprintln!("tubcal: mpv isn't available: {e}"),
    }

    let pl = p();
    pl.on_toggle_pause(toggle_pause);
    pl.on_seek(|t| seek_to(t as f64));
    pl.on_seek_by(|d| seek_by(d as f64));
    pl.on_set_volume(|v| set_volume(v as f64));
    pl.on_toggle_mute(toggle_mute);
    pl.on_set_speed(|s| set_speed(s as f64));
    pl.on_pick_quality(|k| pick_quality(&k));
    pl.on_toggle_upscaling(toggle_upscaling);
    pl.on_pick_subtitle(|k| pick_subtitle(&k));
    pl.on_next(|| {
        next();
    });
    pl.on_close(close);
    pl.on_expand(|| p().set_expanded(true));
    pl.on_minimize(minimize);
    pl.on_toggle_fullscreen(toggle_fullscreen);
    pl.on_set_sleep(|k| set_sleep(&k));
    pl.on_step_chapter(step_chapter);
    pl.on_retry(retry);
    pl.on_sort_comments(|k| load_comments(&k, false));
    pl.on_more_comments(|| {
        let sort = S.with(|s| s.borrow().comments_sort.clone());
        load_comments(&sort, true)
    });
    pl.on_toggle_replies(|id| toggle_replies(&id));
    pl.on_link(|l| link(&l));
    pl.on_copy_link(copy_link);
    pl.on_open_on_web(open_on_web);
    pl.on_open_place(|place| {
        watchers().iter().any(|w| w.open_place(&place));
    });
    pl.on_toggle_subscribe(toggle_subscribe);
    pl.on_toggle_save(|| {
        if let Some(item) = S.with(|s| s.borrow().playing.as_ref().map(|p| p.item.clone())) {
            crate::actions::toggle_save(saves(&item));
        }
    });
    pl.on_play_queued(|i| {
        if let Some(item) = take_queued(i as usize) {
            play(item, None);
        }
    });
    pl.on_unqueue(|i| {
        take_queued(i as usize);
        show_queue();
    });
    pl.on_play_related(|i| {
        if let Some(item) = S.with(|s| s.borrow().related.get(i as usize).cloned()) {
            play(item, None);
        }
    });
    pl.on_queue_related(|i| {
        if let Some(item) = S.with(|s| s.borrow().related.get(i as usize).cloned()) {
            enqueue(item);
        }
    });
    pl.on_more_related(|| load_related(true));
    pl.on_retry_related(|| load_related(false));
    let autoplay = crate::local::get("autoplay").as_bool().unwrap_or(false);
    S.with(|s| s.borrow_mut().autoplay = autoplay);
    pl.set_autoplay(autoplay);
    pl.on_set_autoplay(|on| {
        crate::local::set("autoplay", json!(on));
        S.with(|s| s.borrow_mut().autoplay = on);
        p().set_autoplay(on);
        show_queue();
    });
    // a key: the controls come up, the pointer stays where it rests
    pl.on_poke(|| {
        S.with(|s| s.borrow_mut().last_poke = Instant::now());
        p().set_controls_shown(true);
    });
    pl.on_pointer_moved(|x, y| pointer_moved(x, y));
    pl.on_take_keys(|| crate::take_keys());
    pl.set_ambient(crate::local::get("ambient").as_bool().unwrap_or(true));
    pl.on_set_ambient(|on| {
        crate::local::set("ambient", json!(on));
        let pl = p();
        pl.set_ambient(on);
        if on {
            S.with(|s| s.borrow_mut().last_glow = None);
        }
    });
    pl.set_comments(ModelRc::from(S.with(|s| s.borrow().comments.clone())));
    subtitles::init();

    TICK.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_millis(100), tick));
}

/// The picture, drawn under the interface.
pub struct Picture;

impl Painter for Picture {
    fn setup(&self, gl: GetProc) {
        let Some(m) = mpv() else { return };
        match GlRender::new(m, gl) {
            Ok(r) => RENDER.with(|x| *x.borrow_mut() = Some(r)),
            Err(e) => eprintln!("tubcal: {e}"),
        }
    }

    fn paint(&self) {
        let pl = p();
        if !pl.get_active() {
            render::FRAME_WAITING.store(false, std::sync::atomic::Ordering::Release);
            return;
        }
        let scale = ui().window().scale_factor();
        let (vw, vh) = (pl.get_view_width() * scale, pl.get_view_height() * scale);
        if vw < 8.0 || vh < 8.0 {
            return;
        }
        S.with(|s| s.borrow_mut().pace.painted());
        let made = RENDER.with(|r| r.borrow_mut().as_mut().map(|r| r.draw(vw.round() as u32, vh.round() as u32)));
        if let Some(px) = RENDER.with(|r| r.borrow_mut().as_mut().and_then(|r| r.take_sample())) {
            if let Some(img) = ambient::glow(&px, render::SAMPLE_W as usize, render::SAMPLE_H as usize) {
                set_glow(img);
            }
        }
        if let Some(Some((tex, (tw, th)))) = made {
            let img = unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(tex, (tw, th).into()) }
                .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
                .build();
            pl.set_frame(img);
        }
    }

    fn painted(&self) {
        RENDER.with(|r| {
            if let Some(r) = r.borrow().as_ref() {
                r.swapped();
            }
        });
    }

    fn teardown(&self) {
        RENDER.with(|r| r.borrow_mut().take());
    }
}

/// The player, as the core hands it to the rooms.
pub struct It;

impl Service for It {
    fn now(&self) -> Option<Now> {
        now()
    }
    fn hold(&self, paused: bool) {
        S.with(|s| s.borrow_mut().led.held = paused);
        if let Some(m) = mpv().filter(|_| p().get_active()) {
            let _ = m.set_flag("pause", paused);
        }
    }
    fn go_to(&self, t: f64) {
        jump(t);
    }
    fn pace(&self, speed: Option<f64>, nudge: f64) {
        let changed = S.with(|s| {
            let led = &mut s.borrow_mut().led;
            let new = Led { held: led.held && speed.is_some(), speed, nudge };
            std::mem::replace(led, new) != new
        });
        if changed && let Some(m) = mpv() {
            let _ = m.set_f64("speed", speed_now());
        }
    }
    fn play(&self, item: Value, start: Option<f64>) {
        play(item, start);
    }
    fn play_all(&self, items: Vec<Value>) {
        play_all(items);
    }
    fn play_movie(&self, item: Value, start: f64, source: MovieStream) {
        play_movie(item, start, source);
    }
    fn open_video(&self, id: &str, t: Option<f64>) {
        open_video(id, t);
    }
    fn enqueue(&self, item: Value) {
        enqueue(item);
    }
    fn is_active(&self) -> bool {
        is_active()
    }
    fn expanded(&self) -> bool {
        p().get_active() && p().get_expanded()
    }
    fn current_id(&self) -> Option<String> {
        current_id()
    }
    fn minimize(&self) {
        minimize();
    }
    fn close(&self) {
        close();
    }
    fn close_youtube(&self) {
        close_youtube();
    }
    fn close_p2p(&self) {
        close_p2p();
    }
    fn using_alternative(&self) -> bool {
        using_alternative()
    }
    fn seek_to(&self, t: f64) {
        seek_to(t);
    }
    fn next(&self) -> bool {
        next()
    }
    fn has_next(&self) -> bool {
        has_next()
    }
    fn queued_first(&self) -> Option<Value> {
        queued_first()
    }
    fn line_up(&self, item: Value) {
        line_up(item);
    }
    fn found(&self, id: &str, found: Result<Found, String>) {
        self::found(id, found);
    }
    fn offer_subtitles(&self, id: &str, subs: Vec<Captions>) {
        subtitles::offer(id, subs);
    }
    fn requeue(&self, change: &dyn Fn(&mut Value)) {
        requeue(change);
    }
    fn set_chapters(&self, chapters: Vec<(f64, String)>) {
        set_chapters(chapters);
    }
    fn set_description(&self, text: &str) {
        set_description(text);
    }
    fn set_episode_quality(&self, want: Want) {
        set_episode_quality(want);
    }
    fn upscale_episodes(&self, shader: Option<PathBuf>) {
        S.with(|s| s.borrow_mut().upscaler = shader);
        use_upscaler();
    }
    fn restyle_subtitles(&self) {
        restyle_subtitles();
    }
    fn settings_changed(&self) {
        settings_changed();
    }
}

/// The room an item is from, if one goes along with it.
fn watcher_of(item: &Value) -> Option<&'static dyn Watcher> {
    watchers().into_iter().find(|w| w.is_mine(item))
}

/// The room of what's playing.
fn watcher() -> Option<&'static dyn Watcher> {
    let item = S.with(|s| s.borrow().playing.as_ref().map(|p| p.item.clone()))?;
    watcher_of(&item)
}

/// How fast mpv plays: as you set it, or as a leader wants it.
fn speed_now() -> f64 {
    S.with(|s| {
        let s = s.borrow();
        s.led.speed.unwrap_or(s.want_speed) * s.led.nudge
    })
}

fn now() -> Option<Now> {
    let pl = p();
    if !pl.get_active() {
        return None;
    }
    let l = LIVE.lock().unwrap().clone().unwrap_or_default();
    let (loaded, jumping) = S.with(|s| {
        let s = s.borrow();
        (s.loaded, s.jumped.is_some_and(|t| t.elapsed() < JUMP_TAKES))
    });
    let (ended, error) = (pl.get_ended(), pl.get_error().to_string());
    Some(Now {
        id: pl.get_item_id().into(),
        pos: if loaded && !jumping { l.pos } else { f64::from(pl.get_position()) },
        dur: if loaded && l.dur > 0.0 { l.dur } else { f64::from(pl.get_duration()) },
        paused: l.paused,
        loading: !ended && error.is_empty() && (!loaded || pl.get_loading() || jumping),
        buffering: l.buffering,
        ahead: if loaded { (l.cache - l.pos).max(0.0) } else { 0.0 },
        ended,
        error,
    })
}

/// Saved settings arrived, including the speed and volume you play at.
pub fn settings_changed() {
    let vol = store::setting_f("player_volume", 1.0).clamp(0.0, 1.0);
    let speed = store::setting_f("playback_rate", 1.0).clamp(0.25, 4.0);
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.want_volume = vol;
        s.want_speed = speed;
    });
    if let Some(m) = mpv() {
        let _ = m.set_f64("volume", vol * 100.0);
        let _ = m.set_f64("speed", speed_now());
    }
    let pl = p();
    pl.set_volume(vol as f32);
    pl.set_speed(S.with(|s| s.borrow().led.speed).unwrap_or(speed) as f32);
}

fn listen(m: Arc<Mpv>) {
    // FILE_LOADED and PLAYBACK_RESTART belong to the preceding START_FILE.
    let mut entry = None;
    loop {
        let Some(ev) = m.wait(-1.0) else { continue };
        match ev {
            Event::Shutdown => break,
            Event::Property { name, value } => {
                let mut live = LIVE.lock().unwrap();
                let l = live.get_or_insert_with(|| Live { speed: 1.0, volume: 100.0, ..Default::default() });
                let num = match value {
                    Prop::Double(d) => Some(d),
                    Prop::Int(i) => Some(i as f64),
                    _ => None,
                };
                let flag = matches!(value, Prop::Flag(true));
                match name.as_str() {
                    "time-pos" => l.pos = num.unwrap_or(0.0),
                    "duration" => l.dur = num.unwrap_or(0.0),
                    "pause" => l.paused = flag,
                    "paused-for-cache" => l.buffering = flag,
                    "demuxer-cache-time" => l.cache = num.unwrap_or(0.0),
                    "volume" => l.volume = num.unwrap_or(100.0),
                    "mute" => l.muted = flag,
                    "speed" => l.speed = num.unwrap_or(1.0),
                    "dwidth" => l.dw = num.unwrap_or(0.0) as i64,
                    "dheight" => l.dh = num.unwrap_or(0.0) as i64,
                    "frame-drop-count" => l.dropped = num.unwrap_or(0.0) as i64,
                    _ => {}
                }
                l.changed = true;
                if name == "pause" {
                    drop(live);
                    let _ = slint::invoke_from_event_loop(move || paused_changed(flag));
                }
            }
            Event::StartFile(id) => entry = Some(id),
            Event::EndFile { entry: id, .. } => {
                entry = None;
                let _ = slint::invoke_from_event_loop(move || on_event(id, ev));
            }
            Event::FileLoaded | Event::PlaybackRestart => {
                if let Some(id) = entry {
                    let _ = slint::invoke_from_event_loop(move || on_event(id, ev));
                }
            }
            Event::Other | Event::Seek | Event::Idle => {}
        }
    }
}

// ── what mpv says ───────────────────────────────────────────────────────────

fn on_event(entry: i64, ev: Event) {
    // An earlier load can finish on the event thread after a click or close.
    if S.with(|s| s.borrow().entry != Some(entry)) {
        return;
    }
    let pl = p();
    match ev {
        Event::FileLoaded => {
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.loaded = true;
                s.steady.opened(Instant::now());
            });
            pl.set_stage("Buffering".into());
            after_load();
        }
        Event::PlaybackRestart => {
            // the first frame is drawn: the picture takes over from the poster
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.youtube_start = None;
                s.jumped = None;
            });
            pl.set_loading(false);
            pl.set_has_frame(true);
        }
        Event::EndFile { reason, error, .. } => {
            let was_loaded = S.with(|s| s.borrow_mut().end_file(reason));
            match reason {
                EndReason::Eof if was_loaded => {
                    post_progress(true);
                    let stop_here = S.with(|s| s.borrow().sleep == Sleep::End);
                    if stop_here {
                        player::asks(Ask::Hush);
                        S.with(|s| s.borrow_mut().sleep = Sleep::Off);
                        pl.set_sleep("".into());
                        pl.set_ended(true);
                        pl.set_paused(true);
                    } else if watcher().is_some_and(|w| w.ended()) {
                        // the next episode counts down first
                        pl.set_ended(true);
                        pl.set_paused(true);
                    } else if !next() {
                        pl.set_ended(true);
                        pl.set_paused(true);
                    }
                }
                EndReason::Error => {
                    if let Some(start) = S.with(|s| s.borrow().youtube_start) {
                        retry_youtube_start(start, &error);
                        return;
                    }
                    // a stream that breaks is usually back a moment later: try once
                    // more by ourselves, from where it was
                    let id = current_id().unwrap_or_default();
                    let again = S.with(|s| {
                        let mut s = s.borrow_mut();
                        let fresh = s.retried.as_ref().is_none_or(|(rid, at)| *rid != id || at.elapsed() > Duration::from_secs(60));
                        if fresh {
                            s.retried = Some((id.clone(), Instant::now()));
                        }
                        fresh
                    });
                    if again && !id.is_empty() {
                        eprintln!("tubcal: playback failed ({error}); trying once more");
                        pl.set_stage("Reconnecting".into());
                        retry();
                    } else if S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| {
                        matches!(p.kind, Kind::Youtube | Kind::Live) && !p.alternative
                    })) {
                        retry_youtube_start(YoutubeStart { position: retry_position(), attempt: Attempt::Refresh }, &error);
                    } else {
                        pl.set_loading(false);
                        if !error.is_empty() {
                            eprintln!("tubcal: playback failed: {error}");
                        }
                        let film = S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.kind == Kind::Film));
                        pl.set_error(if film { "The stream stopped. Try again, or choose another under Streams." } else { "The stream stopped. Try again, or watch it on YouTube." }.into());
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn paused_changed(paused: bool) {
    if paused {
        post_progress(false);
    }
    p().set_paused(paused);
}

/// Ten times a second: carry mpv's state to the screen, post progress, hide
/// the controls when the pointer rests, run the sleep timer.
fn tick() {
    let pl = p();
    if !pl.get_active() {
        return;
    }
    let live = {
        let mut g = LIVE.lock().unwrap();
        match g.as_mut() {
            Some(l) if l.changed => {
                l.changed = false;
                Some(l.clone())
            }
            _ => None,
        }
    };
    if let Some(l) = live {
        pl.set_position(l.pos as f32);
        if l.dur > 0.0 {
            pl.set_duration(l.dur as f32);
        }
        // demuxer-cache-time is where the cache ends, not how much is in it
        pl.set_buffered(l.cache.max(l.pos) as f32);
        pl.set_buffering(l.buffering);
        pl.set_muted(l.muted);
        if S.with(|s| s.borrow().faded_from.is_none()) {
            pl.set_volume((l.volume / 100.0).clamp(0.0, 1.0) as f32);
        }
        pl.set_speed(S.with(|s| s.borrow().led.speed).unwrap_or(l.speed) as f32);
        if l.dw > 0 && l.dh > 0 {
            let a = l.dw as f32 / l.dh as f32;
            if (pl.get_aspect() - a).abs() > 0.01 {
                pl.set_aspect(a);
            }
        }
        // the chapter you're in
        let title = S.with(|s| {
            s.borrow().chapters.iter().rev().find(|(start, _, _)| l.pos + 0.25 >= *start).map(|c| c.2.clone()).unwrap_or_default()
        });
        if pl.get_chapter() != title.as_str() {
            pl.set_chapter(title.into());
        }
        // the local map follows along, so lists and resume points are current
        let (id, kind) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.item.s("id").to_string(), p.kind)).unzip());
        if let (Some(id), Some(kind)) = (id, kind) {
            if kind != Kind::Live && l.dur > 0.0 && S.with(|s| s.borrow().loaded) {
                store::set_progress(&id, l.pos, l.dur);
                if let Some(w) = watcher() {
                    w.tick(l.pos, l.dur);
                }
                if S.with(|s| s.borrow().last_post.elapsed() >= PROGRESS_EVERY) && !l.paused {
                    post_progress(false);
                }
            }
        }
    }

    // the controls and the pointer rest after a while when the picture is
    // playing, unless the pointer is on the controls
    let rest = S.with(|s| s.borrow().last_poke.elapsed() > REST_AFTER);
    if rest && !pl.get_paused() && pl.get_has_frame() && !pl.get_over_controls() {
        let mut changed = false;
        if pl.get_controls_shown() {
            pl.set_controls_shown(false);
            changed = true;
        }
        if pl.get_cursor_shown() {
            pl.set_cursor_shown(false);
            changed = true;
        }
        if changed {
            refresh_cursor();
        }
    }

    // the light around the picture follows the scene
    if pl.get_ambient() && pl.get_expanded() && !pl.get_fullscreen() && pl.get_has_frame() && !pl.get_paused() {
        let due = S.with(|s| s.borrow().last_glow.is_none_or(|t| t.elapsed() >= GLOW_EVERY));
        if due {
            S.with(|s| s.borrow_mut().last_glow = Some(Instant::now()));
            render::SAMPLE_WANTED.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    clock_line();

    // the comments load when you first look at them
    let tab = pl.get_tab().to_string();
    let changed_tab = S.with(|s| {
        let mut s = s.borrow_mut();
        let c = s.last_tab != tab;
        s.last_tab = tab.clone();
        c
    });
    if changed_tab && tab == "comments" {
        let need = S.with(|s| {
            let s = s.borrow();
            s.playing.as_ref().is_some_and(|p| p.kind != Kind::Anime && s.comments_for != p.vid)
        });
        if need {
            load_comments("top", false);
        }
    }
    // the related videos: when you look at Up next, or ahead of time for autoplay
    let want_related = S.with(|s| {
        let s = s.borrow();
        (s.last_tab == "queue" || s.autoplay)
            && !s.related_busy
            && s.playing.as_ref().is_some_and(|p| matches!(p.kind, Kind::Youtube | Kind::Live) && !p.vid.is_empty() && s.related_for != p.vid)
    });
    if want_related {
        load_related(false);
    }

    sleep_tick();
    keep_steady();
    keep_pace();
    warm_next();

    // keep the volume you set, between runs
    let save = S.with(|s| s.borrow().volume_saved_at.is_some_and(|t| t.elapsed() > Duration::from_secs(2)));
    if save {
        let v = S.with(|s| {
            let mut s = s.borrow_mut();
            s.volume_saved_at = None;
            s.want_volume
        });
        pool::spawn(move || {
            let _ = api().put("/settings", &json!({ "player_volume": v }));
        });
    }
}

// ── playing ─────────────────────────────────────────────────────────────────

fn kind_of(item: &Value) -> Kind {
    let extra = item.at("extra");
    if !extra.s("plays").is_empty() {
        Kind::Film
    } else if !item.at("extra").s("stream_key").is_empty() || item.s("platform") == "anime" {
        Kind::Anime
    } else if item.at("extra").s("live_status") == "is_live" {
        Kind::Live
    } else {
        Kind::Youtube
    }
}

/// What Saved keeps of an item: a film as it is, an episode as its series.
fn saves(item: &Value) -> &str {
    let id = item.at("extra").s("saves");
    if id.is_empty() { item.s("id") } else { id }
}

pub fn current_id() -> Option<String> {
    S.with(|s| s.borrow().playing.as_ref().map(|p| p.item.s("id").to_string()))
}

/// Play `item` now. `start`: where, or None to pick up where you left off.
pub fn play(item: Value, start: Option<f64>) {
    if player::asks(Ask::Play(&item, start)) {
        return;
    }
    play_resolved(item, start, None, None);
}

pub fn play_movie(item: Value, start: f64, source: MovieStream) {
    if player::asks(Ask::Play(&item, Some(start))) {
        return;
    }
    play_resolved(item, Some(start), None, Some(source));
}

fn play_resolved(item: Value, start: Option<f64>, video: Option<Result<Value, String>>, movie: Option<MovieStream>) {
    let Some(m) = mpv() else {
        toast::bad("Videos can't play: libmpv isn't available on this computer.");
        return;
    };
    // one thing sounds at a time
    crate::shell::sounds("player");
    post_progress(false);
    store::remember(&item);
    let kind = kind_of(&item);
    let vid = store::video_id(&item);
    // another stream of what's on: what you had open stays open
    let same = kind == Kind::Film && current_id().is_some_and(|id| id == item.s("id"));
    let (token, replacing) = S.with(|s| {
        let mut s = s.borrow_mut();
        let replacing = s.entry.take().is_some();
        s.loaded = false;
        s.jumped = None;
        s.youtube_start = None;
        s.chapters.clear();
        s.comments.set_vec(Vec::new());
        s.comments_for.clear();
        s.comments_next = None;
        s.last_tab.clear();
        s.queues.start(&item);
        s.related.clear();
        s.related_for.clear();
        s.related_next = None;
        s.related_busy = false;
        s.keep_sub = None;
        s.finding = None;
        s.steady.reset(Instant::now());
        s.playing = Some(Playing {
            item: item.clone(),
            movie: movie.clone(),
            transfer: None,
            film_subs: Default::default(),
            kind,
            vid: vid.clone(),
            streams: Vec::new(),
            itag: String::new(),
            alternative: false,
            anime: Value::Null,
            rungs: Vec::new(),
            rung: 0,
            auto: false,
        });
        (s.next_token(), replacing)
    });
    if replacing {
        let _ = m.command(&["stop"]);
    }
    use_upscaler();
    let pl = p();
    // the player's keys go to the player, not to a field left focused under it
    crate::take_keys();
    let extra = item.at("extra");
    let channel = if item.s("source").is_empty() { item.s("author") } else { item.s("source") };
    pl.set_active(true);
    pl.set_expanded(true);
    if !same {
        pl.set_drawer_open(false);
    }
    pl.set_item_id(item.s("id").into());
    pl.set_kind(match kind {
        Kind::Youtube => "youtube",
        Kind::Live => "live",
        Kind::Anime => "anime",
        Kind::Film if extra.s("kind") == "episode" => "series",
        Kind::Film => "film",
    }
    .into());
    pl.set_title(item.s("title").into());
    pl.set_channel(channel.into());
    pl.set_channel_id(extra.s("channel_id").into());
    pl.set_has_frame(false);
    pl.set_loading(true);
    pl.set_ended(false);
    pl.set_paused(false);
    pl.set_error("".into());
    pl.set_stage(match kind {
        Kind::Anime => "Finding the episode",
        _ => "Finding a stream",
    }
    .into());
    pl.set_position(0.0);
    pl.set_duration(store::progress(item.s("id")).map(|p| p.1 as f32).unwrap_or(0.0));
    pl.set_buffered(0.0);
    pl.set_chapters(ModelRc::default());
    pl.set_chapter("".into());
    pl.set_heat_path("".into());
    pl.set_qualities(ModelRc::default());
    pl.set_quality("".into());
    pl.set_quality_label("".into());
    pl.set_subtitles(ModelRc::default());
    pl.set_subtitle("".into());
    set_description(extra.s("description"));
    pl.set_meta_loading(false);
    pl.set_stats("".into());
    pl.set_tags(ModelRc::default());
    pl.set_comments_note("".into());
    pl.set_comments_loading(false);
    pl.set_comments_more(false);
    pl.set_comments_off(kind == Kind::Film);
    let rows = store::videos(Vec::new());
    S.with(|s| s.borrow_mut().related_rows = rows.clone());
    pl.set_related(rows);
    pl.set_related_loading(false);
    pl.set_related_more(false);
    pl.set_related_note("".into());
    pl.set_saved(store::is_saved(saves(&item)));
    pl.set_subscribed(store::sub_for(extra.s("channel_id")).is_some());
    pl.set_channel_note("".into());
    pl.set_channel_avatar(Default::default());
    pl.set_controls_shown(true);
    pl.set_cursor_shown(true);
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.last_poke = Instant::now();
        s.last_glow = None;
        s.clock_for.clear();
    });
    pl.set_glow_a(Default::default());
    pl.set_glow_b(Default::default());
    let tab = match kind {
        Kind::Anime => "episodes",
        Kind::Film if extra.s("kind") == "episode" => "episodes",
        Kind::Film => "about",
        Kind::Youtube | Kind::Live => "queue",
    };
    // the party's conversation stays open from one episode to the next
    if !same && !(kind == Kind::Anime && pl.get_tab() == "party") {
        pl.set_tab(tab.into());
    }
    if kind == Kind::Film {
        subtitles::clear(!item.at("extra").s("from").is_empty() || movie.is_some());
        // the line under the title leads back to its page
        pl.set_channel_id(format!("film:{}", extra.s("key")).into());
        pl.set_cover(Default::default());
        images::when(item.s("thumbnail"), Size::Thumb, move |img| {
            if current_token() == token {
                p().set_cover(img);
            }
        });
    }
    let resume = if start.is_none() && kind != Kind::Live { store::resume_at(item.s("id")) } else { 0.0 };
    pl.set_resume_at(resume as f32);
    let start = start.unwrap_or(resume);
    // the poster, until the first frame
    pl.set_poster(Default::default());
    let big = if kind == Kind::Film && !extra.s("still").is_empty() { extra.s("still") } else { item.s("thumbnail") }.to_string();
    images::when(&big, Size::Large, move |img| {
        if current_token() == token {
            // until the first frames, the poster lights the room
            if !p().get_has_frame() {
                if let Some(g) = ambient::glow_of(&img) {
                    set_glow(g);
                }
            }
            p().set_poster(img);
        }
    });
    if let Some(sub) = store::sub_for(extra.s("channel_id")) {
        images::when(sub.s("thumbnail"), Size::Face, move |img| {
            if current_token() == token {
                p().set_channel_avatar(img);
            }
        });
    }
    show_queue();
    for w in watchers() {
        if w.is_mine(&item) {
            w.started(&item);
        } else {
            w.stopped();
        }
    }
    watchers().iter().for_each(|w| w.playing_changed());

    if kind != Kind::Anime && extra.s("live_status") == "is_upcoming" {
        pl.set_loading(false);
        let when = extra.i("scheduled_at").map(fmt::until).unwrap_or_else(|| "soon".into());
        pl.set_error(format!("This starts {when}. Come back then.").into());
        load_youtube(token, vid, None, video);
        return;
    }

    match kind {
        Kind::Film => start_film(&item, start, movie, token),
        Kind::Anime => {
            let key = extra.s("stream_key").to_string();
            // looked up ahead (the countdown into it, or its Next button)
            let warm = S.with(|s| {
                let mut s = s.borrow_mut();
                match s.warm.take() {
                    Some(w) if w.key == key && w.at.elapsed() < WARM_KEEPS => Some(w),
                    other => {
                        s.warm = other;
                        None
                    }
                }
            });
            if let Some(w) = warm {
                #[cfg(debug_assertions)]
                eprintln!("tubcal: this episode was looked up ahead");
                start_episode(w.data, w.rungs, start);
            } else {
                pool::bg(
                    move || resolve_episode(&key),
                    move |res| {
                        if current_token() != token {
                            return;
                        }
                        match res {
                            Ok((_, data, rungs)) => start_episode(data, rungs, start),
                            Err(e) => fail(&e),
                        }
                    },
                );
            }
        }
        Kind::Youtube | Kind::Live => {
            let opening = YoutubeStart { position: start, attempt: Attempt::Initial };
            S.with(|s| s.borrow_mut().youtube_start = Some(opening));
            load_youtube(token, vid, Some(opening), video);
        }
    }
    record_open(&item);
}

fn start_youtube(data: &Value, position: f64) {
    let source = data.s("stream_source");
    if !source.is_empty() {
        if !alternatives_enabled() {
            fail("Playback settings changed. Try again.");
            return;
        }
        toast::say(&format!("Trying {source} for this video"));
    }
    let streams = data.list("streams");
    let cap = crate::local::get("max_height").as_i64().unwrap_or(1080);
    let Some(pick) = streams.iter().find(|s| s.i("height").unwrap_or(0) <= cap).or_else(|| streams.last()) else {
        fail(data["stream_error"].as_str().unwrap_or("YouTube didn't return a playable format. Try again later."));
        return;
    };
    set_qualities(streams, pick);
    S.with(|s| {
        let mut s = s.borrow_mut();
        if !source.is_empty() {
            let attempt = if data.b("can_try_piped") { Attempt::Alternative } else { Attempt::LastBackup };
            s.youtube_start = Some(YoutubeStart { position, attempt });
        }
        if let Some(pl) = s.playing.as_mut() {
            pl.alternative = !source.is_empty();
            pl.streams = streams.to_vec();
            pl.itag = pick.s("itag").to_string();
        }
    });
    if let Some(d) = data.f("duration").filter(|d| *d > 0.0) {
        p().set_duration(d as f32);
    }
    load(pick.s("url"), position);
}

fn retry_youtube_start(start: YoutubeStart, error: &str) {
    eprintln!("tubcal: YouTube start failed ({:?}): {error}", start.attempt);
    let Some(next) = start.next().filter(|n| !n.backup() || alternatives_enabled()) else {
        fail("The stream stopped. Try again, or watch it on YouTube.");
        return;
    };
    let token = current_token();
    S.with(|s| s.borrow_mut().youtube_start = Some(next));
    p().set_stage(if next.backup() { "Trying another source" } else { "Reconnecting" }.into());
    if next.attempt != Attempt::Reopen {
        let vid = S.with(|s| s.borrow().playing.as_ref().map(|pl| pl.vid.clone()));
        if let Some(vid) = vid {
            load_youtube(token, vid, Some(next), None);
        }
        return;
    }
    // Let a transient connection failure clear before reopening the same
    // stream. Keep the queue, metadata and history from the original click.
    slint::Timer::single_shot(Duration::from_millis(450), move || {
        if !awaiting_youtube(token, Some(next)) {
            return;
        }
        let url = S.with(|s| s.borrow().playing.as_ref()?.stream().map(|stream| stream.s("url").to_string()));
        if let Some(url) = url {
            load(&url, next.position);
        }
    });
}

fn current_token() -> u64 {
    S.with(|s| s.borrow().token)
}

fn fail(msg: &str) {
    let pl = p();
    pl.set_loading(false);
    pl.set_error(msg.into());
}

fn set_qualities(streams: &[Value], pick: &Value) {
    let mut seen = std::collections::HashSet::new();
    let choices: Vec<Choice> = streams
        .iter()
        .filter(|s| seen.insert(s.s("quality").to_string()))
        .map(|s| Choice { key: s.s("quality").into(), label: s.s("quality").into(), ..Default::default() })
        .collect();
    let pl = p();
    pl.set_qualities(ModelRc::new(VecModel::from(choices)));
    pl.set_quality(pick.s("quality").into());
}

// ── an episode's sizes ──────────────────────────────────────────────────────

/// Off the interface thread: what the source has for an episode, and its sizes.
fn resolve_episode(key: &str) -> Result<(String, Value, Vec<Rung>), String> {
    let data = api().get(&format!("/anime/stream/{}", seg(key)))?;
    let rungs = rungs_of(&data);
    Ok((key.to_string(), data, rungs))
}

/// The sizes: the variants of the source's HLS master, else its separate
/// files at named sizes ("1080p", "720p"). Empty: it plays as it comes.
fn rungs_of(data: &Value) -> Vec<Rung> {
    let streams = data.list("streams");
    let Some(first) = streams.first() else { return Vec::new() };
    if first.s("kind") == "hls" {
        let rungs = ladder::parse_master(data.s("master"), first.s("url"));
        if !rungs.is_empty() {
            return rungs;
        }
    }
    let mut rungs: Vec<Rung> = streams
        .iter()
        .filter_map(|s| {
            let height = s.s("quality").trim_end_matches('p').parse::<i64>().ok().filter(|h| *h > 0)?;
            Some(Rung { height, bandwidth: 0, url: s.s("url").to_owned(), hls_bitrate: None })
        })
        .collect();
    rungs.sort_by(|a, b| b.height.cmp(&a.height));
    rungs.dedup_by_key(|r| r.height);
    rungs
}

/// The quality chosen for episodes (Settings → Anime, or the player's menu).
fn episode_want() -> Want {
    Want::from_setting(&crate::local::get("anime_quality"))
}

fn start_episode(data: Value, rungs: Vec<Rung>, start: f64) {
    let streams = data.list("streams").to_vec();
    let Some(first) = streams.first().cloned() else {
        fail("No source had this episode.");
        return;
    };
    let want = episode_want();
    let cap = S.with(|s| s.borrow().auto_cap.filter(|(_, at)| at.elapsed() < CAP_FOR).map(|(h, _)| h));
    let rung = ladder::pick(&rungs, want, cap);
    let chosen = rungs.get(rung).cloned();
    if let Some(w) = watcher() {
        w.stream(&data);
    }
    S.with(|st| {
        if let Some(pl) = st.borrow_mut().playing.as_mut() {
            pl.itag = first.s("itag").to_string();
            pl.streams = streams;
            pl.anime = data;
            pl.rungs = rungs;
            pl.rung = rung;
            pl.auto = want == Want::Auto;
        }
    });
    show_episode_qualities();
    match chosen {
        Some(r) => load_with(&r.url, start, r.hls_bitrate),
        None => load(first.s("url"), start),
    }
}

/// The room's answer to how the item that's waiting can be played.
fn found(id: &str, found: Result<Found, String>) {
    let waiting = S.with(|s| s.borrow().finding);
    if waiting.is_none() || current_id().as_deref() != Some(id) {
        return;
    }
    match found {
        Err(e) => fail(&e),
        Ok(f) => {
            let token = S.with(|s| {
                let mut s = s.borrow_mut();
                s.finding = None;
                if let Some(pl) = s.playing.as_mut() {
                    pl.item = f.item.clone();
                    pl.movie = f.movie.clone();
                }
                s.token
            });
            subtitles::clear(true);
            if let Some(w) = watcher_of(&f.item) {
                w.started(&f.item);
            }
            start_film(&f.item, waiting.filter(|at| *at > 0.0).unwrap_or(f.start), f.movie, token);
        }
    }
}

/// Streams open on a worker. Archive and local files are ready.
fn start_film(item: &Value, start: f64, movie: Option<MovieStream>, token: u64) {
    let extra = item.at("extra");
    // another stream goes on from here, also when this one won't open
    p().set_position(start as f32);
    if movie.is_none() && extra.s("from").is_empty() {
        S.with(|s| s.borrow_mut().finding = Some(start));
        if !watcher_of(item).is_some_and(|w| w.find(item)) {
            fail("There's nothing to play here.");
        }
        return;
    }
    let rungs: Vec<Rung> = extra
        .list("rungs")
        .iter()
        .filter_map(|r| {
            let url = r.s("url");
            (!url.is_empty()).then(|| Rung { height: r.i("height").unwrap_or(0), bandwidth: r.i("bandwidth").unwrap_or(0), url: url.to_string(), hls_bitrate: None })
        })
        .collect();
    let want = Want::from_setting(&crate::local::get("film_quality"));
    let cap = S.with(|s| s.borrow().auto_cap.filter(|(_, at)| at.elapsed() < CAP_FOR).map(|(h, _)| h));
    let rung = if rungs.is_empty() { 0 } else { ladder::pick(&rungs, want, cap) };
    let url = rungs.get(rung).map(|r| r.url.clone()).unwrap_or_else(|| extra.s("play_url").to_string());
    S.with(|st| {
        if let Some(pl) = st.borrow_mut().playing.as_mut() {
            pl.rungs = rungs;
            pl.rung = rung;
            pl.auto = want == Want::Auto;
        }
    });
    show_episode_qualities();
    if let Some(d) = extra.f("length_seconds").filter(|d| *d > 0.0) {
        p().set_duration(d as f32);
    }
    if let Some(stream) = movie {
        if stream.is_p2p() {
            p().set_stage("Connecting to peers".into());
        }
        let (guard, open) = api().prepare_movie(stream);
        S.with(|s| s.borrow_mut().playing.as_mut().unwrap().transfer = Some(guard));
        pool::bg(open, move |result| {
            if current_token() != token {
                return;
            }
            match result {
                Ok(url) => {
                    p().set_stage("Buffering".into());
                    load(&url, start);
                }
                Err(message) => {
                    release_movie();
                    fail(&message);
                }
            }
        });
    } else if url.is_empty() {
        fail("That stream can't play. Choose another under Streams.");
    } else {
        load(&url, start);
    }
}

fn release_movie() {
    S.with(|s| {
        if let Some(playing) = s.borrow_mut().playing.as_mut() {
            playing.transfer = None;
        }
    });
}

/// The quality menu for an episode: Auto, then each size with its bitrate.
fn show_episode_qualities() {
    let Some((rungs, rung, auto)) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.rungs.clone(), p.rung, p.auto))) else { return };
    let pl = p();
    if rungs.len() < 2 {
        pl.set_qualities(ModelRc::default());
        pl.set_quality("".into());
        pl.set_quality_label("".into());
        return;
    }
    let now = rungs.get(rung).map(Rung::label).unwrap_or_default();
    let mut choices = vec![Choice {
        key: "auto".into(),
        label: "Auto".into(),
        note: if auto { now.clone() } else { rungs[0].label() }.into(),
        ..Default::default()
    }];
    choices.extend(rungs.iter().map(|r| Choice { key: r.label().into(), label: r.label().into(), note: r.rate().into(), ..Default::default() }));
    pl.set_qualities(ModelRc::new(VecModel::from(choices)));
    pl.set_quality(if auto { "auto".into() } else { now.as_str().into() });
    pl.set_quality_label(if auto { format!("Auto · {now}") } else { now }.into());
}

/// The same video again from where it is, on fresh connections: another size,
/// or the same one after it hung. Paused stays paused; the subtitles stay.
fn reopen_at(url: &str, hls_bitrate: Option<i64>) {
    let pl = p();
    let pos = pl.get_position() as f64;
    let paused = pl.get_paused();
    let sub = pl.get_subtitle().to_string();
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.loaded = false;
        s.keep_sub = Some(sub);
    });
    load_with(url, pos, hls_bitrate);
    if paused {
        if let Some(m) = mpv() {
            let _ = m.set_flag("pause", true);
        }
    }
}

fn switch_rung(i: usize) {
    let Some(r) = S.with(|s| {
        let mut s = s.borrow_mut();
        let pl = s.playing.as_mut()?;
        let r = pl.rungs.get(i).cloned()?;
        pl.rung = i;
        Some(r)
    }) else {
        return;
    };
    show_episode_qualities();
    reopen_at(&r.url, r.hls_bitrate);
}

fn pick_episode_quality(key: &str) {
    let Some((rungs, rung)) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.rungs.clone(), p.rung))) else { return };
    if rungs.is_empty() {
        return;
    }
    let (target, want) = if key == "auto" {
        // your choice lifts what Auto stepped down to
        S.with(|s| s.borrow_mut().auto_cap = None);
        (0, Want::Auto)
    } else {
        let Some(i) = rungs.iter().position(|r| r.label() == key) else { return };
        (i, if rungs[i].height > 0 { Want::Max(rungs[i].height) } else { Want::Auto })
    };
    S.with(|s| {
        if let Some(pl) = s.borrow_mut().playing.as_mut() {
            pl.auto = want == Want::Auto;
        }
    });
    remember_episode_quality(want);
    if target != rung {
        switch_rung(target);
    } else {
        show_episode_qualities();
    }
}

/// A choice from Settings: kept, and the episode on screen follows it.
pub fn set_episode_quality(want: Want) {
    if want == Want::Auto {
        S.with(|s| s.borrow_mut().auto_cap = None);
    }
    remember_episode_quality(want);
    let Some((rungs, rung)) = S.with(|s| s.borrow().playing.as_ref().filter(|p| p.kind == Kind::Anime).map(|p| (p.rungs.clone(), p.rung))) else {
        return;
    };
    if rungs.is_empty() {
        return;
    }
    let target = ladder::pick(&rungs, want, None);
    S.with(|s| {
        if let Some(pl) = s.borrow_mut().playing.as_mut() {
            pl.auto = want == Want::Auto;
        }
    });
    if target != rung {
        switch_rung(target);
    } else {
        show_episode_qualities();
    }
}

/// Keep the choice for later episodes, and show it in Settings.
fn remember_episode_quality(want: Want) {
    let v = match want {
        Want::Auto => json!("auto"),
        Want::Max(h) => json!(h),
    };
    if S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.kind == Kind::Film)) {
        crate::local::set("film_quality", v);
        return;
    }
    crate::local::set("anime_quality", v);
    ui().global::<crate::Prefs>().set_anime_quality(match want {
        Want::Auto => "auto".into(),
        Want::Max(h) => format!("{h}").into(),
    });
}

/// Ten times a second: is the picture stopping for data?
fn keep_steady() {
    let Some((kind, can_step_down)) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.kind, p.auto && p.rung + 1 < p.rungs.len()))) else {
        return;
    };
    if kind == Kind::Live {
        return;
    }
    let pl = p();
    let (waiting, cache_end) = LIVE.lock().unwrap().as_ref().map(|l| (l.buffering, l.cache)).unwrap_or((false, 0.0));
    let loaded = S.with(|s| s.borrow().loaded);
    let look = Look { playing: pl.get_has_frame() && loaded && !pl.get_paused() && !pl.get_ended(), waiting, cache_end, can_step_down };
    match S.with(|s| s.borrow_mut().steady.look(Instant::now(), look)) {
        Verdict::Fine => {}
        Verdict::Reopen => {
            eprintln!("tubcal: no data for a while; opening the stream again");
            reopen_here();
        }
        Verdict::Smaller(ratio) => smaller(ratio),
    }
}

// ── upscaling ───────────────────────────────────────────────────────────────

/// Give mpv the shader for an episode, and take it away for anything else.
/// The shader doubles the video, so it's nearly always made smaller again after,
/// and mpv's own filter for that is a soft one.
fn use_upscaler() {
    let Some(m) = mpv() else { return };
    let (shader, had) = S.with(|s| {
        let s = s.borrow();
        let episode = s.playing.as_ref().is_some_and(|p| p.kind == Kind::Anime);
        (s.upscaler.clone().filter(|_| episode), s.upscaling.clone())
    });
    let done = match (shader, had) {
        (Some(path), None) => {
            let before = m.get_str("dscale").unwrap_or_default();
            S.with(|s| s.borrow_mut().upscaling = Some(before));
            // added as one path: a whole list would be cut at every ":"
            m.set_str("dscale", "spline36").and(m.command(&["change-list", "glsl-shaders", "append", &path.to_string_lossy()]))
        }
        (None, Some(before)) => {
            S.with(|s| s.borrow_mut().upscaling = None);
            m.set_str("dscale", &before).and(m.command(&["change-list", "glsl-shaders", "clr", ""]))
        }
        _ => return,
    };
    if let Err(e) = done {
        eprintln!("tubcal: mpv didn't take the upscaling shader: {e}");
    }
}

/// The video's height and the picture's on the screen, when that's larger.
fn enlarged() -> Option<(i64, i64)> {
    let (w, h) = LIVE.lock().unwrap().as_ref().map(|l| (l.dw, l.dh)).filter(|(w, h)| *w > 0 && *h > 0)?;
    let pl = p();
    let scale = ui().window().scale_factor();
    let by = (pl.get_view_width() * scale / w as f32).min(pl.get_view_height() * scale / h as f32);
    let shown = (h as f32 * by).round() as i64;
    (shown > h).then_some((h, shown))
}

/// The player's button, or its key.
pub fn toggle_upscaling() {
    if !S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.kind == Kind::Anime)) {
        return;
    }
    let prefs = ui().global::<crate::Prefs>();
    let on = !prefs.get_anime_upscale();
    prefs.invoke_set_anime_upscale(on);
    if prefs.get_anime_upscale() != on {
        return;
    }
    toast::say(&match enlarged().filter(|_| p().get_has_frame()) {
        _ if !on => "Upscaling off".to_string(),
        Some((from, to)) => format!("Upscaling on: {from}p to {to}p"),
        None => "Upscaling on".to_string(),
    });
}

/// Ten times a second: can this computer draw the upscaled picture in time?
fn keep_pace() {
    let pl = p();
    let (waiting, dropped) = LIVE.lock().unwrap().as_ref().map(|l| (l.buffering, l.dropped)).unwrap_or((false, 0));
    let moving = pl.get_has_frame() && !pl.get_paused() && !pl.get_ended() && !waiting;
    let working = moving && S.with(|s| s.borrow().upscaling.is_some() && s.borrow().loaded);
    if S.with(|s| s.borrow_mut().pace.look(Instant::now(), working, dropped)) {
        if let Some(w) = watcher() {
            w.upscaling_too_slow();
        }
    }
}

/// The stream that's playing, opened again where it is.
fn reopen_here() {
    let Some((rung, stream)) = S.with(|s| {
        let s = s.borrow();
        let p = s.playing.as_ref()?;
        let stream = p.stream().cloned();
        Some((p.rungs.get(p.rung).cloned(), stream))
    }) else {
        return;
    };
    match (rung, stream) {
        (Some(r), _) => reopen_at(&r.url, r.hls_bitrate),
        (None, Some(st)) => reopen_at(st.s("url"), None),
        _ => {}
    }
}

/// Auto: one size down. `ratio`: how fast the stream came in, × real time
/// (for the log).
fn smaller(ratio: Option<f64>) {
    let Some((rungs, from)) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.rungs.clone(), p.rung))) else { return };
    let Some(to) = ladder::step_down(&rungs, from) else { return };
    let (a, b) = (rungs[from].label(), rungs[to].label());
    eprintln!("tubcal: {a} came in at {ratio:?}× real time; {b} now");
    S.with(|s| s.borrow_mut().auto_cap = Some((rungs[to].height, Instant::now())));
    switch_rung(to);
    toast::say(&format!("Playing at {b}: the connection was too slow for {a}."));
}

/// Near an episode's end, the next one in line is looked up, so it starts at
/// once when its turn comes.
fn warm_next() {
    let Some((id, kind)) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.item.s("id").to_string(), p.kind))) else { return };
    if kind != Kind::Anime || S.with(|s| s.borrow().warmed_for == id) {
        return;
    }
    let pl = p();
    let (pos, dur) = (pl.get_position() as f64, pl.get_duration() as f64);
    if dur <= 0.0 || pos < 30.0 || dur - pos > WARM_LEFT {
        return;
    }
    S.with(|s| s.borrow_mut().warmed_for = id);
    let Some(next) = queued_first() else { return };
    let key = next.at("extra").s("stream_key").to_string();
    if key.is_empty() {
        return;
    }
    pool::bg(
        move || resolve_episode(&key),
        |res| {
            if let Ok((key, data, rungs)) = res {
                S.with(|s| s.borrow_mut().warm = Some(Warm { key, data, rungs, at: Instant::now() }));
            }
        },
    );
}

fn load(url: &str, start: f64) {
    load_with(url, start, None);
}

/// `hls_bitrate`: the variant mpv takes from a master (None: the best).
fn load_with(url: &str, start: f64, hls_bitrate: Option<i64>) {
    let Some(m) = mpv() else { return };
    // A film file must not tell mpv to open another URL. Only HLS playlists
    // rewritten by the backend can reference further media in catalogue mode.
    let catalogue = S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.movie.is_some()));
    let references = !catalogue || url.ends_with(".m3u8");
    if m.set_flag("access-references", references).is_err() && catalogue {
        release_movie();
        fail("This version of mpv can't open the stream safely.");
        return;
    }
    let _ = m.set_str("hls-bitrate", &hls_bitrate.map(|b| b.to_string()).unwrap_or_else(|| "max".into()));
    S.with(|s| s.borrow_mut().steady.opened(Instant::now()));
    let title = S.with(|s| s.borrow().playing.as_ref().map(|p| p.item.s("title").to_string()).unwrap_or_default());
    let (vol, held) = S.with(|s| {
        let s = s.borrow();
        (s.want_volume, s.led.held)
    });
    let _ = m.set_str("force-media-title", if title.is_empty() { "Tubcal" } else { &title });
    let _ = m.set_str("start", &if start > 0.5 { format!("{start:.2}") } else { "none".into() });
    let _ = m.set_f64("volume", vol * 100.0);
    let _ = m.set_f64("speed", speed_now());
    let _ = m.set_str("sid", "no");
    let _ = m.set_flag("pause", held);
    S.with(|s| s.borrow_mut().last_post = Instant::now());
    match m.load(url) {
        Ok(entry) => S.with(|s| s.borrow_mut().entry = Some(entry)),
        Err(e) => {
            release_movie();
            fail(&format!("mpv wouldn't open it ({e})."));
        }
    }
    // the radio and other sounds give way (one sound at a time)
}

/// Once mpv has the file: subtitles and skip cues for an episode.
fn after_load() {
    let Some(m) = mpv() else { return };
    let (kind, anime, item) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.kind, p.anime.clone(), p.item.clone())).unwrap_or((Kind::Youtube, Value::Null, Value::Null)));
    if matches!(kind, Kind::Youtube | Kind::Live) {
        let audio = S.with(|s| {
            let state = s.borrow();
            let pl = state.playing.as_ref()?;
            let stream = pl.stream()?;
            stream.get("audio_url")?.as_str().map(str::to_owned)
        });
        if let Some(url) = audio {
            if let Err(e) = m.command(&["audio-add", &url, "select"]) {
                if let Some(start) = S.with(|s| s.borrow().youtube_start) {
                    // The video alone may already have queued a first frame.
                    S.with(|s| s.borrow_mut().end_file(EndReason::Error));
                    let _ = m.command(&["stop"]);
                    retry_youtube_start(start, &e);
                } else {
                    fail(&format!("Could not open the audio track ({e})."));
                }
            }
        }
        return;
    }
    if kind == Kind::Film {
        subtitles::after_load(m, &item);
        return;
    }
    // (address, label, language, the source's own pick)
    let subs: Vec<(String, String, String, bool)> = anime
        .list("subtitles")
        .iter()
        .map(|s| (s.s("src").to_string(), if s.s("label").is_empty() { s.s("lang") } else { s.s("label") }.to_string(), s.s("lang").to_string(), s.b("default")))
        .collect();
    let style = crate::settings::subtitle_style(store::settings().at("subtitle_style"));
    let keep = S.with(|s| s.borrow_mut().keep_sub.take());
    let (chosen, show) = match keep {
        // the same episode again (another size): the subtitles you had
        Some(k) => (k.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|i| *i < subs.len()), !k.is_empty()),
        // as the web's pickTrack: the language asked for, else the source's own
        // pick, else the first
        None => {
            let lang = style.s("lang").to_ascii_lowercase();
            let chosen = subs
                .iter()
                .position(|s| !lang.is_empty() && s.2.to_ascii_lowercase().starts_with(&lang))
                .or_else(|| subs.iter().position(|s| s.3))
                .or_else(|| (!subs.is_empty()).then_some(0));
            (chosen, style.b("show"))
        }
    };
    let mut choices = vec![Choice { key: "".into(), label: "Off".into(), ..Default::default() }];
    for (i, (src, label, lang, _)) in subs.iter().enumerate() {
        let flag = if Some(i) == chosen && show { "select" } else { "auto" };
        let _ = m.command(&["sub-add", src, flag, label, lang]);
        choices.push(Choice { key: format!("{}", i + 1).into(), label: label.as_str().into(), note: lang.as_str().into(), ..Default::default() });
    }
    apply_sub_style(&style);
    let pl = p();
    pl.set_subtitles(ModelRc::new(VecModel::from(choices)));
    pl.set_subtitle(match chosen {
        Some(i) if show => format!("{}", i + 1).into(),
        _ => "".into(),
    });
}

/// The subtitle look you chose in Settings, as mpv options. Settings → Subtitles
/// draws its preview from the same numbers.
fn apply_sub_style(raw: &Value) {
    let Some(m) = mpv() else { return };
    let style = crate::settings::subtitle_style(raw);
    let _ = m.set_f64("sub-font-size", 46.0 * style.f("size").unwrap_or(1.0));
    let theme = ui().global::<crate::Theme>();
    let font = match style.s("font") {
        "serif" => theme.get_serif().to_string(),
        "mono" => (if cfg!(windows) { "Consolas" } else { "monospace" }).to_string(),
        "system" => (if cfg!(windows) { "Segoe UI" } else { "sans-serif" }).to_string(),
        _ => theme.get_sans().to_string(),
    };
    let _ = m.set_str("sub-font", &font);
    let _ = m.set_flag("sub-bold", style.i("weight").unwrap_or(600) >= 600);
    let _ = m.set_str("sub-color", style.s("color"));
    let _ = m.set_str("sub-outline-color", "#E6000000");
    // the backdrop: one box around every line, its margin the shadow's offset
    let bg = style.f("bg").unwrap_or(0.0);
    let alpha = (bg * 255.0).round() as u8;
    let back = if bg > 0.0 { style.s("bg_color").trim_start_matches('#').to_string() } else { "000000".into() };
    let edge = style.s("edge");
    let shadow = if bg > 0.0 { 8.0 } else if edge == "shadow" { 2.5 } else { 0.0 };
    let shadow_alpha = if bg > 0.0 { alpha } else { 0xC8 };
    let _ = m.set_str("sub-back-color", &format!("#{shadow_alpha:02X}{back}"));
    let _ = m.set_str("sub-border-style", if bg > 0.0 { "background-box" } else { "outline-and-shadow" });
    let _ = m.set_f64("sub-shadow-offset", shadow);
    let _ = m.set_f64("sub-outline-size", if edge == "outline" { 2.5 } else { 0.0 });
    // the setting is the space under the last line, as a share of the picture
    let _ = m.set_f64("sub-margin-y", 0.0);
    let _ = m.set_f64("sub-pos", 100.0 - style.f("position").unwrap_or(6.0));
}

/// The subtitle style changed in Settings: an episode on screen takes it at once.
pub fn restyle_subtitles() {
    let anime = S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.kind == Kind::Anime || p.kind == Kind::Film));
    if anime {
        apply_sub_style(store::settings().at("subtitle_style"));
    }
}

fn record_open(item: &Value) {
    // a film's history is the Films room's own
    if crate::local::private() || kind_of(item) == Kind::Film {
        return;
    }
    let clean: serde_json::Map<String, Value> = item.as_object().map(|o| o.iter().filter(|(k, _)| !k.starts_with('_')).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    pool::spawn(move || {
        let _ = api().post("/history", &json!({ "item": Value::Object(clean) }));
    });
}

fn post_progress(fin: bool) {
    let Some((id, kind)) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.item.s("id").to_string(), p.kind))) else { return };
    if kind == Kind::Live || crate::local::private() {
        return;
    }
    let Some((mut pos, dur)) = store::progress(&id) else { return };
    if dur <= 0.0 {
        return;
    }
    if fin && pos >= dur - 1.5 {
        pos = dur;
        store::set_progress(&id, pos, dur);
    }
    S.with(|s| s.borrow_mut().last_post = Instant::now());
    if kind == Kind::Film {
        let item = S.with(|s| s.borrow().playing.as_ref().map(|p| p.item.clone())).unwrap_or_default();
        if let Some(w) = watcher_of(&item) {
            w.progress(&item, pos, dur);
        }
        return;
    }
    store::refresh();
    pool::spawn(move || {
        let _ = api().post(
            "/progress",
            &json!({ "item_id": id, "position": (pos * 10.0).round() / 10.0, "duration": (dur * 10.0).round() / 10.0 }),
        );
    });
}

// ── the queue ───────────────────────────────────────────────────────────────

fn with_queue<T>(f: impl FnOnce(&mut Vec<Value>) -> T) -> Option<T> {
    S.with(|s| {
        let mut s = s.borrow_mut();
        let kind = s.playing.as_ref()?.kind;
        Some(f(s.queues.for_kind(kind)))
    })
}

fn take_queued(index: usize) -> Option<Value> {
    with_queue(|q| (index < q.len()).then(|| q.remove(index))).flatten()
}

pub fn enqueue(item: Value) {
    store::remember(&item);
    let active = p().get_active();
    if !active {
        play(item, None);
        return;
    }
    let kind = kind_of(&item);
    let n = S.with(|s| {
        let mut s = s.borrow_mut();
        let queue = s.queues.for_kind(kind);
        queue.push(item);
        queue.len()
    });
    if matches!(kind, Kind::Youtube | Kind::Live) && matches!(p().get_kind().as_str(), "anime" | "film" | "series") {
        toast::say("Added to the YouTube queue");
        return;
    }
    show_queue();
    toast::say(&format!("Up next{}", if n > 1 { format!(" · {n} in line") } else { String::new() }));
}

/// Play these in order: the first now, the rest lined up behind it.
pub fn play_all(items: Vec<Value>) {
    let mut it = items.into_iter();
    let Some(first) = it.next() else { return };
    S.with(|s| {
        let mut s = s.borrow_mut();
        let queue = s.queues.for_kind(kind_of(&first));
        queue.clear();
        queue.extend(it.take(80));
    });
    play(first, None);
}

fn show_queue() {
    let rows: Vec<crate::Video> = with_queue(|q| q.iter().map(queue_row).collect()).unwrap_or_default();
    let next = rows
        .first()
        .map(|v| (v.id.clone(), v.title.clone()))
        .or_else(|| autoplay_pick().map(|i| (i.s("id").into(), i.s("title").into())));
    let (id, title) = next.unwrap_or_default();
    let pl = p();
    pl.set_queue(store::videos(rows));
    pl.set_next_id(id);
    pl.set_next_title(title);
}

fn queue_row(item: &Value) -> crate::Video {
    // an episode by its own still: its series' poster is on every one
    let mut item = item.clone();
    let still = item.at("extra").s("still").to_string();
    if kind_of(&item) == Kind::Film && !still.is_empty() {
        item["thumbnail"] = still.into();
    }
    let item = &item;
    let mut row = store::video(item, None);
    if kind_of(item) == Kind::Film {
        let extra = item.at("extra");
        if extra.s("kind") == "episode" && !extra.s("label").is_empty() {
            row.title = extra.s("label").into();
        }
    }
    if kind_of(item) == Kind::Anime {
        // The series name is already in the channel line. Keep future titles veiled.
        let extra = item.at("extra");
        if let Some(n) = extra.i("episode") {
            row.title = format!("Episode {n}").into();
        }
        if row.length.is_empty() && let Some(minutes) = extra.f("duration") {
            row.length = fmt::length(minutes * 60.0).into();
        }
    }
    row
}

/// Line `item` up next, quietly (the next episode).
pub fn line_up(item: Value) {
    store::remember(&item);
    S.with(|s| s.borrow_mut().queues.for_kind(kind_of(&item)).insert(0, item));
    show_queue();
}

pub fn has_next() -> bool {
    with_queue(|q| !q.is_empty()).unwrap_or(false)
}

pub fn queued_first() -> Option<Value> {
    with_queue(|q| q.first().cloned()).flatten()
}

/// Each episode in line, for its room to change (another language).
pub fn requeue(change: &dyn Fn(&mut Value)) {
    S.with(|s| s.borrow_mut().queues.episodes.iter_mut().for_each(change));
}

/// Chapters the player works out itself (an episode's opening and ending).
pub fn set_chapters(chs: Vec<(f64, String)>) {
    let rows: Vec<(f64, f64, String)> =
        chs.iter().enumerate().map(|(i, (start, t))| (*start, chs.get(i + 1).map(|c| c.0).unwrap_or(0.0), t.clone())).collect();
    let model: Vec<Chapter> = rows
        .iter()
        .map(|(a, b, t)| Chapter { start: *a as f32, end: *b as f32, title: t.into(), time: if *a < 1.0 { "0:00".into() } else { fmt::length(*a).into() } })
        .collect();
    S.with(|s| s.borrow_mut().chapters = rows);
    p().set_chapters(ModelRc::new(VecModel::from(model)));
}

/// With autoplay on and nothing lined up: the first related video you haven't
/// watched, leaving out live streams (one would never end).
fn autoplay_pick() -> Option<Value> {
    S.with(|s| {
        let s = s.borrow();
        let p = s.playing.as_ref().filter(|p| s.autoplay && p.kind == Kind::Youtube)?;
        let here = p.item.s("id");
        s.related
            .iter()
            .find(|i| i.s("id") != here && !store::watched(i.s("id")) && i.at("extra").s("live_status").is_empty())
            .cloned()
    })
}

pub fn next() -> bool {
    let item = take_queued(0).or_else(autoplay_pick);
    match item {
        Some(i) => {
            play(i, None);
            true
        }
        None => false,
    }
}

// ── controls ────────────────────────────────────────────────────────────────

pub fn toggle_pause() {
    let Some(m) = mpv() else { return };
    let pl = p();
    if pl.get_ended() {
        again();
        return;
    }
    if player::asks(Ask::Toggle) {
        return;
    }
    let _ = m.command(&["cycle", "pause"]);
    S.with(|s| s.borrow_mut().last_poke = Instant::now());
    pl.set_controls_shown(true);
}

/// From the start, once it has ended.
fn again() {
    if !player::asks(Ask::Again) {
        p().set_ended(false);
        replay(0.0);
    }
}

/// Something else is heard now, such as a voice message.
pub fn hush() {
    if p().get_active()
        && let Some(m) = mpv()
    {
        player::asks(Ask::Hush);
        let _ = m.set_flag("pause", true);
    }
}

pub fn seek_to(t: f64) {
    if !player::asks(Ask::To(t)) {
        jump(t);
    }
}

fn jump(t: f64) {
    if let Some(m) = mpv() {
        S.with(|s| s.borrow_mut().jumped = Some(Instant::now()));
        let _ = m.command(&["seek", &format!("{:.2}", t.max(0.0)), "absolute"]);
        p().set_position(t as f32);
    }
}

pub fn seek_by(d: f64) {
    if player::asks(Ask::To((f64::from(p().get_position()) + d).max(0.0))) {
        return;
    }
    if let Some(m) = mpv() {
        let _ = m.command(&["seek", &format!("{d:.2}"), "relative"]);
    }
}

pub fn seek_percent(pc: f64) {
    let dur = p().get_duration() as f64;
    if dur > 0.0 {
        seek_to(dur * pc);
    }
}

fn set_volume(v: f64) {
    let v = v.clamp(0.0, 1.0);
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.want_volume = v;
        s.volume_saved_at = Some(Instant::now());
    });
    if let Some(m) = mpv() {
        let _ = m.set_f64("volume", v * 100.0);
        if v > 0.0 {
            let _ = m.set_flag("mute", false);
        }
    }
    p().set_volume(v as f32);
}

pub fn nudge_volume(d: f64) {
    let v = S.with(|s| s.borrow().want_volume);
    set_volume(v + d);
}

pub fn toggle_mute() {
    if let Some(m) = mpv() {
        let _ = m.command(&["cycle", "mute"]);
    }
}

pub fn set_speed(speed: f64) {
    let speed = speed.clamp(0.25, 4.0);
    if player::asks(Ask::Speed(speed)) {
        return;
    }
    S.with(|s| s.borrow_mut().want_speed = speed);
    if let Some(m) = mpv() {
        let _ = m.set_f64("speed", speed);
    }
    p().set_speed(speed as f32);
    pool::spawn(move || {
        let _ = api().put("/settings", &json!({ "playback_rate": speed }));
    });
}

pub fn step_speed(up: bool) {
    const STEPS: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
    let cur = S.with(|s| {
        let s = s.borrow();
        s.led.speed.unwrap_or(s.want_speed)
    });
    let i = STEPS.iter().position(|s| (s - cur).abs() < 0.01).unwrap_or(2);
    let j = if up { (i + 1).min(STEPS.len() - 1) } else { i.saturating_sub(1) };
    set_speed(STEPS[j]);
    toast::say(&format!("Speed {}×", STEPS[j]));
}

fn pick_quality(label: &str) {
    let found = S.with(|s| {
        let s = s.borrow();
        let pl = s.playing.as_ref()?;
        pl.streams.iter().find(|x| x.s("quality") == label).cloned()
    });
    if S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.kind == Kind::Anime || p.kind == Kind::Film)) {
        pick_episode_quality(label);
        return;
    }
    let Some(st) = found else { return };
    let pos = retry_position();
    let paused = p().get_paused();
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.youtube_start = None;
        s.loaded = false;
        if let Some(pl) = s.playing.as_mut() {
            pl.itag = st.s("itag").to_string();
        }
    });
    p().set_quality(label.into());
    load(st.s("url"), pos);
    if paused {
        if let Some(m) = mpv() {
            let _ = m.set_flag("pause", true);
        }
    }
    if let Some(h) = st.i("height") {
        crate::local::set("max_height", json!(h));
    }
}

fn pick_subtitle(key: &str) {
    let Some(m) = mpv() else { return };
    if S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.kind == Kind::Film)) {
        subtitles::pick(m, key);
        return;
    }
    if key.is_empty() {
        let _ = m.set_str("sid", "no");
    } else {
        let _ = m.set_str("sid", key);
    }
    p().set_subtitle(key.into());
}

pub fn cycle_subtitle() {
    let pl = p();
    let subs: Vec<_> = pl.get_subtitles().iter().filter(|s| s.key != subtitles::OPEN_FILE && s.key != subtitles::ALL).collect();
    if subs.len() < 2 {
        return;
    }
    let cur = pl.get_subtitle();
    let i = subs.iter().position(|c| c.key == cur).unwrap_or(0);
    let next = &subs[(i + 1) % subs.len()];
    pick_subtitle(&next.key);
    toast::say(&format!("Subtitles: {}", next.label));
}

fn alternatives_enabled() -> bool {
    ui().global::<crate::Prefs>().get_video_fallback() && !crate::local::private()
}

pub fn using_alternative() -> bool {
    S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| p.alternative))
}

/// Drop any selected streams and quality choices from the previous session.
pub fn close_youtube() {
    if S.with(|s| s.borrow().playing.as_ref().is_some_and(|p| matches!(p.kind, Kind::Youtube | Kind::Live))) {
        close();
    }
}

pub fn close_p2p() {
    if S.with(|s| s.borrow().playing.as_ref().and_then(|p| p.movie.as_ref()).is_some_and(MovieStream::is_p2p)) {
        close();
    }
}

pub fn close() {
    if player::asks(Ask::Close) {
        return;
    }
    post_progress(false);
    watchers().iter().for_each(|w| w.stopped());
    if let Some(m) = mpv() {
        let _ = m.command(&["stop"]);
    }
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.playing = None;
        s.entry = None;
        s.youtube_start = None;
        s.loaded = false;
        s.next_token();
    });
    let pl = p();
    if pl.get_fullscreen() {
        toggle_fullscreen();
    }
    pl.set_active(false);
    pl.set_expanded(false);
    pl.set_has_frame(false);
    give_pointer_back();
}

pub fn minimize() {
    let pl = p();
    if pl.get_fullscreen() {
        toggle_fullscreen();
    }
    pl.set_drawer_open(false);
    pl.set_expanded(false);
    give_pointer_back();
}

pub fn toggle_fullscreen() {
    let pl = p();
    let on = !pl.get_fullscreen();
    if on {
        pl.set_expanded(true);
    }
    pl.set_fullscreen(on);
    ui().window().set_fullscreen(on);
}

fn step_chapter(dir: i32) {
    let pos = p().get_position() as f64;
    let target = S.with(|s| {
        let s = s.borrow();
        if dir > 0 {
            s.chapters.iter().find(|c| c.0 > pos + 1.0).map(|c| c.0)
        } else {
            let cur = s.chapters.iter().rposition(|c| c.0 <= pos + 0.5)?;
            // a few seconds in, "back" goes to this chapter's start
            if pos - s.chapters[cur].0 > 3.0 { Some(s.chapters[cur].0) } else { s.chapters.get(cur.saturating_sub(1)).map(|c| c.0) }
        }
    });
    if let Some(t) = target {
        seek_to(t);
    }
}

fn retry_position() -> f64 {
    S.with(|s| s.borrow().youtube_start).map_or_else(|| p().get_position() as f64, |start| start.position)
}

fn retry() {
    // A failed lookup hasn't started playback yet. Ask only for the video,
    // without re-recording history or reloading the recommendations.
    let pending = S.with(|s| {
        let s = s.borrow();
        Some((s.token, s.playing.as_ref()?.vid.clone(), s.youtube_start?))
    });
    if let Some((token, vid, start)) = pending {
        let opening = YoutubeStart { attempt: Attempt::Initial, ..start };
        S.with(|s| s.borrow_mut().youtube_start = Some(opening));
        let pl = p();
        pl.set_error("".into());
        pl.set_stage("Finding a stream".into());
        pl.set_loading(true);
        load_youtube(token, vid, Some(opening), None);
        return;
    }
    replay(retry_position());
}

fn replay(position: f64) {
    let current = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.item.clone(), p.movie.clone())));
    if let Some((item, movie)) = current {
        play_resolved(item, Some(position), None, movie);
    }
}

pub fn is_active() -> bool {
    p().get_active()
}

pub fn playing() -> Option<shell::Playing> {
    let pl = p();
    pl.get_active().then(|| {
        let item = S.with(|s| s.borrow().playing.as_ref().map(|p| p.item.clone())).unwrap_or_default();
        shell::Playing {
            title: pl.get_title().to_string(),
            from: if item.s("source").is_empty() { item.s("author").to_string() } else { item.s("source").to_string() },
            at: pl.get_position() as f64,
            long: pl.get_duration() as f64,
            paused: pl.get_paused() || pl.get_ended(),
        }
    })
}

/// Asked for in words rather than with a key.
pub fn control(what: &Control) -> Option<Result<String, String>> {
    let pl = p();
    if !pl.get_active() {
        return None;
    }
    let at = |t: f64| fmt::length(t.max(0.5));
    let pause = |on: bool| {
        if !player::asks(if on { Ask::Pause } else { Ask::Go })
            && let Some(m) = mpv()
        {
            let _ = m.set_flag("pause", on);
        }
    };
    let long = pl.get_duration() as f64;
    let seek = |t: f64| {
        if long > 0.0 && t >= long {
            return Err(format!("It's only {} long.", at(long)));
        }
        seek_to(t);
        Ok(format!("It's at {} now.", at(t)))
    };
    Some(Ok(match *what {
        Control::Pause => {
            pause(true);
            "It's paused.".into()
        }
        Control::Go => {
            if pl.get_ended() {
                again();
            } else {
                shell::sounds("player");
                pause(false);
            }
            "It plays on.".into()
        }
        Control::Close => {
            close();
            if pl.get_active() { "It can't be closed while others in the watch party are watching it. It's small now, at the bottom." } else { "The player is closed." }.into()
        }
        Control::Next if next() => "The next one is starting.".into(),
        Control::Next => return Some(Err("There's nothing after this one.".into())),
        Control::Again => {
            shell::sounds("player");
            seek_to(0.0);
            pause(false);
            "Playing from the beginning.".into()
        }
        Control::To(t) => return Some(seek(t)),
        Control::By(d) => return Some(seek((pl.get_position() as f64 + d).max(0.0))),
        Control::Volume(v) => {
            set_volume(v);
            format!("The volume is at {:.0}%.", v.clamp(0.0, 1.0) * 100.0)
        }
        Control::Louder(d) => {
            nudge_volume(d);
            format!("The volume is at {:.0}%.", S.with(|s| s.borrow().want_volume) * 100.0)
        }
        Control::Mute(on) => {
            if let Some(m) = mpv() {
                let _ = m.set_flag("mute", on);
            }
            if on { "It's muted." } else { "Its sound is on." }.into()
        }
        Control::Speed(s) => {
            set_speed(s);
            format!("It plays at {}× speed.", s.clamp(0.25, 4.0))
        }
        Control::Small => {
            minimize();
            "The player is small now, at the bottom.".into()
        }
        Control::Large => {
            pl.set_expanded(true);
            "The player fills the window.".into()
        }
        Control::Full(on) => {
            if pl.get_fullscreen() != on {
                toggle_fullscreen();
            }
            if on { "It's on the full screen." } else { "It's off the full screen." }.into()
        }
    }))
}

// ── the sleep timer ─────────────────────────────────────────────────────────

fn set_sleep(k: &str) {
    let pl = p();
    let sleep = match k {
        "off" => Sleep::Off,
        "end" => Sleep::End,
        m => match m.parse::<u64>() {
            Ok(min) => Sleep::At(Instant::now() + Duration::from_secs(min * 60)),
            Err(_) => Sleep::Off,
        },
    };
    restore_fade();
    S.with(|s| s.borrow_mut().sleep = sleep);
    pl.set_sleep(match sleep {
        Sleep::Off => "".into(),
        Sleep::End => "end".into(),
        Sleep::At(_) => format!("{k} min").into(),
    });
    toast::say(match sleep {
        Sleep::Off => "Sleep timer off",
        Sleep::End => "Stops when this ends",
        Sleep::At(_) => "Sleep timer set",
    });
}

fn restore_fade() {
    let from = S.with(|s| s.borrow_mut().faded_from.take());
    if let (Some(v), Some(m)) = (from, mpv()) {
        let _ = m.set_f64("volume", v * 100.0);
    }
}

fn sleep_tick() {
    let Sleep::At(deadline) = S.with(|s| s.borrow().sleep) else { return };
    let pl = p();
    let now = Instant::now();
    if now >= deadline {
        player::asks(Ask::Hush);
        if let Some(m) = mpv() {
            let _ = m.set_flag("pause", true);
        }
        restore_fade();
        S.with(|s| s.borrow_mut().sleep = Sleep::Off);
        pl.set_sleep("".into());
        post_progress(false);
        return;
    }
    let left = (deadline - now).as_secs_f64();
    let mins = (left / 60.0).ceil() as i64;
    let label = if left < 60.0 { format!("{}s", left.ceil() as i64) } else { format!("{mins} min") };
    if pl.get_sleep() != label.as_str() {
        pl.set_sleep(label.into());
    }
    // fade out over the last twelve seconds
    if left < FADE {
        let base = S.with(|s| {
            let mut s = s.borrow_mut();
            let v = s.want_volume;
            *s.faded_from.get_or_insert(v)
        });
        if let Some(m) = mpv() {
            let _ = m.set_f64("volume", base * 100.0 * (left / FADE));
        }
    }
}

// ── about the video: chapters, the ridge, the description ──────────────────

pub fn set_description(text: &str) {
    p().set_description(ModelRc::new(VecModel::from(rich::paragraphs(text))));
}

/// The stream lookup also returns the metadata. Open mpv first, then fill
/// the sidebar from the same response. Upcoming videos need only the details.
fn load_youtube(token: u64, vid: String, start: Option<YoutubeStart>, resolved: Option<Result<Value, String>>) {
    if vid.is_empty() {
        if start.is_some() {
            fail("Invalid video ID.");
        }
        return;
    }
    let query = start.map_or("", YoutubeStart::query);
    if query.is_empty() {
        p().set_meta_loading(true);
    }
    let apply = move |res: Result<Value, String>| {
        if !awaiting_youtube(token, start) {
            return;
        }
        let pl = p();
        pl.set_meta_loading(false);
        let meta = match res {
            Ok(meta) => meta,
            Err(e) => {
                if start.is_some() {
                    fail(&e);
                }
                return;
            }
        };
        if let Some(start) = start {
            start_youtube(&meta, start.position);
            if !query.is_empty() {
                return;
            }
        }
        // chapters
        let chs: Vec<(f64, f64, String)> = meta
            .list("chapters")
            .iter()
            .map(|c| (c.f("start").unwrap_or(0.0), c.f("end").unwrap_or(0.0), c.s("title").to_string()))
            .collect();
        let rows: Vec<Chapter> = chs
            .iter()
            .map(|(s, e, t)| Chapter { start: *s as f32, end: *e as f32, title: t.into(), time: fmt::length(*s).replace("", "").into() })
            .map(|mut c| {
                if c.time.is_empty() {
                    c.time = "0:00".into();
                }
                c
            })
            .collect();
        S.with(|s| s.borrow_mut().chapters = chs);
        pl.set_chapters(ModelRc::new(VecModel::from(rows)));
        // the most-replayed ridge
        let heat: Vec<f64> = meta.list("heatmap").iter().filter_map(Value::as_f64).collect();
        pl.set_heat_path(ridge(&heat).into());
        // words
        if !meta.s("description").trim().is_empty() {
            set_description(meta.s("description"));
        }
        let mut stats = Vec::new();
        if let Some(v) = meta.i("view_count") {
            stats.push(format!("{} views", fmt::grouped(v)));
        }
        if let Some(l) = meta.i("like_count") {
            stats.push(format!("{} likes", fmt::grouped(l)));
        }
        if let Some(t) = meta.i("published_at") {
            stats.push(fmt::long_date(t));
        }
        pl.set_stats(stats.join("  ·  ").into());
        let tags: Vec<SharedString> = meta.list("tags").iter().filter_map(Value::as_str).take(12).map(SharedString::from).collect();
        pl.set_tags(ModelRc::new(VecModel::from(tags)));
        if let Some(n) = meta.i("channel_followers") {
            pl.set_channel_note(format!("{} subscribers", fmt::count(n)).into());
        }
        if let Some(n) = meta.i("comment_count") {
            pl.set_comments_note(format!("{} comments", fmt::grouped(n)).into());
        }
        if pl.get_title().is_empty() {
            pl.set_title(meta.s("title").into());
        }
        if pl.get_channel().is_empty() {
            pl.set_channel(meta.s("author").into());
        }
        let cid = meta.s("channel_id").to_string();
        if pl.get_channel_id().is_empty() && !cid.is_empty() {
            pl.set_channel_id(cid.as_str().into());
            pl.set_subscribed(store::sub_for(&cid).is_some());
        }
        if meta.s("live_status") == "is_live" {
            pl.set_kind("live".into());
        }
        // the channel's face, when it isn't one you follow
        if !meta.list("streams").is_empty() && store::sub_for(&cid).is_none() && !cid.is_empty() {
            pool::bg(
                move || api().get(&format!("/youtube/channel/{}/about", seg(&cid))),
                move |res| {
                    if let Ok(about) = res {
                        images::when(about.s("thumbnail"), Size::Face, move |img| {
                            if current_token() == token {
                                p().set_channel_avatar(img);
                            }
                        });
                    }
                },
            );
        }
    };
    // A link already needed a lookup to build the item. Use that result
    // directly, including a refusal, so a click never starts a second lookup.
    if let Some(result) = resolved {
        apply(result);
    } else {
        let endpoint = if start.is_some() { "stream" } else { "video" };
        pool::interactive(move || api().get(&format!("/youtube/{endpoint}/{}{query}", seg(&vid))), apply);
    }
}

/// The heatmap as a smooth ridge on a 1000×100 box.
fn ridge(values: &[f64]) -> String {
    if values.len() < 2 {
        return String::new();
    }
    let n = values.len() as f64;
    let mut d = String::from("M 0 100");
    for (i, v) in values.iter().enumerate() {
        let x = (i as f64 + 0.5) / n * 1000.0;
        let y = 100.0 - v.clamp(0.0, 1.0) * 92.0;
        d.push_str(&format!(" L {x:.1} {y:.1}"));
    }
    d.push_str(" L 1000 100 Z");
    d
}

// ── comments ────────────────────────────────────────────────────────────────

fn comment_row(c: &Value, depth: i32, vid: &str) -> Comment {
    let likes = c.i("score").filter(|n| *n > 0).map(fmt::count).unwrap_or_default();
    let avatar_url = c.s("author_thumb").to_string();
    Comment {
        id: c.s("id").into(),
        author: c.s("author").into(),
        author_id: c.s("author_id").into(),
        avatar: images::get(&avatar_url, Size::Face),
        avatar_url: avatar_url.into(),
        body: rich::styled(&rich::html(c.s("body_html"), vid)),
        when: fmt::ago(c.i("created_at").unwrap_or(0)).into(),
        likes: likes.into(),
        replies: c.i("reply_count").unwrap_or(0) as i32,
        reply_token: c.s("reply_token").into(),
        owner: c.b("is_owner"),
        pinned: c.b("is_pinned"),
        hearted: c.b("hearted"),
        edited: c.b("edited"),
        depth,
        open: false,
        loading: false,
    }
}

fn set_comment_avatar(c: &mut Comment, url: &str, img: &slint::Image) -> bool {
    if c.avatar_url == url {
        c.avatar = img.clone();
        true
    } else {
        false
    }
}

// ── related videos ──────────────────────────────────────────────────────────

/// The videos YouTube shows beside this one, a slice at a time (`more`: the next).
fn load_related(more: bool) {
    let Some(vid) = S.with(|s| {
        let s = s.borrow();
        if s.related_busy {
            return None;
        }
        s.playing.as_ref().filter(|p| matches!(p.kind, Kind::Youtube | Kind::Live) && !p.vid.is_empty()).map(|p| p.vid.clone())
    }) else {
        return;
    };
    let cont = if more { S.with(|s| s.borrow().related_next.clone()) } else { None };
    if more && cont.is_none() {
        return;
    }
    let token = current_token();
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.related_busy = true;
        s.related_for = vid.clone();
    });
    let pl = p();
    pl.set_related_loading(true);
    pl.set_related_note("".into());
    pool::bg(
        move || {
            let q: Vec<(&str, &str)> = cont.as_deref().map(|c| vec![("continuation", c)]).unwrap_or_default();
            api().get(&format!("/youtube/related/{}{}", seg(&vid), query(&q)))
        },
        move |res| {
            if current_token() != token {
                return;
            }
            S.with(|s| s.borrow_mut().related_busy = false);
            let pl = p();
            pl.set_related_loading(false);
            match res {
                Ok(d) => {
                    let next = d.get("continuation").and_then(Value::as_str).map(str::to_string);
                    let (fresh, rows, more_left, none) = S.with(|s| {
                        let mut s = s.borrow_mut();
                        let room = RELATED_MAX.saturating_sub(s.related.len());
                        let fresh: Vec<Value> = d
                            .list("items")
                            .iter()
                            .filter(|i| !i.s("id").is_empty() && !s.related.iter().any(|h| h.s("id") == i.s("id")))
                            .take(room)
                            .cloned()
                            .collect();
                        s.related.extend(fresh.iter().cloned());
                        s.related_next = if s.related.len() >= RELATED_MAX || fresh.is_empty() { None } else { next };
                        (fresh, s.related_rows.clone(), s.related_next.is_some(), s.related.is_empty())
                    });
                    if let Some(m) = rows.as_any().downcast_ref::<VecModel<crate::Video>>() {
                        for item in &fresh {
                            let mut v = store::video(item, None);
                            // YouTube says only "9 years ago"
                            v.when = fmt::ago_rough(item.i("published_at").unwrap_or(0)).into();
                            m.push(v);
                        }
                    }
                    pl.set_related_more(more_left);
                    if none {
                        pl.set_related_note("YouTube shows nothing beside this one.".into());
                    }
                    // autoplay's pick may have arrived
                    show_queue();
                }
                Err(e) => {
                    eprintln!("tubcal: related videos: {e}");
                    if more {
                        pl.set_related_more(false);
                    } else {
                        pl.set_related_note("The related videos didn't load.".into());
                    }
                }
            }
        },
    );
}

fn load_comments(sort: &str, more: bool) {
    let Some((vid, token)) = S.with(|s| s.borrow().playing.as_ref().map(|p| p.vid.clone())).map(|v| (v, current_token())) else {
        return;
    };
    let cont = if more { S.with(|s| s.borrow().comments_next.clone()) } else { None };
    if more && cont.is_none() {
        return;
    }
    let pl = p();
    pl.set_comments_loading(true);
    pl.set_comments_sort(sort.into());
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.comments_sort = sort.to_string();
        s.comments_for = vid.clone();
        if !more {
            s.comments.set_vec(Vec::new());
            images::watch_model(&s.comments, set_comment_avatar);
        }
    });
    let sort = sort.to_string();
    pool::bg(
        move || {
            let mut q = vec![("sort", sort.as_str())];
            if let Some(c) = cont.as_deref() {
                q.push(("continuation", c));
            }
            api().get(&format!("/youtube/comments/{}{}", seg(&vid), query(&q))).map(|d| (vid, d))
        },
        move |res| {
            if current_token() != token {
                return;
            }
            let pl = p();
            pl.set_comments_loading(false);
            match res {
                Ok((vid, d)) => {
                    if d.b("disabled") {
                        pl.set_comments_off(true);
                        if pl.get_tab() == "comments" {
                            pl.set_tab("queue".into());
                        }
                        return;
                    }
                    let next = d.get("continuation").and_then(Value::as_str).map(str::to_string);
                    pl.set_comments_more(next.is_some());
                    if let Some(n) = d.i("count") {
                        pl.set_comments_note(format!("{} comments", fmt::grouped(n)).into());
                    }
                    S.with(|s| {
                        let mut s = s.borrow_mut();
                        s.comments_next = next;
                        for c in d.list("comments") {
                            s.comments.push(comment_row(c, 0, &vid));
                        }
                    });
                }
                Err(e) => toast::bad(&e),
            }
        },
    );
}

fn toggle_replies(id: &str) {
    let model = S.with(|s| s.borrow().comments.clone());
    let Some(i) = (0..model.row_count()).find(|i| model.row_data(*i).is_some_and(|c| c.id == id)) else { return };
    let mut row = model.row_data(i).unwrap();
    if row.open {
        // fold: take its replies out
        while i + 1 < model.row_count() && model.row_data(i + 1).is_some_and(|c| c.depth > 0) {
            model.remove(i + 1);
        }
        row.open = false;
        model.set_row_data(i, row);
        return;
    }
    row.loading = true;
    let token_str = row.reply_token.to_string();
    model.set_row_data(i, row);
    let vid = S.with(|s| s.borrow().playing.as_ref().map(|p| p.vid.clone())).unwrap_or_default();
    let id = id.to_string();
    let token = current_token();
    pool::bg(
        move || api().get(&format!("/youtube/comments/{}/replies{}", seg(&vid), query(&[("token", &token_str)]))).map(|d| (vid, d)),
        move |res| {
            if current_token() != token {
                return;
            }
            let model = S.with(|s| s.borrow().comments.clone());
            let Some(i) = (0..model.row_count()).find(|i| model.row_data(*i).is_some_and(|c| c.id == id)) else { return };
            let mut row = model.row_data(i).unwrap();
            row.loading = false;
            match res {
                Ok((vid, d)) => {
                    let list = if d.is_array() { d.as_array().cloned().unwrap_or_default() } else { d.list("comments").to_vec() };
                    for (k, c) in list.iter().enumerate() {
                        model.insert(i + 1 + k, comment_row(c, 1, &vid));
                    }
                    row.open = true;
                }
                Err(e) => toast::bad(&e),
            }
            model.set_row_data(i, row);
        },
    );
}

// ── links, sharing ──────────────────────────────────────────────────────────

fn link(l: &str) {
    if let Some(t) = l.strip_prefix("t:") {
        if let Ok(t) = t.parse::<f64>() {
            seek_to(t);
        }
        return;
    }
    // another YouTube video plays here
    if let Ok(u) = url::Url::parse(l) {
        let host = u.host_str().unwrap_or("").trim_start_matches("www.").trim_start_matches("m.");
        let id = match host {
            "youtube.com" if u.path() == "/watch" => u.query_pairs().find(|(k, _)| k == "v").map(|(_, v)| v.to_string()),
            "youtu.be" => u.path_segments().and_then(|mut s| s.next()).map(str::to_string),
            "youtube.com" if u.path().starts_with("/shorts/") || u.path().starts_with("/live/") => {
                u.path_segments().and_then(|mut s| s.nth(1)).map(str::to_string)
            }
            _ => None,
        };
        if let Some(id) = id.filter(|i| i.len() == 11) {
            let t = u.query_pairs().find(|(k, _)| k == "t").and_then(|(_, v)| v.trim_end_matches('s').parse::<f64>().ok());
            open_video(&id, t);
            return;
        }
        if u.path().starts_with("/@") && host == "youtube.com" {
            crate::actions::open_web(l);
            return;
        }
    }
    crate::actions::open_web(l);
}

/// A video known only by its id: its details first, then it plays.
pub fn open_video(id: &str, t: Option<f64>) {
    // Reserve the click before the lookup. Two links can resolve out of order.
    let token = S.with(|s| s.borrow_mut().next_token());
    let id = id.to_string();
    let thumb = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
    pool::interactive(
        {
            let id = id.clone();
            move || api().get(&format!("/youtube/video/{}", seg(&id)))
        },
        move |res| {
            if current_token() != token {
                return;
            }
            let meta = res.as_ref().unwrap_or(&Value::Null);
            let mut extra = json!({ "video_id": id, "channel_id": meta.s("channel_id") });
            if !meta.s("live_status").is_empty() && meta.s("live_status") != "not_live" {
                extra["live_status"] = json!(meta.s("live_status"));
            }
            if let Some(d) = meta.f("duration") {
                extra["length_seconds"] = json!(d);
            }
            let item = json!({
                "id": format!("yt:{id}"),
                "platform": "youtube",
                "title": meta.s("title"),
                "url": format!("https://www.youtube.com/watch?v={id}"),
                "thumbnail": thumb,
                "source": meta.s("author"),
                "published_at": meta.i("published_at").unwrap_or(0),
                "extra": extra,
            });
            if player::asks(Ask::Play(&item, t)) {
                return;
            }
            play_resolved(item, t, Some(res), None);
        },
    );
}

fn web_link(with_time: bool) -> Option<String> {
    let (item, kind, vid) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.item.clone(), p.kind, p.vid.clone())))?;
    let t = p().get_position() as i64;
    if kind == Kind::Anime || kind == Kind::Film {
        let u = item.s("url");
        return (u.starts_with("https://") || u.starts_with("http://")).then(|| u.to_string());
    }
    Some(if with_time && t > 3 && kind != Kind::Live { format!("https://youtu.be/{vid}?t={t}") } else { format!("https://youtu.be/{vid}") })
}

fn copy_link() {
    if let Some(l) = web_link(true) {
        crate::actions::copy(&l);
        toast::say("Link copied with the current time");
    }
}

fn open_on_web() {
    if let Some(l) = web_link(true) {
        if let Some(m) = mpv() {
            let _ = m.set_flag("pause", true);
        }
        crate::actions::open_web(&l);
    }
}

fn toggle_subscribe() {
    let pl = p();
    let cid = pl.get_channel_id().to_string();
    if cid.is_empty() {
        return;
    }
    pl.set_sub_busy(true);
    let name = pl.get_channel().to_string();
    crate::actions::toggle_follow(&cid.clone(), &name, move |now| {
        let pl = p();
        pl.set_sub_busy(false);
        if pl.get_channel_id() == cid.as_str() {
            pl.set_subscribed(now);
        }
    });
}

/// The saved flag on the playing item, after a save anywhere.
pub fn saved_changed(id: &str) {
    if current_id().as_deref() == Some(id) {
        p().set_saved(store::is_saved(id));
    }
}

/// What mpv is playing, for the development driver.
#[cfg(debug_assertions)]
pub fn probe() -> String {
    let Some(m) = mpv() else { return "no mpv".into() };
    let g = |k: &str| m.get_str(k).unwrap_or_else(|| "-".into());
    let pl = p();
    format!(
        "upscaling={:?} dscale={} dropped={} shaders={} related={} more={} loading={} note={:?} autoplay={} queue={} next={:?} title={:?} cursor={} controls={} over={} in={} paused={} glow-b={} clock={:?} ends={:?} left={:?} quality={} label={:?} options={} height={} sid={} hls-bitrate={} pos={} cache-end={} buffering={} path={}",
        S.with(|s| s.borrow().upscaling.is_some()).then(enlarged),
        g("dscale"),
        g("frame-drop-count"),
        g("glsl-shaders"),
        S.with(|s| s.borrow().related.len()),
        pl.get_related_more(),
        pl.get_related_loading(),
        pl.get_related_note().as_str(),
        pl.get_autoplay(),
        pl.get_queue().row_count(),
        pl.get_next_title().as_str(),
        pl.get_title().as_str(),
        pl.get_cursor_shown(),
        pl.get_controls_shown(),
        pl.get_over_controls(),
        pl.get_pointer_in(),
        pl.get_paused(),
        pl.get_glow_b_on(),
        pl.get_clock().as_str(),
        pl.get_ends_at().as_str(),
        pl.get_time_left().as_str(),
        pl.get_quality(),
        pl.get_quality_label().as_str(),
        pl.get_qualities().row_count(),
        g("video-params/h"),
        g("sid"),
        g("hls-bitrate"),
        g("time-pos"),
        g("demuxer-cache-time"),
        g("paused-for-cache"),
        g("path").chars().take(90).collect::<String>(),
    )
}

/// A line of a development script (the core's devtools.rs).
#[cfg(debug_assertions)]
pub fn drive(cmd: &str, arg: &str) -> bool {
    let pl = p();
    match cmd {
        "seek" => seek_to(arg.parse().unwrap_or(0.0)),
        "pause" => toggle_pause(),
        "mute" => toggle_mute(),
        "expand" => pl.set_expanded(true),
        "minimize" => minimize(),
        "close" => close(),
        "tab" => pl.set_tab(arg.into()),
        "quality" => pl.invoke_pick_quality(arg.into()),
        "probe" => eprintln!("tubcal-drive: {}", probe()),
        _ => return false,
    }
    true
}

/// Before the app quits: the last progress, synchronously.
pub fn shutdown() {
    release_movie();
    let Some((id, kind)) = S.with(|s| s.borrow().playing.as_ref().map(|p| (p.item.s("id").to_string(), p.kind))) else { return };
    if kind == Kind::Live {
        return;
    }
    if kind == Kind::Film {
        post_progress(false);
        return;
    }
    if let Some((pos, dur)) = store::progress(&id) {
        if dur > 0.0 && !crate::local::private() {
            let _ = api().post("/progress", &json!({ "item_id": id, "position": pos, "duration": dur }));
        }
    }
}

// ── the pointer, the light, the clock ───────────────────────────────────────

/// The pointer moved over the picture (window coordinates). A move of a pixel
/// or two wakes the controls and the pointer; the same place again (the event
/// `refresh_cursor` sends) does nothing.
fn pointer_moved(x: f32, y: f32) {
    let moved = S.with(|s| {
        let mut s = s.borrow_mut();
        let far = s.pointer.is_none_or(|(px, py)| (px - x).abs() + (py - y).abs() > 1.5);
        s.pointer = Some((x, y));
        if far {
            s.last_poke = Instant::now();
        }
        far
    });
    if !moved {
        return;
    }
    let pl = p();
    let woke = !pl.get_controls_shown() || !pl.get_cursor_shown();
    pl.set_controls_shown(true);
    pl.set_cursor_shown(true);
    if woke {
        refresh_cursor();
    }
}

/// The window sets the pointer's shape only when the pointer moves, so a
/// pointer resting on the picture would keep showing (or stay hidden) until
/// it's nudged. Send the window a move to the very place it rests, once the
/// interface has caught up, so it takes the new shape now.
fn refresh_cursor() {
    let pl = p();
    if !pl.get_pointer_in() || !pl.get_expanded() {
        return;
    }
    let Some((x, y)) = S.with(|s| s.borrow().pointer) else { return };
    slint::Timer::single_shot(Duration::from_millis(16), move || {
        if p().get_pointer_in() {
            ui().window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
        }
    });
}

/// The picture went away under a pointer it had hidden: show the pointer
/// again where it rests, without waiting for a move.
fn give_pointer_back() {
    let pl = p();
    let hidden = !pl.get_cursor_shown();
    pl.set_cursor_shown(true);
    let was_in = pl.get_pointer_in();
    pl.set_pointer_in(false);
    pl.set_over_controls(false);
    if !hidden || !was_in {
        return;
    }
    let Some((x, y)) = S.with(|s| s.borrow().pointer) else { return };
    slint::Timer::single_shot(Duration::from_millis(16), move || {
        ui().window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
    });
}

/// A new light: it goes in the layer that's out, and the layers cross over.
fn set_glow(img: slint::Image) {
    let pl = p();
    if pl.get_glow_b_on() {
        pl.set_glow_a(img);
        pl.set_glow_b_on(false);
    } else {
        pl.set_glow_b(img);
        pl.set_glow_b_on(true);
    }
}

/// The clock over the theatre, and when what's playing ends at this speed.
fn clock_line() {
    let pl = p();
    if !pl.get_expanded() {
        return;
    }
    let now = fmt::now();
    let left = (pl.get_duration() - pl.get_position()) as f64 / pl.get_speed().max(0.1) as f64;
    let live = pl.get_kind() == "live";
    // the end moves with seeks and speed
    let ends = if !live && pl.get_duration() > 1.0 && left > 0.0 { now + left.round() as i64 } else { 0 };
    let clock = fmt::clock_at(now);
    let (ends_at, left) = if ends > 0 { (fmt::clock_at(ends), short_left(left)) } else { (String::new(), String::new()) };
    let key = format!("{clock}|{ends_at}|{left}");
    if S.with(|s| s.borrow().clock_for == key) {
        return;
    }
    S.with(|s| s.borrow_mut().clock_for = key);
    pl.set_clock(clock.into());
    pl.set_ends_at(ends_at.into());
    pl.set_time_left(left.into());
}

/// "7 min", "1 h 4 min", "under a minute".
fn short_left(secs: f64) -> String {
    let m = (secs / 60.0).round() as i64;
    if m < 1 {
        "under a minute".into()
    } else if m < 60 {
        format!("{m} min")
    } else if m % 60 == 0 {
        format!("{} h", m / 60)
    } else {
        format!("{} h {} min", m / 60, m % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OverView;
    use tubcal_core::AppWindow;
    use slint::platform::{PointerEventButton, WindowEvent};
    use std::cell::Cell;

    /// The player's shapes alone: no mpv, no timers.
    struct Shapes;
    impl crate::shell::Module for Shapes {
        fn info(&self) -> &'static crate::shell::Info {
            &crate::INFO
        }
        fn init(&self) {
            crate::open_host();
        }
        fn over(&self) -> Option<slint::ComponentFactory> {
            Some(crate::view!(OverView))
        }
    }

    fn theatre() -> &'static AppWindow {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, WindowAdapter};

        struct Headless;
        impl Platform for Headless {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
            }
        }
        slint::platform::set_platform(Box::new(Headless)).unwrap();
        let app = crate::devtools::stage(Box::new(Shapes));
        app.global::<crate::AppState>().set_ready(true);
        let player = app.global::<Player>();
        player.set_kind("youtube".into());
        player.set_expanded(true);
        player.set_active(true);
        app.show().unwrap();
        app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
        app
    }

    fn click(app: &AppWindow, position: slint::LogicalPosition) {
        slint::platform::update_timers_and_animations();
        let window = app.window();
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    #[test]
    fn youtube_start_reopens_then_refreshes_once_at_the_requested_time() {
        let initial = YoutubeStart { position: 83.5, attempt: Attempt::Initial };
        let reopen = initial.next().unwrap();
        let refresh = reopen.next().unwrap();
        assert_eq!(reopen.attempt, Attempt::Reopen);
        assert_eq!(refresh.attempt, Attempt::Refresh);
        assert_eq!(reopen.position, initial.position);
        assert_eq!(refresh.position, initial.position);
        let alternative = refresh.next().unwrap();
        assert_eq!(alternative.attempt, Attempt::Alternative);
        assert_eq!(alternative.query(), "?fallback=1");
        assert_eq!(alternative.position, initial.position);
        let last = alternative.next().unwrap();
        assert_eq!(last.attempt, Attempt::LastBackup);
        assert_eq!(last.query(), "?fallback=piped");
        assert_eq!(last.position, initial.position);
        assert!(last.next().is_none());
    }

    #[test]
    fn late_mpv_events_and_retries_cannot_interrupt_a_new_load() {
        let start = YoutubeStart { position: 42.0, attempt: Attempt::Reopen };
        let (old, current) = S.with(|s| {
            let mut s = s.borrow_mut();
            let old = s.next_token();
            let current = s.next_token();
            s.entry = Some(11);
            s.end_file(EndReason::Redirect(Some(12)));
            s.youtube_start = Some(start);
            (old, current)
        });
        on_event(11, Event::FileLoaded);
        on_event(11, Event::PlaybackRestart);
        on_event(11, Event::EndFile { entry: 11, reason: EndReason::Error, error: "loading failed".into() });
        assert!(!S.with(|s| s.borrow().loaded));
        assert_eq!(S.with(|s| s.borrow().entry), Some(12));
        assert_eq!(retry_position(), 42.0);
        assert!(!awaiting_youtube(old, Some(start)));
        assert!(awaiting_youtube(current, Some(start)));
        // A quality change or the first frame cancels a scheduled reopen.
        S.with(|s| s.borrow_mut().youtube_start = None);
        assert!(!awaiting_youtube(current, Some(start)));
    }

    #[test]
    fn theatre_blocks_navigation_behind_the_video() {
        let app = theatre();
        let navigated = Rc::new(Cell::new(false));
        let flag = navigated.clone();
        app.global::<crate::Nav>().on_go(move |_| flag.set(true));
        // On Settings at the sidebar's foot (the rooms above it are laid out by the
        // host, which isn't here), just left of the theatre's 24 px inset.
        let sidebar = slint::LogicalPosition::new(20.0, 838.0);
        click(app, sidebar);
        assert!(!navigated.get());
        app.global::<Player>().set_active(false);
        click(app, sidebar);
        assert!(navigated.get());
    }

    #[test]
    fn picture_scrolls_with_description_and_returns_for_the_next_video() {
        let app = theatre();
        let player = app.global::<Player>();
        player.set_has_frame(true);
        let text = "A paragraph in the description.\n\n".repeat(60);
        player.set_description(ModelRc::new(VecModel::from(rich::paragraphs(&text))));
        let toggled = Rc::new(Cell::new(false));
        let flag = toggled.clone();
        player.on_toggle_pause(move || flag.set(true));
        let position = slint::LogicalPosition::new(400.0, 230.0);
        click(app, position);
        assert!(toggled.replace(false));
        app.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -900.0 });
        click(app, position);
        assert!(!toggled.get(), "the description should now cover this spot");
        player.set_item_id("yt:next".into());
        click(app, position);
        assert!(toggled.get());
    }

    fn episode(show: i64, n: i64) -> Value {
        json!({"platform": "anime", "extra": {"anilist_id": show, "episode": n}})
    }

    #[test]
    fn switching_to_youtube_drops_the_automatic_episode_and_restores_the_playlist() {
        let mut queues = Queues::default();
        let video = json!({"id": "yt:one"});
        let later = json!({"id": "yt:two"});
        queues.for_kind(kind_of(&video)).push(later.clone());
        queues.start(&episode(1, 3));
        assert!(queues.for_kind(Kind::Anime).is_empty());
        queues.episodes.push(episode(1, 4));
        queues.start(&video);
        assert!(queues.episodes.is_empty());
        assert_eq!(queues.for_kind(kind_of(&video)), std::slice::from_ref(&later));
        assert_eq!(queues.for_kind(Kind::Live).pop(), Some(later));
        assert!(queues.for_kind(Kind::Youtube).is_empty());
    }

    #[test]
    fn automatic_episode_only_survives_a_restart_of_its_predecessor() {
        let mut queues = Queues::default();
        queues.episodes.push(episode(1, 4));
        queues.start(&episode(1, 3));
        assert_eq!(queues.episodes, [episode(1, 4)]);
        queues.start(&episode(1, 8));
        assert!(queues.episodes.is_empty());
        queues.episodes.push(episode(1, 9));
        queues.start(&episode(2, 8));
        assert!(queues.episodes.is_empty());
    }
}

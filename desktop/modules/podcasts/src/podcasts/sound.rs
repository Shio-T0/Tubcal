//! What plays the podcasts: an mpv of its own, for sound alone, started with
//! the first episode. It keeps your place in the database, skips silences and
//! evens out voices when the show asks for it, and goes on to what's up next.
//!
//! One sound at a time: a podcast that starts closes the video, and a video
//! that starts pauses the podcast, whose strip comes back once it's over.

use super::{lists, page, prefs, ss};
use crate::api::api;
use crate::player;
use crate::shell::{self, Control};
use tubcal_mpv::{EndReason, Event, Mpv, Prop, PropFormat};
use crate::{Player, Sound, fmt, images, local, pool, toast, ui};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use crate::backend::{Choice, Episode, Show};

/// Quieter than this for this long is a silence. The dB are low enough for a
/// softly spoken show, and pauses for breath are shorter than the seconds.
const HUSH: &str = "@hush:lavfi=[silencedetect=noise=-38dB:d=0.35]";
/// All that filter says, as JSON. Never one key of it (`…/by-key/…`): mpv before
/// 0.39, the Mac's among them, ends the program when it's asked for that.
const HUSH_SAYS: &str = "af-metadata/hush";
/// Brings quiet voices up to loud ones: a gap of 20 LU is under 2 LU after it,
/// and it looks no further ahead than half a wave, so nothing is delayed.
const EVEN: &str = "@even:lavfi=[speechnorm=e=12:c=2:r=0.0002:f=0.0002]";
const FADE: f64 = 12.0;
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// What mpv says, kept by its thread for the interface to read.
struct Live {
    pos: f64,
    dur: f64,
    cache: f64,
    paused: bool,
    buffering: bool,
    /// What the interface asked for; the thread goes faster over silences.
    speed: f64,
    hush: Hush,
}

/// Following the silences. mpv reports the last silence's start and end as
/// they're found, a few tenths of a second before they're heard.
#[derive(Default)]
struct Hush {
    on: bool,
    /// A silence is being passed over.
    over: bool,
    /// What's saved is counted until then: mpv hears a silence before you do,
    /// so the quick part is still to come when the silence is said to be over.
    until: Option<Instant>,
    /// The last place heard, and when.
    last: Option<(f64, Instant)>,
    saved: f64,
}

impl Hush {
    /// A silence began.
    fn enter(&mut self) -> bool {
        self.on && !std::mem::replace(&mut self.over, true)
    }

    /// It ended.
    fn leave(&mut self, now: Instant) -> bool {
        let was = std::mem::take(&mut self.over);
        if was {
            self.until = Some(now + Duration::from_millis(1200));
        }
        was
    }

    /// The place moved on: count how much sooner than it would have.
    fn at(&mut self, pos: f64, now: Instant, speed: f64) {
        let last = self.last.replace((pos, now));
        if !self.over && self.until.is_none_or(|t| now > t) {
            return;
        }
        let Some((from, at)) = last else { return };
        let (heard, took) = (pos - from, (now - at).as_secs_f64());
        // a little back counts too: with each change of speed mpv works out the
        // place anew, for the sound that's still on its way
        if heard.abs() < 3.0 && took < 1.0 {
            self.saved += heard / speed.max(0.1) - took;
        }
    }

    /// Paused, or somewhere else: the next place doesn't follow from the last.
    fn lift(&mut self) {
        self.last = None;
    }
}

/// What the filter said last: where the latest silence began, and where one ended.
#[derive(Default)]
struct Said {
    start: Option<String>,
    end: Option<String>,
}

impl Said {
    /// Whether a silence began, and whether one ended, since it last spoke.
    fn news(&mut self, says: &Prop) -> (bool, bool) {
        let all: serde_json::Value = match says {
            Prop::Str(json) => serde_json::from_str(json).unwrap_or_default(),
            _ => Default::default(),
        };
        let at = |key: &str| all[key].as_str().map(String::from);
        let now = Said { start: at("lavfi.silence_start"), end: at("lavfi.silence_end") };
        let news = (now.start.is_some() && now.start != self.start, now.end != self.end);
        *self = now;
        news
    }
}

/// How fast a silence goes by at a given speed.
fn over_silence(speed: f64) -> f64 {
    (speed * 3.0).clamp(1.0, 6.0)
}

static LIVE: Mutex<Live> = Mutex::new(Live {
    pos: 0.0,
    dur: 0.0,
    cache: 0.0,
    paused: false,
    buffering: false,
    speed: 1.0,
    hush: Hush { on: false, over: false, until: None, last: None, saved: 0.0 },
});
static MPV: OnceLock<Option<Arc<Mpv>>> = OnceLock::new();

fn mpv() -> Option<&'static Arc<Mpv>> {
    MPV.get().and_then(|m| m.as_ref())
}

/// Start mpv, the first time something plays.
fn started() -> Option<&'static Arc<Mpv>> {
    if let Some(folder) = crate::modules::folder("mpv") {
        tubcal_mpv::sys::look_in(folder);
    }
    MPV.get_or_init(|| match Mpv::sound() {
        Ok(m) => {
            let m = Arc::new(m);
            for (name, f) in [
                ("time-pos", PropFormat::Double),
                ("duration", PropFormat::Double),
                ("demuxer-cache-time", PropFormat::Double),
                ("pause", PropFormat::Flag),
                ("paused-for-cache", PropFormat::Flag),
                (HUSH_SAYS, PropFormat::Str),
            ] {
                m.observe(0, name, f);
            }
            let events = m.clone();
            std::thread::Builder::new().name("tubcal-podcast".into()).spawn(move || listen(events)).expect("the podcast event thread");
            Some(m)
        }
        Err(e) => {
            eprintln!("tubcal: mpv isn't available for podcasts: {e}");
            None
        }
    })
    .as_ref()
}

fn listen(m: Arc<Mpv>) {
    let mut entry = None;
    let mut said = Said::default();
    let pace = |speed: f64| {
        let _ = m.set_f64("speed", speed);
    };
    loop {
        let Some(ev) = m.wait(-1.0) else { continue };
        match ev {
            Event::Shutdown => break,
            Event::StartFile(id) => entry = Some(id),
            Event::EndFile { entry: id, reason, error } => {
                entry = None;
                leave_silence(&pace);
                let _ = slint::invoke_from_event_loop(move || ended(id, reason, &error));
            }
            Event::FileLoaded => {
                if let Some(id) = entry {
                    let _ = slint::invoke_from_event_loop(move || loaded(id));
                }
            }
            Event::Seek => {
                leave_silence(&pace);
                LIVE.lock().unwrap().hush.lift();
            }
            Event::Property { name, value } => {
                let mut l = LIVE.lock().unwrap();
                match (name.as_str(), value) {
                    // it stays where it was when the file is let go
                    ("time-pos", Prop::Double(v)) => {
                        l.pos = v;
                        let speed = l.speed;
                        l.hush.at(v, Instant::now(), speed);
                    }
                    ("duration", v) => l.dur = if let Prop::Double(v) = v { v } else { 0.0 },
                    ("demuxer-cache-time", v) => l.cache = if let Prop::Double(v) = v { v } else { 0.0 },
                    ("pause", v) => {
                        l.paused = matches!(v, Prop::Flag(true));
                        l.hush.lift();
                    }
                    ("paused-for-cache", v) => {
                        l.buffering = matches!(v, Prop::Flag(true));
                        l.hush.lift();
                    }
                    (HUSH_SAYS, v) => {
                        let (began, over) = said.news(&v);
                        let faster = (began && l.hush.enter()).then(|| over_silence(l.speed));
                        drop(l);
                        if let Some(speed) = faster {
                            pace(speed);
                        }
                        if over {
                            leave_silence(&pace);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn leave_silence(pace: &dyn Fn(f64)) {
    let mut l = LIVE.lock().unwrap();
    let speed = l.speed;
    if l.hush.leave(Instant::now()) {
        drop(l);
        pace(speed);
    }
}

// ── what's playing ──────────────────────────────────────────────────────────

struct Playing {
    ep: Episode,
    show: Show,
}

#[derive(Clone, Copy, PartialEq)]
enum Sleep {
    Off,
    At(Instant),
    End,
    /// The end of the chapter that begins at this second.
    Chapter(f64),
}

struct State {
    playing: Option<Playing>,
    entry: Option<i64>,
    loaded: bool,
    ended: bool,
    token: u64,
    /// Where to begin once it's open, for a file that has to be opened again.
    start: f64,
    tries: u8,
    volume: f64,
    faded: bool,
    last_save: Instant,
    paused_at: Option<Instant>,
    sleep: Sleep,
    /// Whether this mpv has the two filters; None until they've been tried.
    filters: Option<bool>,
    was_index: (i32, i32),
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State {
        playing: None,
        entry: None,
        loaded: false,
        ended: false,
        token: 0,
        start: 0.0,
        tries: 0,
        volume: 1.0,
        faded: false,
        last_save: Instant::now(),
        paused_at: None,
        sleep: Sleep::Off,
        filters: None,
        was_index: (-1, -1),
    });
    static TIMER: slint::Timer = slint::Timer::default();
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn s() -> Sound<'static> {
    ui().global::<Sound>()
}

/// The episode in the player.
pub fn current() -> Option<i64> {
    with(|st| st.playing.as_ref().map(|p| p.ep.id))
}

/// Where it is now, in seconds.
pub fn position() -> f64 {
    with(|st| if st.loaded { LIVE.lock().unwrap().pos } else { st.start })
}

fn duration() -> f64 {
    let real = if with(|st| st.loaded) { LIVE.lock().unwrap().dur } else { 0.0 };
    if real > 0.0 { real } else { with(|st| st.playing.as_ref().map(|p| p.ep.duration).unwrap_or(0.0)) }
}

/// The filters aren't in every build of libmpv (the Mac's has neither).
pub fn can_clean() -> bool {
    with(|st| st.filters != Some(false))
}

/// How a show plays: its own way, else as usual.
pub fn ways(show: &Show) -> (f64, bool, bool) {
    let p = prefs();
    (show.speed.unwrap_or(p.speed), show.trim_silence.unwrap_or(p.trim), show.even_voice.unwrap_or(p.even))
}

/// Where to start an episode: a little before where you stopped, more so when
/// that was long ago.
fn resume(ep: &Episode, skip_start: f64) -> f64 {
    if ep.heard || ep.position < 5.0 || (ep.duration > 0.0 && ep.position > ep.duration - 5.0) {
        return skip_start;
    }
    let back = match fmt::now() - ep.played_at {
        ..3600 => 3.0,
        3600..86400 => 8.0,
        _ => 15.0,
    };
    (ep.position - back).max(0.0)
}

/// Play an episode, from where you stopped or from `at`.
pub fn play(id: i64, at: Option<f64>) {
    if current() == Some(id) && !s().get_ended() && s().get_error().is_empty() {
        if let Some(t) = at {
            seek_to(t);
        }
        set_paused(false);
        return;
    }
    save_place();
    let token = with(|st| {
        st.token += 1;
        st.token
    });
    pool::interactive(
        move || {
            let ep = api().episode(id)?;
            let show = api().podcast(ep.podcast_id)?;
            Ok::<_, String>((ep, show))
        },
        move |got| match got {
            _ if with(|st| st.token) != token => {}
            Ok((ep, show)) => begin(ep, show, at),
            Err(e) => toast::bad(&e),
        },
    );
}

fn begin(ep: Episode, show: Show, at: Option<f64>) {
    let Some(m) = started() else {
        toast::bad("Podcasts can't play: libmpv isn't available on this computer.");
        return;
    };
    if ui().global::<Player>().get_active() {
        player::close();
    }
    crate::shell::sounds("podcasts");
    let _ = m.command(&["stop"]);
    let start = at.unwrap_or_else(|| resume(&ep, show.skip_start));
    let (speed, trim, even) = ways(&show);
    let id = ep.id;
    if ep.queued {
        lists::left_queue(id);
    }
    let sound = s();
    sound.set_episode(lists::row(&ep));
    sound.set_active(true);
    sound.set_ended(false);
    sound.set_error(ss(""));
    sound.set_loading(true);
    sound.set_paused(false);
    sound.set_buffering(false);
    sound.set_trimmed(ss(""));
    sound.set_position(start as f32);
    sound.set_duration(ep.duration as f32);
    sound.set_buffered(0.0);
    watch_picture(&ep);
    with(|st| {
        st.playing = Some(Playing { ep, show });
        st.loaded = false;
        st.ended = false;
        st.start = start;
        st.tries = 0;
        st.paused_at = None;
        st.was_index = (-2, -2);
        if let Sleep::Chapter(_) = st.sleep {
            st.sleep = Sleep::Off;
        }
    });
    {
        let mut l = LIVE.lock().unwrap();
        l.pos = start;
        l.hush = Hush::default();
    }
    set_ways(speed, trim, even);
    show_sleep();
    show_place();
    open_audio();
    page::now_playing(Some(id));
    lists::now_playing(Some(id));
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_millis(250), tick));
    super::sea::show_if_open();
}

/// Ask where the sound is and hand it to mpv.
fn open_audio() {
    let Some((id, token)) = with(|st| st.playing.as_ref().map(|p| (p.ep.id, st.token))) else { return };
    pool::interactive(
        move || api().episode_audio(id),
        move |got| {
            if with(|st| st.token) != token || current() != Some(id) {
                return;
            }
            let Some(m) = mpv() else { return };
            match got {
                Ok(url) => {
                    let (start, volume, title) =
                        with(|st| (st.start, st.volume, st.playing.as_ref().map(|p| format!("{} – {}", p.ep.title, p.ep.show)).unwrap_or_default()));
                    let _ = m.set_str("force-media-title", &title);
                    let _ = m.set_str("start", &if start > 0.5 { format!("{start:.2}") } else { "none".into() });
                    let _ = m.set_f64("volume", volume * 100.0);
                    let _ = m.set_flag("pause", s().get_paused());
                    match m.load(&url) {
                        Ok(entry) => with(|st| st.entry = Some(entry)),
                        Err(e) => fail(&format!("mpv wouldn't open it ({e}).")),
                    }
                }
                Err(e) => fail(&e),
            }
        },
    );
}

fn loaded(entry: i64) {
    if with(|st| st.entry != Some(entry)) {
        return;
    }
    with(|st| {
        st.loaded = true;
        st.last_save = Instant::now();
    });
    s().set_loading(false);
    if with(|st| st.filters.is_none()) {
        // now that there's sound to try them on
        set_filters();
    }
    tick();
}

/// The sound came to an end, or broke off.
fn ended(entry: i64, reason: EndReason, error: &str) {
    if with(|st| st.entry != Some(entry)) {
        return;
    }
    let (pos, dur) = (position(), duration());
    match reason {
        EndReason::Error => again_or(pos, || explain(error.to_string())),
        EndReason::Eof => {
            // a file that's over well before its length was cut off on the way
            if dur > 0.0 && pos < dur - 20.0 && pos > 0.0 {
                again_or(pos, finished);
            } else {
                finished();
            }
        }
        _ => {}
    }
}

/// Open it once more where it was; if it has just been tried, `or`.
fn again_or(pos: f64, or: impl FnOnce()) {
    let retry = with(|st| {
        // a place further on than last time is a new break, not the same one
        if st.tries > 0 && pos > st.start + 30.0 {
            st.tries = 0;
        }
        st.tries += 1;
        st.loaded = false;
        st.entry = None;
        st.start = pos;
        st.tries <= 1
    });
    if retry {
        s().set_loading(true);
        open_audio();
    } else {
        or();
    }
}

/// Say why it doesn't play.
fn explain(error: String) {
    let Some(id) = current() else { return };
    let token = with(|st| st.token);
    pool::interactive(
        move || api().episode_trouble(id),
        move |why| {
            if with(|st| st.token) == token {
                fail(&if why.is_empty() { format!("It couldn't be played ({error}).") } else { why });
            }
        },
    );
}

fn fail(why: &str) {
    let sound = s();
    sound.set_loading(false);
    sound.set_buffering(false);
    sound.set_paused(true);
    sound.set_error(ss(why));
    with(|st| {
        st.loaded = false;
        st.entry = None;
    });
    lists::now_playing(current());
}

pub fn retry() {
    with(|st| st.tries = 0);
    let sound = s();
    sound.set_error(ss(""));
    sound.set_loading(true);
    sound.set_paused(false);
    open_audio();
}

/// It has been heard to the end.
fn finished() {
    let Some((ep, show)) = with(|st| st.playing.as_ref().map(|p| (p.ep.clone(), p.show.clone()))) else { return };
    let dur = duration();
    with(|st| {
        st.loaded = false;
        st.entry = None;
        st.ended = true;
        st.start = show.skip_start;
        st.token += 1;
    });
    post(Post::Finished(ep.id));
    let sound = s();
    sound.set_position(dur as f32);
    sound.set_loading(false);
    lists::finished(&ep);
    let sleeps = with(|st| matches!(st.sleep, Sleep::End | Sleep::Chapter(_)));
    let after = prefs().after;
    if sleeps || after == "stop" {
        if sleeps {
            set_sleep_to(Sleep::Off);
        }
        rest();
        return;
    }
    let token = with(|st| st.token);
    pool::interactive(
        move || {
            let queue = api().podcast_queue().unwrap_or_default();
            match queue.iter().find(|e| e.id != ep.id) {
                Some(e) => Some(e.id),
                None if after == "show" => api().episode_after(ep.id).ok().flatten(),
                None => None,
            }
        },
        move |next| {
            if with(|st| st.token) != token {
                return;
            }
            match next {
                Some(id) => play(id, None),
                None => rest(),
            }
        },
    );
}

/// Nothing follows: it stays, ready to be heard again.
fn rest() {
    let sound = s();
    sound.set_ended(true);
    sound.set_paused(true);
    TIMER.with(|t| t.stop());
    show_place();
    lists::now_playing(current());
}

// ── what you do to it ───────────────────────────────────────────────────────

pub fn toggle() {
    let sound = s();
    if !sound.get_active() {
        return;
    }
    if !sound.get_error().is_empty() {
        retry();
    } else if sound.get_ended() {
        if let Some(id) = current() {
            play(id, Some(with(|st| st.start)));
        }
    } else {
        set_paused(!sound.get_paused());
    }
}

pub fn set_paused(on: bool) {
    let sound = s();
    if !sound.get_active() || sound.get_ended() || sound.get_paused() == on {
        return;
    }
    let Some(m) = mpv() else { return };
    if !on {
        if ui().global::<Player>().get_active() {
            player::close();
        }
        crate::shell::sounds("podcasts");
        // after a while away, a few seconds again to find the thread
        let away = with(|st| st.paused_at.take()).map(|t| t.elapsed().as_secs()).unwrap_or(0);
        let back = match away {
            ..60 => 0.0,
            60..900 => 3.0,
            _ => 8.0,
        };
        if back > 0.0 && with(|st| st.loaded) {
            seek_to((position() - back).max(0.0));
        }
        restore_volume();
    } else {
        with(|st| st.paused_at = Some(Instant::now()));
    }
    let _ = m.set_flag("pause", on);
    sound.set_paused(on);
    if on {
        save_place();
        lists::place_moved();
    }
    lists::now_playing(current());
    show_place();
    super::sea::show_if_open();
}

/// A video or a voice message starts: the podcast gives way.
pub fn video_started() {
    set_paused(true);
}

pub fn seek_to(t: f64) {
    if !s().get_active() {
        return;
    }
    let dur = duration();
    let t = if dur > 0.0 { t.clamp(0.0, (dur - 1.0).max(0.0)) } else { t.max(0.0) };
    if s().get_ended() {
        if let Some(id) = current() {
            play(id, Some(t));
        }
        return;
    }
    if with(|st| st.loaded) {
        LIVE.lock().unwrap().pos = t;
        if let Some(m) = mpv() {
            let _ = m.command(&["seek", &format!("{t:.2}"), "absolute+exact"]);
        }
    } else {
        // not open yet: it begins there instead
        with(|st| st.start = t);
    }
    with(|st| {
        st.last_save = Instant::now() - SAVE_EVERY;
        // seeking out of the chapter it was to stop after
        if let Sleep::Chapter(_) = st.sleep {
            st.sleep = Sleep::Off;
        }
    });
    show_sleep();
    show_place();
}

pub fn seek_by(d: f64) {
    seek_to(position() + d);
}

pub fn step_chapter(dir: i32) {
    let Some(id) = current() else { return };
    let pos = position();
    let chapters = page::chapters_of(id);
    let to = if dir > 0 {
        chapters.iter().map(|c| c.start).find(|t| *t > pos + 0.5)
    } else {
        // the start of this one first, then the one before
        chapters.iter().map(|c| c.start).rfind(|t| *t < pos - 4.0)
    };
    match to {
        Some(t) => seek_to(t),
        None if dir < 0 => seek_to(0.0),
        None => {}
    }
}

/// The speed, silences and voices, as they should be from now on.
fn set_ways(speed: f64, trim: bool, even: bool) {
    let sound = s();
    sound.set_speed(speed as f32);
    sound.set_speed_text(ss(super::speed_text(speed)));
    sound.set_trim(trim);
    sound.set_even(even);
    let Some(m) = mpv() else { return };
    let now = {
        let mut l = LIVE.lock().unwrap();
        l.speed = speed;
        if !trim {
            l.hush.over = false;
        }
        l.hush.on = trim;
        if l.hush.over { over_silence(speed) } else { speed }
    };
    let _ = m.set_f64("speed", now);
    set_filters();
}

fn set_filters() {
    let Some(m) = mpv() else { return };
    let (known, open) = with(|st| (st.filters, st.loaded));
    // an mpv without them would go silent: try them only on something playing,
    // where it says no and carries on
    if known == Some(false) || (known.is_none() && !open) {
        return;
    }
    let sound = s();
    let want: Vec<&str> = [(sound.get_trim(), HUSH), (sound.get_even(), EVEN)].into_iter().filter(|x| x.0).map(|x| x.1).collect();
    let want = want.join(",");
    if open {
        let done = m.command(&["af", "set", &want]).is_ok();
        if !want.is_empty() {
            with(|st| st.filters = Some(done));
            if !done {
                let _ = m.command(&["af", "set", ""]);
                toast::bad("This copy of libmpv can't skip silences or even out voices.");
                sound.set_trim(false);
                sound.set_even(false);
                super::settings_changed();
            }
        }
    } else {
        let _ = m.set_str("af", &want);
    }
}

/// Change how the show in the player plays, and remember it for the show.
pub fn choose(choice: Choice) {
    let Some(show) = with(|st| {
        st.playing.as_mut().map(|p| {
            super::apply(&mut p.show, &choice);
            p.show.clone()
        })
    }) else {
        return;
    };
    let (speed, trim, even) = ways(&show);
    set_ways(speed, trim, even);
    let id = show.id;
    pool::bg(
        move || api().podcast_choose(id, &choice),
        move |r| {
            if let Err(e) = r {
                toast::bad(&e);
            }
            page::show_changed(id);
        },
    );
}

/// A show's choices changed on its page, or the usual ones in Settings.
pub fn ways_changed(show: Option<&Show>) {
    let Some(show) = with(|st| {
        st.playing.as_mut().and_then(|p| {
            if let Some(s) = show {
                if s.id != p.show.id {
                    return None;
                }
                p.show = s.clone();
            }
            Some(p.show.clone())
        })
    }) else {
        return;
    };
    let (speed, trim, even) = ways(&show);
    set_ways(speed, trim, even);
}

pub fn set_volume(v: f64) {
    let v = v.clamp(0.0, 1.0);
    with(|st| {
        st.volume = v;
        st.faded = false;
    });
    s().set_volume(v as f32);
    if let Some(m) = mpv() {
        let _ = m.set_f64("volume", v * 100.0);
    }
    super::set_pref("volume", serde_json::json!(v));
}

fn restore_volume() {
    let (faded, v) = with(|st| (std::mem::take(&mut st.faded), st.volume));
    if faded && let Some(m) = mpv() {
        let _ = m.set_f64("volume", v * 100.0);
    }
}

/// The next in the queue, or the next of the show.
pub fn next() {
    let Some(id) = current() else { return };
    pool::interactive(
        move || {
            let queue = api().podcast_queue().unwrap_or_default();
            queue.iter().map(|e| e.id).find(|e| *e != id).or_else(|| api().episode_after(id).ok().flatten())
        },
        |next| match next {
            Some(id) => play(id, None),
            None => toast::say("Nothing is up next."),
        },
    );
}

pub fn playing() -> Option<shell::Playing> {
    let sound = s();
    let ep = with(|st| st.playing.as_ref().map(|p| (p.ep.title.clone(), p.ep.show.clone())))?;
    sound.get_active().then(|| shell::Playing { title: ep.0, from: ep.1, at: position(), long: duration(), paused: sound.get_paused() || sound.get_ended() })
}

/// Asked for in words rather than with a key.
pub fn control(what: &Control) -> Option<Result<String, String>> {
    if !s().get_active() {
        return None;
    }
    let at = |t: f64| fmt::length(t.max(0.5));
    let long = duration();
    let seek = |t: f64| {
        if long > 0.0 && t >= long {
            return Err(format!("It's only {} long.", at(long)));
        }
        seek_to(t.max(0.0));
        Ok(format!("It's at {} now.", at(t)))
    };
    Some(Ok(match *what {
        Control::Pause => {
            set_paused(true);
            "It's paused.".into()
        }
        Control::Go => {
            if s().get_ended() { toggle() } else { set_paused(false) }
            "It plays on.".into()
        }
        Control::Close => {
            close();
            "The podcast is closed.".into()
        }
        Control::Next => {
            next();
            "Looking for the next episode. It starts automatically if there is one.".into()
        }
        Control::Again => {
            shell::sounds("podcasts");
            seek_to(0.0);
            set_paused(false);
            "Playing from the beginning.".into()
        }
        Control::To(t) => return Some(seek(t)),
        Control::By(d) => return Some(seek(position() + d)),
        Control::Volume(v) => {
            set_volume(v);
            format!("The volume is at {:.0}%.", v.clamp(0.0, 1.0) * 100.0)
        }
        Control::Louder(d) => {
            set_volume(with(|st| st.volume) + d);
            format!("The volume is at {:.0}%.", with(|st| st.volume) * 100.0)
        }
        Control::Mute(on) => {
            if let Some(m) = mpv() {
                let _ = m.set_flag("mute", on);
            }
            if on { "It's muted." } else { "Its sound is on." }.into()
        }
        Control::Speed(_) | Control::Small | Control::Large | Control::Full(_) => return Some(Err("That can't be done to a podcast from here.".into())),
    }))
}

pub fn close() {
    save_place();
    with(|st| {
        st.token += 1;
        st.playing = None;
        st.entry = None;
        st.loaded = false;
        st.sleep = Sleep::Off;
    });
    if let Some(m) = mpv() {
        let _ = m.command(&["stop"]);
    }
    restore_volume();
    TIMER.with(|t| t.stop());
    let sound = s();
    sound.set_active(false);
    sound.set_ended(false);
    sound.set_loading(false);
    sound.set_error(ss(""));
    sound.set_sleep(ss(""));
    sound.set_sleep_key(ss("off"));
    sound.set_episode(Default::default());
    page::now_playing(None);
    lists::now_playing(None);
    lists::place_moved();
}

// ── while it plays ──────────────────────────────────────────────────────────

fn tick() {
    let sound = s();
    if !sound.get_active() || sound.get_ended() {
        return;
    }
    let (buffering, cache, saved) = {
        let l = LIVE.lock().unwrap();
        (l.buffering, l.cache, l.hush.saved)
    };
    let (loaded, paused) = (with(|st| st.loaded), sound.get_paused());
    sound.set_buffering(loaded && buffering);
    if !loaded {
        return;
    }
    sound.set_buffered(cache as f32);
    show_place();
    if saved >= 5.0 {
        let text = format!("{} saved so far", super::minutes(saved));
        if sound.get_trimmed() != text.as_str() {
            sound.set_trimmed(ss(text));
        }
    }
    if paused {
        return;
    }
    let (pos, dur) = (position(), duration());
    let skip_end = with(|st| st.playing.as_ref().map(|p| p.show.skip_end).unwrap_or(0.0));
    if skip_end > 0.0 && dur > skip_end * 2.0 && pos >= dur - skip_end {
        if let Some(m) = mpv() {
            with(|st| st.entry = None);
            let _ = m.command(&["stop"]);
        }
        finished();
        return;
    }
    if with(|st| st.last_save.elapsed() >= SAVE_EVERY) {
        save_place();
    }
    sleep_tick(pos);
}

/// The place, in every way it's shown.
fn show_place() {
    let sound = s();
    let ended = sound.get_ended();
    let (dur, speed) = (duration(), sound.get_speed().max(0.1) as f64);
    let pos = if ended { dur } else { position() };
    sound.set_position(pos as f32);
    sound.set_duration(dur as f32);
    let time = super::clock(pos);
    if sound.get_time() != time.as_str() {
        sound.set_time(ss(time));
        let left = ((dur - pos) / speed).max(0.0);
        sound.set_time_left(ss(if ended {
            "Finished".into()
        } else if dur > 0.0 {
            fmt::left(left)
        } else {
            String::new()
        }));
        sound.set_ends(ss(if ended || dur <= 0.0 { String::new() } else { format!("Ends at {}", fmt::clock_at(fmt::now() + left as i64)) }));
    }
    let Some(id) = current() else { return };
    let now = page::where_in(id, pos);
    if with(|st| std::mem::replace(&mut st.was_index, now)) != now {
        sound.set_chapter_index(now.0);
        sound.set_chapter(ss(page::chapters_of(id).get(now.0.max(0) as usize).filter(|_| now.0 >= 0).map(|c| c.title.clone()).unwrap_or_default()));
        sound.set_line_index(now.1);
    }
}

/// Chapters or a transcript arrived for the episode playing.
pub fn words_arrived(id: i64) {
    if current() == Some(id) {
        with(|st| st.was_index = (-2, -2));
        show_place();
    }
}

// ── your place, in the database ─────────────────────────────────────────────

enum Post {
    Place(i64, f64, f64),
    Finished(i64),
}

/// One thread writes them, so an episode finished is never put back at the
/// place saved a moment before.
fn post(p: Post) {
    static OUT: OnceLock<mpsc::Sender<Post>> = OnceLock::new();
    let out = OUT.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("tubcal-podcast-place".into())
            .spawn(move || {
                for p in rx {
                    write(&p);
                }
            })
            .expect("the place thread");
        tx
    });
    let _ = out.send(p);
}

fn write(p: &Post) {
    let r = match p {
        Post::Place(id, pos, dur) => api().episode_progress(*id, *pos, *dur),
        Post::Finished(id) => api().episode_finished(*id),
    };
    if let Err(e) = r {
        eprintln!("tubcal: the place in an episode wasn't saved: {e}");
    }
}

fn place() -> Option<Post> {
    let id = current()?;
    let (ok, dur) = (with(|st| st.loaded && !st.ended), LIVE.lock().unwrap().dur);
    ok.then(|| Post::Place(id, position(), dur))
}

fn save_place() {
    if let Some(p) = place() {
        with(|st| st.last_save = Instant::now());
        if let Post::Place(id, pos, dur) = p {
            lists::moved(id, pos, dur);
        }
        if !local::private() {
            post(p);
        }
    }
}

/// The app is closing: the last place is written before it's gone.
pub fn shutdown() {
    if let Some(p) = place().filter(|_| !local::private()) {
        write(&p);
    }
    if let Some(m) = mpv() {
        let _ = m.command(&["stop"]);
    }
}

// ── the sleep timer ─────────────────────────────────────────────────────────

pub fn set_sleep(k: &str) {
    if !s().get_active() {
        return;
    }
    let to = match k {
        "end" => Sleep::End,
        "chapter" => {
            let index = s().get_chapter_index();
            let start = current().and_then(|id| page::chapters_of(id).get(index.max(0) as usize).map(|c| c.start));
            match start.filter(|_| index >= 0) {
                Some(t) => Sleep::Chapter(t),
                None => Sleep::End,
            }
        }
        m => match m.parse::<u64>() {
            Ok(min) => Sleep::At(Instant::now() + Duration::from_secs(min * 60)),
            Err(_) => Sleep::Off,
        },
    };
    set_sleep_to(to);
    s().set_sleep_key(ss(if to == Sleep::Off { "off" } else { k }));
}

fn set_sleep_to(to: Sleep) {
    restore_volume();
    with(|st| st.sleep = to);
    show_sleep();
}

fn show_sleep() {
    let sound = s();
    let text = match with(|st| st.sleep) {
        Sleep::Off => {
            sound.set_sleep_key(ss("off"));
            String::new()
        }
        Sleep::End => "Stops when this ends".into(),
        Sleep::Chapter(_) => "Stops after this chapter".into(),
        Sleep::At(t) => {
            let left = t.saturating_duration_since(Instant::now()).as_secs_f64();
            if left < 60.0 { "Stops in under a minute".into() } else { format!("Stops in {} min", (left / 60.0).ceil() as i64) }
        }
    };
    if sound.get_sleep() != text.as_str() {
        sound.set_sleep(ss(text));
    }
}

fn sleep_tick(pos: f64) {
    let left = match with(|st| st.sleep) {
        Sleep::Off | Sleep::End => return,
        Sleep::At(t) => {
            show_sleep();
            t.saturating_duration_since(Instant::now()).as_secs_f64()
        }
        Sleep::Chapter(from) => {
            let Some(id) = current() else { return };
            let next = page::chapters_of(id).iter().map(|c| c.start).find(|t| *t > from + 0.5);
            // the last chapter ends with the episode
            let Some(next) = next else { return set_sleep_to(Sleep::End) };
            (next - pos) / s().get_speed().max(0.1) as f64
        }
    };
    if left <= 0.1 {
        set_paused(true);
        set_sleep_to(Sleep::Off);
        return;
    }
    // it fades out over the last twelve seconds
    if left < FADE {
        let v = with(|st| {
            st.faded = true;
            st.volume
        });
        if let Some(m) = mpv() {
            let _ = m.set_f64("volume", v * 100.0 * (left / FADE).powf(0.7));
        }
    }
}

pub fn init() {
    let v = prefs().volume;
    with(|st| st.volume = v);
    let sound = s();
    sound.set_volume(v as f32);
    sound.set_sleep_key(ss("off"));
    sound.on_toggle(toggle);
    sound.on_seek(|t| seek_to(t as f64));
    sound.on_seek_by(|d| seek_by(d as f64));
    sound.on_step_chapter(step_chapter);
    sound.on_set_speed(|v| choose(Choice::Speed(Some(super::speed_step(v as f64)))));
    sound.on_set_trim(|on| choose(Choice::TrimSilence(Some(on))));
    sound.on_set_even(|on| choose(Choice::EvenVoice(Some(on))));
    sound.on_set_volume(|v| set_volume(v as f64));
    sound.on_set_sleep(|k| set_sleep(&k));
    sound.on_next(next);
    sound.on_close(close);
    sound.on_retry(retry);
    sound.on_clock(|t| ss(super::clock(t as f64)));
    sound.on_open(|| {
        if let Some(id) = current() {
            crate::nav::go(&format!("listening:{id}"));
        }
    });
    sound.on_mark(page::mark_here);
}

/// The picture of what's playing, once it has arrived.
fn watch_picture(ep: &Episode) {
    let id = ep.id;
    images::when(&super::art(&ep.image), images::Size::Large, move |img| {
        if current() == Some(id) {
            let sound = s();
            let mut row = sound.get_episode();
            row.picture = img;
            sound.set_episode(row);
        }
    });
}

#[cfg(debug_assertions)]
pub fn probe() -> String {
    let l = LIVE.lock().unwrap();
    let m = mpv();
    let get = |n: &str| m.and_then(|m| m.get_str(n)).unwrap_or_default();
    format!(
        "podcast pos={:.1} dur={:.1} paused={} buffering={} cache={:.1} want={} speed={} af={} saved={:.1} volume={} codec={}",
        l.pos,
        l.dur,
        l.paused,
        l.buffering,
        l.cache,
        l.speed,
        get("speed"),
        get("af"),
        l.hush.saved,
        get("volume"),
        get("audio-codec-name"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silence_counts_what_it_saved() {
        let mut h = Hush { on: true, ..Default::default() };
        let t = Instant::now();
        let after = |ms| t + Duration::from_millis(ms);
        h.at(10.0, t, 1.0);
        h.at(10.5, after(500), 1.0);
        assert!(h.enter());
        assert!(!h.enter(), "already in it");
        // sound that was on its way goes by as it was, then 3 s in one
        h.at(10.8, after(800), 1.0);
        assert!(h.leave(after(900)));
        assert!(!h.leave(after(900)), "not in one");
        h.at(12.3, after(1300), 1.0);
        h.at(13.8, after(1800), 1.0);
        assert!((h.saved - 2.0).abs() < 0.01, "{}", h.saved);
        // back and forth comes to nothing
        h.at(13.3, after(1900), 1.0);
        h.at(14.0, after(2000), 1.0);
        assert!((h.saved - 2.0).abs() < 0.01, "{}", h.saved);
        // long after it, a hiccup isn't counted; nor is a pause, nor a jump
        h.at(20.0, after(5000), 1.0);
        h.at(20.1, after(5700), 1.0);
        assert!(h.enter());
        h.lift();
        h.at(20.2, after(6000), 1.0);
        h.at(5.0, after(6100), 1.0);
        h.at(900.0, after(6200), 1.0);
        assert!((h.saved - 2.0).abs() < 0.01, "{}", h.saved);
        // twice as fast: 4 s of it take two anyway
        h.at(902.0, after(6700), 2.0);
        assert!((h.saved - 2.5).abs() < 0.01, "{}", h.saved);
        let mut off = Hush::default();
        assert!(!off.enter() && !off.leave(t));
    }

    #[test]
    fn a_silence_is_read_from_all_the_filter_says() {
        let mut said = Said::default();
        let mut news = |json: &str| said.news(&Prop::Str(json.into()));
        assert_eq!(news("{}"), (false, false));
        assert_eq!(news(r#"{"lavfi.silence_start":"3.01"}"#), (true, false));
        assert_eq!(news(r#"{"lavfi.silence_start":"3.01","lavfi.silence_end":"6.01","lavfi.silence_duration":"3"}"#), (false, true));
        // the last one's end is still there when the next begins
        assert_eq!(news(r#"{"lavfi.silence_start":"9.01","lavfi.silence_end":"6.01","lavfi.silence_duration":"3"}"#), (true, false));
        assert_eq!(news("not JSON"), (false, true));
        // the filter is gone, or this mpv never had it
        assert_eq!(said.news(&Prop::None), (false, false));
    }

    #[test]
    fn an_episode_starts_a_little_before_where_you_stopped() {
        let at = |position: f64, ago: i64, heard| Episode { position, duration: 3000.0, played_at: fmt::now() - ago, heard, ..Default::default() };
        assert_eq!(resume(&at(600.0, 60, false), 0.0), 597.0);
        assert_eq!(resume(&at(600.0, 7200, false), 0.0), 592.0);
        assert_eq!(resume(&at(600.0, 200_000, false), 0.0), 585.0);
        assert_eq!(resume(&at(600.0, 60, true), 30.0), 30.0, "heard: from the start");
        assert_eq!(resume(&at(2.0, 60, false), 30.0), 30.0);
        assert_eq!(resume(&at(2999.0, 60, false), 0.0), 0.0);
        assert_eq!(over_silence(1.5), 4.5);
        assert_eq!(over_silence(3.0), 6.0);
    }

    /// The whole of it on a real file, without a sound card:
    /// `TUBCAL_CLIP=<a file with silences> cargo test … -- --ignored clip`
    #[test]
    #[ignore]
    fn clip() {
        let path = std::env::var("TUBCAL_CLIP").unwrap();
        let m = started().expect("mpv");
        m.set_str("ao", "null").unwrap();
        {
            let mut l = LIVE.lock().unwrap();
            l.hush.on = true;
        }
        m.load(&path).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(m.command(&["af", "set", "@no:lavfi=[nosuchfilter]"]).is_err(), "an unknown filter is refused");
        assert!(LIVE.lock().unwrap().pos < 1.0);
        m.command(&["af", "set", &format!("{HUSH},{EVEN}")]).unwrap();
        let t = Instant::now();
        let mut fast = 0;
        while t.elapsed() < Duration::from_secs(25) {
            std::thread::sleep(Duration::from_millis(50));
            fast += (m.get_f64("speed").unwrap_or(1.0) > 2.0) as i32;
        }
        let l = LIVE.lock().unwrap();
        eprintln!("after 25 s: at {:.1}, {:.1} saved, fast for {:.1} s", l.pos, l.hush.saved, fast as f64 * 0.05);
        assert!(l.hush.saved > 1.0 && (l.pos - t.elapsed().as_secs_f64() - l.hush.saved).abs() < 1.5);
    }
}

//! Your screen, or one window of it, on its way into the call. Where the system has a
//! window of its own for choosing (Wayland, and macOS from 14), that one asks and
//! Tubcal only gets what was chosen there.

use crate::frames::{self, As, Pixels};
use livekit::webrtc::desktop_capturer::{CaptureError, CaptureSource, DesktopCaptureSourceType as Kind, DesktopCapturer, DesktopCapturerOptions};
use livekit::webrtc::prelude::{I420Buffer, VideoRotation};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most that's sent.
const LARGEST: (u32, u32) = (1920, 1200);
const EACH: Duration = Duration::from_millis(33);
/// How large the small pictures are you choose from.
const SMALL: (u32, u32) = (320, 200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The system's own window asks.
    Asked,
    Screen(u64),
    Window(u64),
}

#[derive(Clone)]
pub struct Source {
    pub what: What,
    pub name: String,
    pub picture: Option<Pixels>,
}

/// WebRTC opens the X libraries when it needs them, but for two functions of libXtst it
/// expects the library to be there already, and not every desktop has it. With these it
/// finds the extension missing, and does without: all it's for is to go on taking
/// pictures while another program holds the X server.
#[cfg(target_os = "linux")]
mod xtest {
    use std::ffi::{c_int, c_void};

    #[unsafe(no_mangle)]
    extern "C" fn XTestQueryExtension(_: *mut c_void, _: *mut c_int, _: *mut c_int, _: *mut c_int, _: *mut c_int) -> c_int {
        0
    }

    #[unsafe(no_mangle)]
    extern "C" fn XTestGrabControl(_: *mut c_void, _: c_int) -> c_int {
        0
    }
}

/// The system asks which screen or window it is.
pub fn asks_itself() -> bool {
    #[cfg(target_os = "linux")]
    return std::env::var_os("WAYLAND_DISPLAY").is_some();
    #[cfg(target_os = "macos")]
    return objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion().majorVersion >= 14;
    #[cfg(windows)]
    false
}

fn options(what: What) -> DesktopCapturerOptions {
    let kind = match what {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        What::Asked => Kind::Generic,
        #[cfg(windows)]
        What::Asked => Kind::Screen,
        What::Screen(_) => Kind::Screen,
        What::Window(_) => Kind::Window,
    };
    #[allow(unused_mut)]
    let mut o = DesktopCapturerOptions::new(kind);
    #[cfg(target_os = "macos")]
    o.set_sck_system_picker(what == What::Asked);
    o
}

/// What there is to share, first by name and then with a small picture of each. On a
/// thread of its own: a picture of a window can take a moment. It ends once `tell`
/// says that nobody's looking any more.
pub fn look(tell: impl Fn(Vec<Source>) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let of = |what: fn(u64) -> What| -> Vec<(What, CaptureSource)> {
            let Some(c) = DesktopCapturer::new(options(what(0))) else { return vec![] };
            c.get_source_list().into_iter().map(|s| (what(s.id()), s)).collect()
        };
        let screens = of(What::Screen);
        let alone = screens.len() == 1;
        let name = |i: usize, w: What, s: &CaptureSource| match w {
            What::Window(_) => s.title().trim().to_string(),
            _ if alone => "The whole screen".to_string(),
            _ => format!("Screen {}", i + 1),
        };
        let screens: Vec<_> = screens.into_iter().enumerate().map(|(i, (w, s))| (name(i, w, &s), w, s)).collect();
        // one without a name is a tool tip or a tray
        let windows = of(What::Window).into_iter().map(|(w, s)| (name(0, w, &s), w, s)).filter(|(n, ..)| !n.is_empty()).take(40);
        let all: Vec<_> = screens.into_iter().chain(windows).collect();
        let mut out: Vec<Source> = all.iter().map(|(n, w, _)| Source { what: *w, name: n.clone(), picture: None }).collect();
        if !tell(out.clone()) {
            return;
        }
        for (i, (_, w, s)) in all.into_iter().enumerate() {
            out[i].picture = once(w, s);
            if !tell(out.clone()) {
                return;
            }
        }
    });
}

/// One small picture of it.
fn once(what: What, s: CaptureSource) -> Option<Pixels> {
    let mut c = DesktopCapturer::new(options(what))?;
    let got: Arc<Mutex<Option<I420Buffer>>> = Arc::default();
    let g = got.clone();
    c.start_capture(Some(s), move |r| {
        if let Ok(f) = r
            && let Some(b) = frames::from_screen(f.data(), f.stride(), f.width().max(0) as u32, f.height().max(0) as u32, SMALL)
            && let Ok(mut g) = g.lock()
        {
            *g = Some(b);
        }
    });
    for _ in 0..6 {
        c.capture_frame();
        if let Some(mut b) = got.lock().ok()?.take() {
            return Some(frames::pixels(&mut b, VideoRotation::VideoRotation0, SMALL, As::Whole));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    None
}

/// A screen that's being shared. Dropping it stops that.
pub struct Screen {
    stop: Arc<AtomicBool>,
}

impl Screen {
    /// `to` gets each picture; `over` is told when it ended by itself, and why if that
    /// isn't plain (you closed the window, or chose nothing).
    pub fn share(what: What, mut to: impl FnMut(I420Buffer) + Send + 'static, over: impl FnOnce(Option<String>) + Send + 'static) -> Screen {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        std::thread::spawn(move || {
            let why = run(what, &s, move |b| to(b));
            if !s.load(Ordering::Relaxed) {
                over(why);
            }
        });
        Screen { stop }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(what: What, stop: &Arc<AtomicBool>, mut to: impl FnMut(I420Buffer) + Send + 'static) -> Option<String> {
    const NOT: &str = "This computer doesn’t let Tubcal see the screen.";
    let Some(mut c) = DesktopCapturer::new(options(what)) else { return Some(NOT.into()) };
    let source = match what {
        What::Asked => None,
        What::Screen(id) | What::Window(id) => match c.get_source_list().into_iter().find(|s| s.id() == id) {
            Some(s) => Some(s),
            None => return Some("That window is closed.".into()),
        },
    };
    let ended = Arc::new(AtomicBool::new(false));
    let (e, s) = (ended.clone(), stop.clone());
    c.start_capture(source, move |r| match r {
        Ok(f) if !s.load(Ordering::Relaxed) => {
            if let Some(b) = frames::from_screen(f.data(), f.stride(), f.width().max(0) as u32, f.height().max(0) as u32, LARGEST) {
                to(b);
            }
        }
        Ok(_) | Err(CaptureError::Temporary) => {}
        Err(CaptureError::Permanent) => e.store(true, Ordering::Relaxed),
    });
    while !stop.load(Ordering::Relaxed) && !ended.load(Ordering::Relaxed) {
        let at = Instant::now();
        c.capture_frame();
        std::thread::sleep(EACH.saturating_sub(at.elapsed()).max(Duration::from_millis(4)));
    }
    None
}

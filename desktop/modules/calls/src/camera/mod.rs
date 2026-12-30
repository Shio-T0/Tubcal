//! The camera. Each system has its own way to one; what comes out is the same: a
//! picture at a time, for as long as it's open. It's only open while the camera is
//! on in a call, or while you're looking at yourself before one.

use livekit::webrtc::prelude::I420Buffer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

/// What's asked of it.
const SIZE: (u32, u32) = (1280, 720);
#[cfg(target_os = "linux")]
const RATE: u32 = 30;

#[cfg(not(target_os = "macos"))]
const BUSY: &str = "Another program is using the camera.";
const SILENT: &str = "The camera sends no picture.";
const GONE: &str = "The camera isn’t there any more.";

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

pub fn list() -> Vec<Device> {
    if let Some(p) = pretend() {
        return p;
    }
    system::list()
}

/// An open camera. Dropping it turns it off.
pub struct Camera {
    stop: Arc<AtomicBool>,
}

impl Camera {
    /// `to` gets each picture, on the camera's own thread; `failed` is told why it ended
    /// by itself. An empty `id` is the first one there is.
    pub fn open(id: &str, mut to: impl FnMut(I420Buffer) + Send + 'static, failed: impl FnOnce(String) + Send + 'static) -> Camera {
        let stop = Arc::new(AtomicBool::new(false));
        let (id, s) = (id.to_string(), stop.clone());
        let made = std::thread::Builder::new().name("tubcal-camera".into()).spawn(move || {
            let r = if pretend().is_some() { drawn(&s, &mut to) } else { system::run(&id, &s, &mut to) };
            if let Err(e) = r
                && !s.load(Ordering::Relaxed)
            {
                failed(e);
            }
        });
        if let Err(e) = made {
            eprintln!("tubcal: calls: no thread for the camera: {e}");
        }
        Camera { stop }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How well a size and a rate suit a call: the larger the better.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn suits(w: u32, h: u32, rate: f64) -> i64 {
    let (want, has) = (i64::from(SIZE.0) * i64::from(SIZE.1), i64::from(w) * i64::from(h));
    // up to what's asked for, more is better; beyond that it's only more work
    let size = if has <= want { has } else { want - (has - want) / 4 };
    let slow = ((24.0 - rate).max(0.0) * 60_000.0) as i64;
    size - slow
}

/// A copy that's being tried out never opens the real camera: `TUBCAL_CAMERA=drawn`
/// gives it one that's made up, and `none` is a computer without one.
fn pretend() -> Option<Vec<Device>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("TUBCAL_CAMERA").ok()?.as_str() {
        "drawn" => Some(vec![Device { id: "drawn".into(), name: "Drawn camera".into() }, Device { id: "drawn2".into(), name: "Another drawn camera".into() }]),
        "none" => Some(vec![]),
        _ => None,
    }
}

/// A slow wave, bright at the left so that it shows whether it's mirrored.
fn drawn(stop: &AtomicBool, to: &mut dyn FnMut(I420Buffer)) -> Result<(), String> {
    if pretend().is_none_or(|p| p.is_empty()) {
        return Err(GONE.into());
    }
    let start = std::time::Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let t = start.elapsed().as_secs_f32();
        let mut b = I420Buffer::new(SIZE.0, SIZE.1);
        let s = b.strides().0 as usize;
        let (y, u, v) = b.data_mut();
        for (r, line) in y.chunks_exact_mut(s).enumerate() {
            for (c, p) in line.iter_mut().enumerate() {
                let wave = ((r as f32 / 60.0 + (c as f32 / 190.0 + t).sin() * 1.4).sin() + 1.0) * 34.0;
                *p = (60.0 + wave + (1.0 - c as f32 / SIZE.0 as f32) * 90.0) as u8;
            }
        }
        u.fill(122);
        v.fill(134);
        to(b);
        std::thread::sleep(std::time::Duration::from_millis(33));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_720p_wins() {
        let best = |l: &[(u32, u32, f64)]| *l.iter().max_by_key(|(w, h, r)| suits(*w, *h, *r)).unwrap();
        assert_eq!(best(&[(640, 480, 30.0), (1280, 720, 30.0), (1920, 1080, 30.0)]), (1280, 720, 30.0));
        // ten pictures a second aren't a moving picture
        assert_eq!(best(&[(640, 480, 30.0), (1280, 720, 10.0)]), (640, 480, 30.0));
        assert_eq!(best(&[(640, 480, 30.0), (800, 600, 30.0)]), (800, 600, 30.0));
        assert_eq!(best(&[(1920, 1080, 30.0), (3840, 2160, 30.0)]), (1920, 1080, 30.0));
    }
}

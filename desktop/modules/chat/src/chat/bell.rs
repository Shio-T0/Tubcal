//! A wind chime while somebody calls: glass, struck twice and left to ring out,
//! then quiet for a while. It's made here, from a few sines.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// Seconds from one breath of wind to the next.
const EACH: f32 = 3.6;
/// When it's struck, how hard, and at what pitch.
const STRUCK: [(f32, f32, f32); 3] = [(0.0, 1.0, 1318.5), (0.34, 0.62, 1760.0), (0.52, 0.3, 1318.5)];
/// What a small glass bell sounds of: times the pitch, how loud, how long.
const PARTS: [(f32, f32, f32); 4] = [(1.0, 1.0, 0.95), (2.74, 0.34, 0.42), (5.2, 0.13, 0.2), (0.5, 0.1, 1.2)];
const LOUD: f32 = 0.16;

/// Whoever rang last: an older one stops when it sees another number.
static TURN: AtomicU32 = AtomicU32::new(0);

/// One breath of it, in mono.
fn breath(rate: u32) -> Vec<f32> {
    let rate = rate as f32;
    let mut out = vec![0.0; (EACH * rate) as usize];
    for (at, hard, pitch) in STRUCK {
        for (i, s) in out.iter_mut().enumerate().skip((at * rate) as usize) {
            let t = i as f32 / rate - at;
            // a moment to begin, so it isn't a click
            let begin = (t / 0.004).min(1.0);
            let sum: f32 = PARTS.iter().map(|(k, loud, long)| (TAU * pitch * k * t).sin() * loud * (-t / long * 3.0).exp()).sum();
            *s += sum * hard * begin * LOUD;
        }
    }
    // the last of it is gone before it begins again
    let tail = (0.3 * rate) as usize;
    let n = out.len();
    for (i, s) in out[n - tail..].iter_mut().enumerate() {
        *s *= 1.0 - i as f32 / tail as f32;
    }
    out
}

/// Rings, until `stop`.
pub fn start() {
    let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
    let _ = std::thread::Builder::new().name("tubcal-bell".into()).spawn(move || {
        if let Some(s) = open(turn) {
            // no call rings for longer than this
            for _ in 0..1300 {
                std::thread::sleep(Duration::from_millis(100));
                if TURN.load(Ordering::Relaxed) != turn {
                    break;
                }
            }
            let _ = TURN.compare_exchange(turn, turn + 1, Ordering::Relaxed, Ordering::Relaxed);
            // it rings out
            std::thread::sleep(Duration::from_millis(350));
            drop(s);
        }
    });
}

pub fn stop() {
    TURN.fetch_add(1, Ordering::Relaxed);
}

fn open(turn: u32) -> Option<cpal::Stream> {
    let d = cpal::default_host().default_output_device()?;
    let c = d.default_output_config().ok()?;
    let kind = c.sample_format();
    let c = c.config();
    fn build<T>(d: &cpal::Device, c: cpal::StreamConfig, turn: u32) -> Option<cpal::Stream>
    where
        T: cpal::SizedSample + cpal::FromSample<f32>,
    {
        let ch = usize::from(c.channels.max(1));
        let tune = breath(c.sample_rate);
        let fade = 1.0 / (0.25 * c.sample_rate as f32);
        let (mut at, mut gain) = (0usize, 1.0f32);
        d.build_output_stream::<T, _, _>(
            c,
            move |data, _| {
                let on = TURN.load(Ordering::Relaxed) == turn;
                for f in data.chunks_exact_mut(ch) {
                    if !on {
                        gain = (gain - fade).max(0.0);
                    }
                    let s = tune[at] * gain;
                    at = (at + 1) % tune.len();
                    f.fill(T::from_sample(s));
                }
            },
            |_| {},
            None,
        )
        .ok()
    }
    use cpal::SampleFormat as F;
    let s = match kind {
        F::F32 => build::<f32>(&d, c, turn),
        F::I16 => build::<i16>(&d, c, turn),
        F::I32 => build::<i32>(&d, c, turn),
        F::U16 => build::<u16>(&d, c, turn),
        F::U8 => build::<u8>(&d, c, turn),
        F::F64 => build::<f64>(&d, c, turn),
        _ => None,
    }?;
    s.play().ok()?;
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_soft_and_ends_where_it_begins() {
        for rate in [44_100, 48_000, 96_000] {
            let b = breath(rate);
            assert_eq!(b.len(), (EACH * rate as f32) as usize);
            let most = b.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(most > 0.08 && most < 0.4, "{most}");
            assert!(b[0].abs() < 1e-3 && b[b.len() - 1].abs() < 1e-3);
            // no jump that would click
            let jump = b.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            assert!(jump < 0.2, "{jump}");
        }
    }
}

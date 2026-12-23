//! A piece put down on wood: a short, dull tap, made here. The sound device is
//! only open around it, so nothing hangs in the mixer while you think.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How long the device stays open after the last tap.
const LINGER: Duration = Duration::from_millis(2500);

/// 0 is the softest, 1 a capture.
pub fn tap(strength: f32) {
    // a copy that's driven by a script stays quiet
    if tubcal_core::driven() {
        return;
    }
    static TO: OnceLock<Mutex<Sender<f32>>> = OnceLock::new();
    let to = TO.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("tubcal-tap".into()).spawn(move || board(rx));
        Mutex::new(tx)
    });
    if let Ok(to) = to.lock() {
        let _ = to.send(strength);
    }
}

type Taps = Arc<Mutex<Vec<(f32, usize)>>>;

fn board(rx: Receiver<f32>) {
    while let Ok(first) = rx.recv() {
        let taps: Taps = Arc::default();
        let Some(stream) = open(taps.clone()) else { continue };
        let mut next = Some(first);
        while let Some(s) = next {
            if let Ok(mut t) = taps.lock() {
                t.push((s, 0));
            }
            next = rx.recv_timeout(LINGER).ok();
        }
        drop(stream);
    }
}

fn open(taps: Taps) -> Option<cpal::Stream> {
    let d = cpal::default_host().default_output_device()?;
    let c = d.default_output_config().ok()?;
    let kind = c.sample_format();
    let c = c.config();
    fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(d: &cpal::Device, c: cpal::StreamConfig, taps: Taps) -> Option<cpal::Stream> {
        let ch = usize::from(c.channels.max(1));
        let rate = c.sample_rate as f32;
        d.build_output_stream::<T, _, _>(
            c,
            move |out, _| {
                let mut taps = taps.lock().ok();
                for f in out.chunks_mut(ch) {
                    let s = taps.as_mut().map(|t| t.iter_mut().map(|(k, n)| wood(*k, std::mem::replace(n, *n + 1) as f32 / rate)).sum::<f32>()).unwrap_or(0.0);
                    f.fill(T::from_sample(s.clamp(-0.9, 0.9)));
                }
                if let Some(t) = taps.as_mut() {
                    t.retain(|(_, n)| (*n as f32) < rate * 0.4);
                }
            },
            |_| {},
            None,
        )
        .ok()
    }
    use cpal::SampleFormat as F;
    let s = match kind {
        F::F32 => build::<f32>(&d, c, taps),
        F::I16 => build::<i16>(&d, c, taps),
        F::I32 => build::<i32>(&d, c, taps),
        F::U16 => build::<u16>(&d, c, taps),
        F::U8 => build::<u8>(&d, c, taps),
        F::F64 => build::<f64>(&d, c, taps),
        _ => None,
    }?;
    s.play().ok()?;
    Some(s)
}

/// The tap itself, `t` seconds in: a few of a small wooden block's own notes,
/// each dying away in its time, and the felt meeting the board.
fn wood(strength: f32, t: f32) -> f32 {
    use std::f32::consts::TAU;
    let body: f32 = [(236.0, 1.0, 34.0), (412.0, 0.62, 52.0), (871.0, 0.24, 88.0), (1490.0, 0.08, 140.0)]
        .iter()
        .map(|(hz, loud, dies)| (TAU * hz * (1.0 + 0.05 * strength) * t).sin() * loud * (-t * dies).exp())
        .sum();
    // the same noise every time: it's one board
    let grain = ((t * 9137.7).sin() * 43_758.547).fract() * (-t * 420.0).exp() * 0.10;
    let onset = (t / 0.0018).min(1.0);
    (body * 0.5 + grain) * onset * (0.10 + 0.09 * strength)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_tap_is_short_and_soft() {
        let loudest = |from: usize, to: usize| (from..to).map(|n| super::wood(1.0, n as f32 / 48_000.0).abs()).fold(0.0, f32::max);
        assert!(loudest(0, 4800) > 0.03 && loudest(0, 4800) < 0.25, "{}", loudest(0, 4800));
        assert!(loudest(19_200, 24_000) < 1e-4, "gone before the next one");
    }
}

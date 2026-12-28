//! The microphone and the loudspeaker, and keeping one out of the other: what it
//! says itself is taken out of what it hears, so you can speak over it. Both are
//! open only while a conversation needs them.

use crate::speech::RATE;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sonora::config::{EchoCanceller, HighPassFilter, NoiseSuppression};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Another rate, by a windowed sinc: speech stays clear, and nothing from above
/// folds back into it.
pub struct Resample {
    step: f64,
    half: usize,
    at: f64,
    buf: Vec<f32>,
    /// `PHASES + 1` rows of `2 * half` weights.
    table: Vec<f32>,
}

const PHASES: usize = 128;

impl Resample {
    pub fn new(from: u32, to: u32) -> Resample {
        let step = f64::from(from) / f64::from(to);
        let half = (12.0 * step.max(1.0)).ceil() as usize;
        // a little under the lower of the two limits
        let cut = 0.94 / step.max(1.0);
        let mut table = Vec::with_capacity((PHASES + 1) * 2 * half);
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let row: Vec<f64> = (0..2 * half)
                .map(|i| {
                    let x = i as f64 - (half as f64 - 1.0) - frac;
                    let s = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x * cut).sin() / (std::f64::consts::PI * x * cut) };
                    let w = 0.5 + 0.5 * (std::f64::consts::PI * (x / half as f64).clamp(-1.0, 1.0)).cos();
                    s * w * cut
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|v| (v / sum) as f32));
        }
        Resample { step, half, at: (half - 1) as f64, buf: vec![0.0; half - 1], table }
    }

    pub fn push(&mut self, pcm: &[f32], out: &mut Vec<f32>) {
        self.buf.extend_from_slice(pcm);
        let wide = 2 * self.half;
        while (self.at as usize) + self.half < self.buf.len() {
            let i = self.at as usize;
            let row = ((self.at - i as f64) * PHASES as f64).round() as usize * wide;
            let from = i + 1 - self.half;
            out.push(self.buf[from..from + wide].iter().zip(&self.table[row..row + wide]).map(|(a, b)| a * b).sum());
            self.at += self.step;
        }
        let done = (self.at as usize + 1).saturating_sub(self.half).min(self.buf.len());
        self.buf.drain(..done);
        self.at -= done as f64;
    }
}

fn config(d: &cpal::Device, input: bool) -> Result<cpal::SupportedStreamConfig, String> {
    if input { d.default_input_config() } else { d.default_output_config() }.map_err(|e| e.to_string())
}

/// The microphone, open for as long as this lives. A stream stays on the thread
/// that made it.
pub struct Mic(#[allow(dead_code)] cpal::Stream);

impl Mic {
    /// `heard` gets what comes, at `RATE`; `lost` when the microphone goes.
    pub fn open(heard: impl FnMut(Vec<f32>) + Send + 'static, lost: impl FnMut() + Send + 'static) -> Result<Mic, String> {
        let d = cpal::default_host().default_input_device().ok_or("There's no microphone on this computer.")?;
        let c = config(&d, true).map_err(|_| "The microphone can't be used.")?;
        fn build<T>(d: &cpal::Device, c: cpal::StreamConfig, mut heard: impl FnMut(Vec<f32>) + Send + 'static, mut lost: impl FnMut() + Send + 'static) -> Result<cpal::Stream, cpal::Error>
        where
            T: cpal::SizedSample,
            f32: cpal::FromSample<T>,
        {
            let ch = usize::from(c.channels.max(1));
            let mut rate = Resample::new(c.sample_rate, RATE as u32);
            let mut mono = Vec::new();
            d.build_input_stream::<T, _, _>(
                c,
                move |data, _| {
                    mono.clear();
                    mono.extend(data.chunks_exact(ch).map(|f| f.iter().map(|s| cpal::Sample::to_sample::<f32>(*s)).sum::<f32>() / ch as f32));
                    let mut out = Vec::with_capacity(mono.len());
                    rate.push(&mono, &mut out);
                    if !out.is_empty() {
                        heard(out);
                    }
                },
                move |e| {
                    // a buffer that came late is no reason to stop
                    if matches!(e.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated) {
                        lost();
                    }
                },
                None,
            )
        }
        let (kind, c) = (c.sample_format(), c.config());
        use cpal::SampleFormat as F;
        let s = match kind {
            F::F32 => build::<f32>(&d, c, heard, lost),
            F::I16 => build::<i16>(&d, c, heard, lost),
            F::I32 => build::<i32>(&d, c, heard, lost),
            F::U16 => build::<u16>(&d, c, heard, lost),
            F::U8 => build::<u8>(&d, c, heard, lost),
            F::I8 => build::<i8>(&d, c, heard, lost),
            F::F64 => build::<f64>(&d, c, heard, lost),
            _ => return Err("The microphone speaks in a way Tubcal doesn't know.".into()),
        }
        .map_err(|_| "The microphone can't be used. Another program may have it, or it isn't allowed.")?;
        s.play().map_err(|_| "The microphone can't be started.")?;
        Ok(Mic(s))
    }
}

#[derive(Default)]
struct Line {
    pcm: VecDeque<f32>,
    /// Where in the line each sentence begins, and its number.
    marks: VecDeque<(usize, u64)>,
    /// Being let go of: what's left goes quiet in a moment, then it's dropped.
    hush: bool,
    gain: f32,
    /// How many sentences were ever put in it.
    said: u64,
}

/// The loudspeaker.
pub struct Out {
    #[allow(dead_code)]
    stream: cpal::Stream,
    line: Arc<Mutex<Line>>,
    rate: u32,
}

/// What came out of the loudspeaker just now, and what began with it.
pub struct Played {
    pub pcm: Vec<f32>,
    pub began: Vec<u64>,
    /// The line is empty, and this many sentences have been in it. One put in since
    /// isn't among them.
    pub dry: Option<u64>,
}

impl Out {
    pub fn open(mut played: impl FnMut(Played) + Send + 'static) -> Result<Out, String> {
        let d = cpal::default_host().default_output_device().ok_or("There's nothing on this computer to play sound with.")?;
        let c = config(&d, false).map_err(|_| "The loudspeaker can't be used.")?;
        let rate = c.sample_rate();
        let line = Arc::new(Mutex::new(Line { gain: 1.0, ..Default::default() }));
        fn build<T>(d: &cpal::Device, c: cpal::StreamConfig, line: Arc<Mutex<Line>>, mut played: impl FnMut(Played) + Send + 'static) -> Result<cpal::Stream, cpal::Error>
        where
            T: cpal::SizedSample + cpal::FromSample<f32>,
        {
            let ch = usize::from(c.channels.max(1));
            let fade = 1.0 / (c.sample_rate as f32 * 0.07);
            let mut down = Resample::new(c.sample_rate, RATE as u32);
            let mut mono: Vec<f32> = Vec::new();
            let mut was_dry = true;
            d.build_output_stream::<T, _, _>(
                c,
                move |data, _| {
                    mono.clear();
                    let mut began = Vec::new();
                    let (dry, said) = {
                        let Ok(mut l) = line.lock() else { return };
                        for f in data.chunks_exact_mut(ch) {
                            if l.hush {
                                l.gain -= fade;
                                if l.gain <= 0.0 {
                                    l.pcm.clear();
                                    l.marks.clear();
                                    l.hush = false;
                                    l.gain = 1.0;
                                }
                            }
                            let s = l.pcm.pop_front().unwrap_or(0.0) * l.gain;
                            mono.push(s);
                            f.fill(T::from_sample(s));
                        }
                        let n = data.len() / ch;
                        for m in &mut l.marks {
                            m.0 = m.0.saturating_sub(n);
                        }
                        while l.marks.front().is_some_and(|m| m.0 == 0) {
                            began.extend(l.marks.pop_front().map(|m| m.1));
                        }
                        if l.pcm.is_empty() {
                            (l.hush, l.gain) = (false, 1.0);
                        }
                        (l.pcm.is_empty(), l.said)
                    };
                    let mut pcm = Vec::with_capacity(mono.len());
                    down.push(&mono, &mut pcm);
                    played(Played { pcm, began, dry: (dry && was_dry).then_some(said) });
                    was_dry = dry;
                },
                |_| {},
                None,
            )
        }
        let (kind, c, l) = (c.sample_format(), c.config(), line.clone());
        use cpal::SampleFormat as F;
        let stream = match kind {
            F::F32 => build::<f32>(&d, c, l, played),
            F::I16 => build::<i16>(&d, c, l, played),
            F::I32 => build::<i32>(&d, c, l, played),
            F::U16 => build::<u16>(&d, c, l, played),
            F::U8 => build::<u8>(&d, c, l, played),
            F::F64 => build::<f64>(&d, c, l, played),
            _ => {
                let _ = &mut played;
                return Err("The loudspeaker can't be used.".into());
            }
        }
        .map_err(|_| "The loudspeaker can't be used.")?;
        stream.play().map_err(|_| "The loudspeaker can't be started.")?;
        Ok(Out { stream, line, rate })
    }

    /// Puts a sentence at the end of the line. How many there have been with it.
    pub fn say(&self, id: u64, pcm: &[f32], rate: u32) -> u64 {
        let mut out = Vec::new();
        let mut r = Resample::new(rate, self.rate);
        r.push(pcm, &mut out);
        r.push(&vec![0.0; r.half + 1], &mut out);
        if let Ok(mut l) = self.line.lock() {
            if l.hush {
                (l.hush, l.gain) = (false, 1.0);
                l.pcm.clear();
                l.marks.clear();
            }
            let at = l.pcm.len() + 1;
            l.marks.push_back((at, id));
            l.pcm.extend(out);
            l.said += 1;
            return l.said;
        }
        0
    }

    /// Quiet, within a moment.
    pub fn hush(&self) {
        if let Ok(mut l) = self.line.lock()
            && !l.pcm.is_empty()
        {
            l.hush = true;
        }
    }
}

/// Takes what was played out of what was heard, a hundredth of a second at a time.
pub struct Clean {
    apm: sonora::AudioProcessing,
    heard: Vec<f32>,
    played: Vec<f32>,
}

pub const TENTH: usize = RATE / 100;

/// A driver can hand over something that isn't a number at all. One of those is enough
/// for the models to throw, which ends the program. True: there was one.
pub fn sane(pcm: &mut [f32]) -> bool {
    let mut odd = false;
    for s in pcm {
        if s.is_finite() {
            *s = s.clamp(-1.0, 1.0);
        } else {
            (*s, odd) = (0.0, true);
        }
    }
    odd
}

impl Clean {
    pub fn new() -> Clean {
        let cfg = sonora::StreamConfig::new(RATE as u32, 1);
        let apm = sonora::AudioProcessing::builder()
            .config(sonora::Config {
                high_pass_filter: Some(HighPassFilter::default()),
                echo_canceller: Some(EchoCanceller::default()),
                noise_suppression: Some(NoiseSuppression::default()),
                ..Default::default()
            })
            .capture_config(cfg)
            .render_config(cfg)
            .build();
        Clean { apm, heard: Vec::new(), played: Vec::new() }
    }

    pub fn played(&mut self, pcm: &[f32]) {
        self.played.extend_from_slice(pcm);
        let mut skip = [0.0; TENTH];
        let mut at = 0;
        while at + TENTH <= self.played.len() {
            let _ = self.apm.process_render_f32(&[&self.played[at..at + TENTH]], &mut [&mut skip]);
            at += TENTH;
        }
        self.played.drain(..at);
    }

    pub fn heard(&mut self, pcm: &[f32], out: &mut Vec<f32>) {
        let from = out.len();
        self.heard.extend_from_slice(pcm);
        let mut clean = [0.0; TENTH];
        let mut at = 0;
        while at + TENTH <= self.heard.len() {
            let part = &self.heard[at..at + TENTH];
            match self.apm.process_capture_f32(&[part], &mut [&mut clean]) {
                Ok(()) => out.extend_from_slice(&clean),
                Err(_) => out.extend_from_slice(part),
            }
            at += TENTH;
        }
        self.heard.drain(..at);
        // what it works out can go wrong too, and would stay so: it starts anew
        if sane(&mut out[from..]) {
            *self = Clean::new();
        }
    }
}

// ── what it looks like ──────────────────────────────────────────────────────

pub const BANDS: usize = 24;
/// How much of what just sounded the ring still shows, in steps of 40 ms.
pub const PAST: usize = 40;

/// The sound of the moment, for the ring.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub loud: f32,
    pub bands: [f32; BANDS],
    /// How loud it was, the latest first.
    pub past: [f32; PAST],
}

impl Default for Look {
    fn default() -> Self {
        Look { loud: 0.0, bands: [0.0; BANDS], past: [0.0; PAST] }
    }
}

const FRAME: usize = 512;
const HOP: usize = RATE / 50;

/// Loudness and pitch, fifty times a second.
#[derive(Default)]
pub struct Eye {
    buf: Vec<f32>,
    pub look: Look,
    odd: bool,
    top: f32,
}

/// From how strong the wave is to how loud it looks: speech sits around -20 dB.
fn loudness(rms: f32) -> f32 {
    ((20.0 * rms.max(1e-6).log10() + 52.0) / 44.0).clamp(0.0, 1.0)
}

impl Eye {
    /// True when there's something new to see.
    pub fn push(&mut self, pcm: &[f32]) -> bool {
        self.buf.extend_from_slice(pcm);
        let mut new = false;
        while self.buf.len() >= FRAME {
            self.step();
            self.buf.drain(..HOP);
            new = true;
        }
        new
    }

    fn step(&mut self) {
        let f = &self.buf[..FRAME];
        let rms = (f[FRAME - HOP..].iter().map(|s| s * s).sum::<f32>() / HOP as f32).sqrt();
        let loud = loudness(rms);
        let l = &mut self.look;
        // up at once, down slowly, as a brush is
        l.loud += (loud - l.loud) * if loud > l.loud { 0.55 } else { 0.16 };
        self.odd = !self.odd;
        if self.odd {
            l.past.rotate_right(1);
            l.past[0] = l.loud;
        } else {
            l.past[0] = l.past[0].max(l.loud);
        }
        let mut re: Vec<f32> = f.iter().enumerate().map(|(i, s)| s * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FRAME as f32).cos())).collect();
        let mut im = vec![0.0; FRAME];
        fft(&mut re, &mut im);
        // from 90 Hz to 6 kHz, each band a little higher than the last
        let hz = |b: f32| 90.0 * (6000.0f32 / 90.0).powf(b / BANDS as f32);
        let mut now = [0.0f32; BANDS];
        for (b, v) in now.iter_mut().enumerate() {
            let from = (hz(b as f32) * FRAME as f32 / RATE as f32).floor() as usize;
            let to = ((hz(b as f32 + 1.0) * FRAME as f32 / RATE as f32).ceil() as usize).max(from + 1).min(FRAME / 2);
            let e = (from..to).map(|k| re[k] * re[k] + im[k] * im[k]).fold(0.0, f32::max).sqrt() / FRAME as f32;
            // the high ones are always fainter
            *v = e * (1.0 + b as f32 * 0.22);
        }
        let top = now.iter().copied().fold(0.0, f32::max);
        self.top = top.max(self.top * 0.985).max(2e-3);
        for (v, n) in l.bands.iter_mut().zip(now) {
            let n = (n / self.top).sqrt() * l.loud;
            *v += (n - *v) * if n > *v { 0.5 } else { 0.2 };
        }
    }

    /// Nothing sounds: what's there fades.
    pub fn quiet(&mut self) {
        self.buf.clear();
        let l = &mut self.look;
        l.loud *= 0.86;
        l.bands.iter_mut().for_each(|b| *b *= 0.86);
        l.past.rotate_right(1);
        l.past[0] = if l.loud < 0.01 { 0.0 } else { l.loud };
        if l.loud < 0.004 {
            l.loud = 0.0;
            l.bands = [0.0; BANDS];
        }
    }
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let a = -std::f32::consts::TAU / len as f32;
        for i in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (a * k as f32).sin_cos();
                let (p, q) = (i + k, i + k + len / 2);
                let (x, y) = (re[q] * c - im[q] * s, re[q] * s + im[q] * c);
                (re[q], im[q]) = (re[p] - x, im[p] - y);
                (re[p], im[p]) = (re[p] + x, im[p] + y);
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: u32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.3).collect()
    }
    fn rms(p: &[f32]) -> f32 {
        (p.iter().map(|s| s * s).sum::<f32>() / p.len() as f32).sqrt()
    }

    #[test]
    fn another_rate_keeps_a_voice_and_drops_what_does_not_fit() {
        for (from, to) in [(48_000, 16_000), (44_100, 16_000), (44_100, 48_000), (16_000, 48_000)] {
            let mut r = Resample::new(from, to);
            let mut out = Vec::new();
            // in pieces, as a microphone gives it
            for p in tone(700.0, from, from as usize).chunks(441) {
                r.push(p, &mut out);
            }
            assert!((out.len() as i64 - i64::from(to)).abs() < 80, "{from} to {to}: {}", out.len());
            assert!((rms(&out[200..]) - 0.212).abs() < 0.004, "{from} to {to}: {}", rms(&out[200..]));
        }
        let mut r = Resample::new(48_000, 16_000);
        let mut out = Vec::new();
        r.push(&tone(11_000.0, 48_000, 48_000), &mut out);
        assert!(rms(&out[200..]) < 0.004, "{}", rms(&out[200..]));
    }

    #[test]
    fn a_tone_shows_in_its_own_band() {
        let mut e = Eye::default();
        e.push(&tone(440.0, RATE as u32, RATE));
        let top = (0..BANDS).max_by(|a, b| e.look.bands[*a].total_cmp(&e.look.bands[*b])).unwrap();
        let hz = |b: f32| 90.0 * (6000.0f32 / 90.0).powf(b / BANDS as f32);
        assert!(hz(top as f32) <= 480.0 && hz(top as f32 + 1.0) >= 400.0, "{top}");
        assert!(e.look.loud > 0.7);
        for _ in 0..80 {
            e.quiet();
        }
        assert_eq!(e.look, Look::default());
    }

    #[test]
    fn it_does_not_hear_itself() {
        let mut c = Clean::new();
        // noise in syllables, back 60 ms later at a third of its strength
        let mut seed = 7u32;
        let mut play: Vec<f32> = Vec::new();
        for i in 0..RATE * 6 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let v = (seed >> 16) as f32 / 65536.0 - 0.5;
            play.push(v * 0.5 * (0.5 + 0.5 * (i as f32 / 1600.0).sin()));
        }
        let late = RATE * 60 / 1000;
        let mut out = Vec::new();
        for i in (0..play.len()).step_by(TENTH) {
            c.played(&play[i..i + TENTH]);
            let mic: Vec<f32> = (i..i + TENTH).map(|k| if k >= late { play[k - late] * 0.33 } else { 0.0 }).collect();
            c.heard(&mic, &mut out);
        }
        let (before, after) = (rms(&play[RATE * 3..]) * 0.33, rms(&out[RATE * 3..]));
        assert!(after < before * 0.08, "{before} {after}");
    }
}

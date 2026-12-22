//! Voice messages: the microphone to a small Ogg/Opus file, and playing the
//! ones that come. Neither touches the disk.
//!
//! The microphone is opened when you press record and closed when you're done:
//! it's never left open.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;
use tubcal_mpv::{EndReason, Event, Mpv, Prop, PropFormat};

const RATE: u32 = 48_000;
/// Longest message.
pub const MOST: f64 = 15.0 * 60.0;

#[derive(Default)]
struct Heard {
    /// At 48 kHz, one channel.
    pcm: Vec<f32>,
    /// Loudness, ten a second, 0..1.
    wave: Vec<f32>,
    sum: f32,
    n: u32,
    trouble: Option<String>,
}

impl Heard {
    fn take(&mut self, s: f32) {
        self.pcm.push(s);
        self.sum += s * s;
        self.n += 1;
        if self.n == RATE / 10 {
            self.wave.push(loudness((self.sum / self.n as f32).sqrt()));
            (self.sum, self.n) = (0.0, 0);
        }
    }
}

/// From how strong the wave is to how loud it looks: speech sits around -20 dB.
fn loudness(rms: f32) -> f32 {
    ((20.0 * rms.max(1e-6).log10() + 50.0) / 44.0).clamp(0.0, 1.0)
}

struct Tape {
    heard: Arc<Mutex<Heard>>,
    stop: mpsc::Sender<()>,
}

static TAPE: Mutex<Option<Tape>> = Mutex::new(None);

/// From the microphone's rate to ours, by straight lines between samples. A
/// voice is all below 8 kHz, where that's enough.
struct Rate {
    step: f64,
    at: f64,
    last: f32,
    /// A running mean, so what's above our reach doesn't fold back.
    soft: f32,
}

impl Rate {
    fn new(from: u32) -> Rate {
        Rate { step: f64::from(from) / f64::from(RATE), at: 0.0, last: 0.0, soft: 0.0 }
    }

    fn push(&mut self, s: f32, out: &mut impl FnMut(f32)) {
        self.soft = if self.step > 1.0 { self.soft + (s - self.soft) * (1.0 / self.step as f32) } else { s };
        while self.at < 1.0 {
            out(self.last + (self.soft - self.last) * self.at as f32);
            self.at += self.step;
        }
        self.at -= 1.0;
        self.last = self.soft;
    }
}

/// Opens the microphone. Answers once it's listening.
pub fn record() -> Result<(), String> {
    scrap();
    let heard = Arc::new(Mutex::new(Heard::default()));
    let (stop, stopped) = mpsc::channel::<()>();
    let (say, said) = mpsc::channel::<Result<(), String>>();
    let h = heard.clone();
    // a stream has to stay on the thread that made it
    std::thread::Builder::new()
        .name("tubcal-chat-mic".into())
        .spawn(move || {
            let s = match listen(h) {
                Ok(s) => s,
                Err(e) => {
                    let _ = say.send(Err(e));
                    return;
                }
            };
            let _ = say.send(Ok(()));
            // until somebody says so, or lets go of the other end
            let _ = stopped.recv_timeout(Duration::from_secs_f64(MOST));
            drop(s);
        })
        .map_err(|e| e.to_string())?;
    said.recv_timeout(Duration::from_secs(8)).map_err(|_| "The microphone doesn’t answer.".to_string())??;
    if let Ok(mut t) = TAPE.lock() {
        *t = Some(Tape { heard, stop });
    }
    Ok(())
}

fn listen(heard: Arc<Mutex<Heard>>) -> Result<cpal::Stream, String> {
    let d = cpal::default_host().default_input_device().ok_or("There’s no microphone.")?;
    let c = d.default_input_config().map_err(|_| "The microphone can’t be used.")?;
    let kind = c.sample_format();
    let c = c.config();
    fn build<T>(d: &cpal::Device, c: cpal::StreamConfig, heard: Arc<Mutex<Heard>>) -> Result<cpal::Stream, cpal::Error>
    where
        T: cpal::SizedSample,
        f32: cpal::FromSample<T>,
    {
        let ch = usize::from(c.channels.max(1));
        let mut rate = Rate::new(c.sample_rate);
        let h = heard.clone();
        d.build_input_stream::<T, _, _>(
            c,
            move |data, _| {
                let Ok(mut h) = heard.lock() else { return };
                for f in data.chunks_exact(ch) {
                    let s = f.iter().map(|s| cpal::Sample::to_sample::<f32>(*s)).sum::<f32>() / ch as f32;
                    rate.push(s, &mut |s| h.take(s));
                }
            },
            move |e| {
                if let Ok(mut h) = h.lock() {
                    h.trouble = Some(e.to_string());
                }
            },
            None,
        )
    }
    use cpal::SampleFormat as F;
    let s = match kind {
        F::F32 => build::<f32>(&d, c, heard),
        F::I16 => build::<i16>(&d, c, heard),
        F::I32 => build::<i32>(&d, c, heard),
        F::U16 => build::<u16>(&d, c, heard),
        F::U8 => build::<u8>(&d, c, heard),
        F::I8 => build::<i8>(&d, c, heard),
        F::F64 => build::<f64>(&d, c, heard),
        _ => return Err("The microphone speaks in a way Tubcal doesn’t know.".into()),
    }
    .map_err(|_| "The microphone can’t be used. Another program may have it, or it isn’t allowed.")?;
    s.play().map_err(|_| "The microphone can’t be started.")?;
    Ok(s)
}

/// How long it's been, and how loud it was, ten times a second.
pub fn so_far() -> Option<(f64, Vec<f32>)> {
    let t = TAPE.lock().ok()?;
    let h = t.as_ref()?.heard.lock().ok()?;
    Some((h.pcm.len() as f64 / f64::from(RATE), h.wave.clone()))
}

/// Closes the microphone and forgets what it heard.
pub fn scrap() {
    if let Some(t) = TAPE.lock().ok().and_then(|mut t| t.take()) {
        let _ = t.stop.send(());
    }
}

/// Closes the microphone. What it heard, as a file: Ogg/Opus, how long, and
/// its shape in at most a hundred steps.
pub fn finish() -> Result<(Vec<u8>, f64, Vec<f32>), String> {
    let t = TAPE.lock().ok().and_then(|mut t| t.take()).ok_or("Nothing was recorded.")?;
    let _ = t.stop.send(());
    let h = std::mem::take(&mut *t.heard.lock().map_err(|e| e.to_string())?);
    let secs = h.pcm.len() as f64 / f64::from(RATE);
    if secs < 0.4 {
        return Err(h.trouble.unwrap_or_else(|| "That was too short to hear.".into()));
    }
    Ok((ogg(&h.pcm)?, secs, shape(&h.wave, 100)))
}

/// A wave in at most `n` steps, each as loud as its loudest moment. Someone who
/// speaks softly still gets a wave to look at; silence stays flat.
pub fn shape(w: &[f32], n: usize) -> Vec<f32> {
    let top = w.iter().copied().fold(0.0, f32::max);
    let up = if top > 0.04 { (0.95 / top).clamp(1.0, 4.0) } else { 1.0 };
    if w.len() <= n {
        return w.iter().map(|v| v * up).collect();
    }
    (0..n).map(|i| w[i * w.len() / n..((i + 1) * w.len() / n).max(i * w.len() / n + 1)].iter().copied().fold(0.0, f32::max) * up).collect()
}

struct Encoder(*mut unsafe_libopus::OpusEncoder);

impl Drop for Encoder {
    fn drop(&mut self) {
        // made by opus_encoder_create, and freed only here
        unsafe { unsafe_libopus::opus_encoder_destroy(self.0) }
    }
}

fn ogg(pcm: &[f32]) -> Result<Vec<u8>, String> {
    use ogg::writing::{PacketWriteEndInfo as End, PacketWriter};
    use unsafe_libopus::*;
    const FRAME: usize = 960; // 20 ms
    let mut err = 0;
    // one channel at a rate Opus has; the pointer is checked before use
    let enc = unsafe { opus_encoder_create(RATE as i32, 1, OPUS_APPLICATION_VOIP, &mut err) };
    if err != 0 || enc.is_null() {
        return Err("The recording couldn’t be packed.".into());
    }
    let enc = Encoder(enc);
    let mut ahead = 0i32;
    unsafe {
        opus_encoder_ctl!(enc.0, OPUS_SET_BITRATE_REQUEST, 32_000);
        opus_encoder_ctl!(enc.0, OPUS_SET_SIGNAL_REQUEST, OPUS_SIGNAL_VOICE);
        opus_encoder_ctl!(enc.0, OPUS_GET_LOOKAHEAD_REQUEST, &mut ahead);
    }
    let ahead = ahead.clamp(0, 5760) as u64;
    let io = |e: std::io::Error| e.to_string();
    let mut w = PacketWriter::new(Vec::new());
    let serial = 1;
    let mut head = b"OpusHead\x01\x01".to_vec();
    head.extend_from_slice(&(ahead as u16).to_le_bytes());
    head.extend_from_slice(&RATE.to_le_bytes());
    head.extend_from_slice(&[0, 0, 0]);
    w.write_packet(head, serial, End::EndPage, 0).map_err(io)?;
    // no program's name and no date in it
    w.write_packet(b"OpusTags\x04\0\0\0opus\0\0\0\0".to_vec(), serial, End::EndPage, 0).map_err(io)?;
    // what the encoder holds back comes out with a little silence after it
    let total = pcm.len() as u64 + ahead;
    let frames = total.div_ceil(FRAME as u64);
    let mut buf = [0f32; FRAME];
    let mut out = [0u8; 1500];
    for i in 0..frames {
        let from = (i as usize * FRAME).min(pcm.len());
        let part = &pcm[from..(from + FRAME).min(pcm.len())];
        buf[..part.len()].copy_from_slice(part);
        buf[part.len()..].fill(0.0);
        // both buffers are ours and as long as is said
        let n = unsafe { opus_encode_float(enc.0, buf.as_ptr(), FRAME as i32, out.as_mut_ptr(), out.len() as i32) };
        if n < 0 {
            return Err("The recording couldn’t be packed.".into());
        }
        let last = i + 1 == frames;
        let end = if last { End::EndStream } else if i % 50 == 49 { End::EndPage } else { End::NormalPacket };
        w.write_packet(out[..n as usize].to_vec(), serial, end, if last { total } else { (i + 1) * FRAME as u64 }).map_err(io)?;
    }
    Ok(w.into_inner())
}

// ── playing ─────────────────────────────────────────────────────────────────

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Now {
    pub url: String,
    pub pos: f64,
    pub dur: f64,
    pub paused: bool,
}

static NOW: Mutex<Option<Now>> = Mutex::new(None);
static MPV: OnceLock<Option<Arc<Mpv>>> = OnceLock::new();
static OPENING: AtomicBool = AtomicBool::new(false);

pub fn now() -> Option<Now> {
    NOW.lock().ok()?.clone()
}

fn change(f: impl FnOnce(&mut Now)) {
    if let Ok(mut n) = NOW.lock()
        && let Some(n) = n.as_mut()
    {
        f(n);
    }
}

fn mpv() -> Option<&'static Arc<Mpv>> {
    if let Some(folder) = crate::modules::folder("mpv") {
        tubcal_mpv::sys::look_in(folder);
    }
    MPV.get_or_init(|| {
        let m = Arc::new(Mpv::sound().ok()?);
        m.observe(0, "time-pos", PropFormat::Double);
        m.observe(0, "duration", PropFormat::Double);
        m.observe(0, "pause", PropFormat::Flag);
        let l = m.clone();
        std::thread::Builder::new()
            .name("tubcal-chat-voice".into())
            .spawn(move || {
                loop {
                    match l.wait(-1.0) {
                        Some(Event::Shutdown) => return,
                        Some(Event::Property { name, value }) => match (name.as_str(), value) {
                            ("time-pos", Prop::Double(v)) => change(|n| n.pos = v),
                            ("duration", Prop::Double(v)) if v > 0.0 => change(|n| n.dur = v),
                            ("pause", Prop::Flag(v)) => change(|n| n.paused = v),
                            _ => {}
                        },
                        Some(Event::EndFile { reason, .. }) => {
                            if !OPENING.load(Ordering::Acquire) && matches!(reason, EndReason::Eof | EndReason::Error) {
                                let was = NOW.lock().ok().and_then(|mut n| n.take()).map(|n| n.url).unwrap_or_default();
                                let whole = matches!(reason, EndReason::Eof);
                                let _ = slint::invoke_from_event_loop(move || crate::chat::voice_ended(&was, whole));
                            }
                        }
                        Some(Event::FileLoaded) => OPENING.store(false, Ordering::Release),
                        _ => {}
                    }
                }
            })
            .ok()?;
        Some(m)
    })
    .as_ref()
}

/// Plays a sound that's in memory. `secs`: how long its sender says it is.
pub fn play(url: &str, bytes: &[u8], secs: f64, speed: f64) -> Result<(), String> {
    let m = mpv().ok_or("The part that plays sound isn’t here.")?;
    let mut hex = String::with_capacity(bytes.len() * 2 + 6);
    hex.push_str("hex://");
    for b in bytes {
        hex.push(char::from(b"0123456789abcdef"[usize::from(b >> 4)]));
        hex.push(char::from(b"0123456789abcdef"[usize::from(b & 15)]));
    }
    OPENING.store(true, Ordering::Release);
    if let Ok(mut n) = NOW.lock() {
        *n = Some(Now { url: url.into(), pos: 0.0, dur: secs, paused: false });
    }
    let _ = m.set_flag("pause", false);
    let _ = m.set_f64("speed", speed);
    m.load(&hex).map(|_| ()).inspect_err(|_| {
        if let Ok(mut n) = NOW.lock() {
            *n = None;
        }
    })
}

pub fn pause(on: bool) {
    if let Some(Some(m)) = MPV.get() {
        let _ = m.set_flag("pause", on);
        change(|n| n.paused = on);
    }
}

pub fn seek(to: f64) {
    if let Some(Some(m)) = MPV.get() {
        let _ = m.command(&["seek", &format!("{to:.2}"), "absolute+exact"]);
        change(|n| n.pos = to);
    }
}

pub fn set_speed(v: f64) {
    if let Some(Some(m)) = MPV.get() {
        let _ = m.set_f64("speed", v);
    }
}

pub fn stop() {
    if let Ok(mut n) = NOW.lock() {
        *n = None;
    }
    if let Some(Some(m)) = MPV.get() {
        let _ = m.command(&["stop"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_becomes_a_file_as_long_as_it_was() {
        let pcm: Vec<f32> = (0..RATE as usize * 3 / 2 + 77).map(|i| (i as f32 * 0.03).sin() * 0.3).collect();
        let b = ogg(&pcm).unwrap();
        assert!(b.len() > 1000 && b.len() < 12_000, "{}", b.len());
        let mut r = ogg::PacketReader::new(std::io::Cursor::new(b));
        let head = r.read_packet().unwrap().unwrap().data;
        assert_eq!((&head[..8], head[8], head[9]), (&b"OpusHead"[..], 1, 1));
        let skip = u64::from(u16::from_le_bytes([head[10], head[11]]));
        assert_eq!(&r.read_packet().unwrap().unwrap().data[..], b"OpusTags\x04\0\0\0opus\0\0\0\0");
        let mut last = None;
        while let Some(p) = r.read_packet().unwrap() {
            last = Some((p.absgp_page(), p.last_in_stream()));
        }
        assert_eq!(last, Some((pcm.len() as u64 + skip, true)));
    }

    #[test]
    fn another_rate_comes_out_as_long() {
        for from in [16_000u32, 44_100, 48_000, 96_000] {
            let mut r = Rate::new(from);
            let mut n = 0;
            for _ in 0..from {
                r.push(0.5, &mut |s| {
                    assert!((0.0..=0.5).contains(&s));
                    n += 1;
                });
            }
            assert!((n - RATE as i32).abs() <= 1, "{from}: {n}");
        }
    }

    #[test]
    fn a_shape_keeps_its_loudest() {
        let mut w = vec![0.1; 1000];
        w[437] = 0.95;
        let s = shape(&w, 100);
        assert_eq!((s.len(), s[43], s[44]), (100, 0.95, 0.1));
        // a soft voice is raised, up to four times; next to nothing isn't
        assert_eq!(shape(&[0.1, 0.2], 100), [0.4, 0.8]);
        assert_eq!(shape(&[0.0, 0.03], 100), [0.0, 0.03]);
        assert!(loudness(0.1) > 0.5 && loudness(0.0) == 0.0 && loudness(1.0) == 1.0);
    }
}

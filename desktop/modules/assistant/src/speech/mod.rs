//! Hearing and speaking, all on this computer: a voice in the room (`Gate`), what
//! it says (`Ears`), the wake word (`Waker`) and an answer aloud (`Mouth`). Each
//! belongs to one thread at a time. What they need is fetched once (`needs`).
//!
//! The library ends the whole program when a model file is broken, so only files
//! whose sum was checked (`fetch`) are ever opened.

pub mod sys;

use crate::fetch::{self, Form, Thing};
use crate::langs::{Ear, Lang};
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::ptr;

/// Everything here works at this rate, one channel.
pub const RATE: usize = 16_000;
const FROM: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";
const TROUBLE: &str = "The voice can't start: a file it needs is missing or broken. Settings, Assistant, downloads it again.";

const fn tar(name: &'static str, kind: &'static str, size: u64, sha256: &'static str) -> Thing {
    Thing { name, from: FROM, path: kind, file: name, ext: ".tar.bz2", size, sha256, form: Form::TarBz2 }
}

const VOICE: Thing = tar("sherpa-onnx-supertonic-3-tts-int8-2026-05-11", "tts-models", 128_774_318, "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427");
const GATE: Thing = Thing {
    name: "silero_vad",
    from: FROM,
    path: "asr-models",
    file: "silero_vad",
    ext: ".onnx",
    size: 643_854,
    sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
    form: Form::File,
};
const WAKE: Thing = tar("sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01", "kws-models", 17_626_723, "f170013b4716e41b62b9bfd809687c207cef798ef9bc6534d524e17af9b6561a");

const fn ear(e: Ear) -> Thing {
    match e {
        Ear::English => tar("sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8", "asr-models", 108_035_095, "f628312e9fdf8686374cb01a69425c41732529d540860311f16f37cbc32cfe9b"),
        Ear::Europe => tar("sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8", "asr-models", 488_251_891, "a2bc508667e1016024d4a335627c1f3d866a0b9e70a2279fed299b18e756e3d1"),
        Ear::Japanese => tar("sherpa-onnx-moonshine-base-ja-quantized-2026-02-27", "asr-models", 104_162_109, "c66eb87d229a52d43bbe3b7c52a1d23f6208c0fd7c2e81802ecbda83b192798a"),
        Ear::Korean => tar("sherpa-onnx-moonshine-tiny-ko-quantized-2026-02-27", "asr-models", 49_153_415, "d3b6c5390a7859c9ef20ff4f20b0766fcbad1dc06c0f509fe4840a3a302112dc"),
        Ear::Arabic => tar("sherpa-onnx-moonshine-base-ar-quantized-2026-02-27", "asr-models", 119_143_068, "4d3f16fe354d8536d3323d3eaf4c12fafb1976b5dc0a12862ab25934da94285b"),
        Ear::Vietnamese => tar("sherpa-onnx-moonshine-base-vi-quantized-2026-02-27", "asr-models", 106_719_129, "97b53f5fb75a2a9dd6327440a34f45fc06c927ed2fa7217e5ebe54058e269416"),
        Ear::Many => tar("sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-v2-int8-2026-02-05", "asr-models", 292_313_120, "951b32409aade32bd525310bb39e9666773ba3fc611a39e817f620936d76c631"),
    }
}

/// What a language needs to be heard and spoken.
pub fn needs(lang: &Lang) -> Vec<Thing> {
    vec![GATE, ear(lang.ear), VOICE]
}

pub fn wake_needs() -> Vec<Thing> {
    vec![GATE, WAKE]
}

/// Where the models are: in the cache, so they go with the module.
pub fn store() -> PathBuf {
    crate::folder().join("speech")
}

fn at(t: &Thing) -> PathBuf {
    store().join(t.name)
}

pub fn ready(lang: &Lang) -> bool {
    sys::here() && needs(lang).iter().all(|t| fetch::here(t, &store()))
}

pub fn wake_ready() -> bool {
    sys::here() && wake_needs().iter().all(|t| fetch::here(t, &store()))
}

/// Models no language chosen now needs: after another is chosen.
pub fn tidy(lang: &Lang, wake: bool) {
    let mut keep: Vec<&str> = needs(lang).iter().map(|t| t.name).collect();
    if wake {
        keep.extend(wake_needs().iter().map(|t| t.name));
    }
    let Ok(all) = std::fs::read_dir(store()) else { return };
    for e in all.flatten() {
        if !e.file_name().to_str().is_some_and(|n| keep.contains(&n)) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// The strings a config points at, alive as long as it is.
#[derive(Default)]
struct Words(Vec<CString>);

impl Words {
    fn put(&mut self, s: impl Into<Vec<u8>>) -> *const std::ffi::c_char {
        self.0.push(CString::new(s).unwrap_or_default());
        self.0.last().map_or(ptr::null(), |s| s.as_ptr())
    }
    fn file(&mut self, t: &Thing, name: &str) -> *const std::ffi::c_char {
        self.put(at(t).join(name).to_string_lossy().into_owned())
    }
}

/// Every one of the library's configs may be all zeros: null and 0 are its own
/// "not set".
unsafe fn blank<T>() -> T {
    unsafe { std::mem::zeroed() }
}

fn threads() -> i32 {
    std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4)) as i32
}

// ── what was said ───────────────────────────────────────────────────────────

pub struct Ears(*const sys::OfflineRecognizer);
// used by one thread at a time; the library has no thread of its own in it
unsafe impl Send for Ears {}

impl Ears {
    pub fn new(lang: &Lang) -> Result<Ears, String> {
        let api = sys::api()?;
        let t = ear(lang.ear);
        if !fetch::here(&t, &store()) {
            return Err(TROUBLE.into());
        }
        let mut w = Words::default();
        let mut c: sys::OfflineRecognizerConfig = unsafe { blank() };
        (c.feat_config.sample_rate, c.feat_config.feature_dim) = (RATE as i32, 80);
        c.decoding_method = w.put("greedy_search");
        let m = &mut c.model_config;
        m.num_threads = threads();
        m.provider = w.put("cpu");
        m.tokens = w.file(&t, "tokens.txt");
        match lang.ear {
            Ear::English | Ear::Europe => {
                m.transducer.encoder = w.file(&t, "encoder.int8.onnx");
                m.transducer.decoder = w.file(&t, "decoder.int8.onnx");
                m.transducer.joiner = w.file(&t, "joiner.int8.onnx");
                m.model_type = w.put("nemo_transducer");
            }
            Ear::Many => m.omnilingual.model = w.file(&t, "model.int8.onnx"),
            _ => {
                m.moonshine.encoder = w.file(&t, "encoder_model.ort");
                m.moonshine.merged_decoder = w.file(&t, "decoder_model_merged.ort");
            }
        }
        let r = unsafe { (api.CreateOfflineRecognizer)(&c) };
        if r.is_null() { Err(TROUBLE.into()) } else { Ok(Ears(r)) }
    }

    pub fn hear(&self, pcm: &[f32]) -> String {
        let Ok(api) = sys::api() else { return String::new() };
        // the pointers come from the calls above them, and are freed once
        unsafe {
            let s = (api.CreateOfflineStream)(self.0);
            if s.is_null() {
                return String::new();
            }
            (api.AcceptWaveformOffline)(s, RATE as i32, pcm.as_ptr(), pcm.len() as i32);
            (api.DecodeOfflineStream)(self.0, s);
            let r = (api.GetOfflineStreamResult)(s);
            let text = if r.is_null() || (*r).text.is_null() { String::new() } else { CStr::from_ptr((*r).text).to_string_lossy().trim().to_string() };
            if !r.is_null() {
                (api.DestroyOfflineRecognizerResult)(r);
            }
            (api.DestroyOfflineStream)(s);
            text
        }
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        if let Ok(api) = sys::api() {
            unsafe { (api.DestroyOfflineRecognizer)(self.0) }
        }
    }
}

// ── an answer aloud ─────────────────────────────────────────────────────────

pub struct Mouth(*const sys::OfflineTts);
unsafe impl Send for Mouth {}

/// How many voices there are.
pub const VOICES: i32 = 10;

impl Mouth {
    pub fn new() -> Result<Mouth, String> {
        let api = sys::api()?;
        if !fetch::here(&VOICE, &store()) {
            return Err(TROUBLE.into());
        }
        let mut w = Words::default();
        let mut c: sys::OfflineTtsConfig = unsafe { blank() };
        c.model.num_threads = threads();
        c.model.provider = w.put("cpu");
        c.max_num_sentences = 1;
        c.silence_scale = 0.2;
        let s = &mut c.model.supertonic;
        s.duration_predictor = w.file(&VOICE, "duration_predictor.int8.onnx");
        s.text_encoder = w.file(&VOICE, "text_encoder.int8.onnx");
        s.vector_estimator = w.file(&VOICE, "vector_estimator.int8.onnx");
        s.vocoder = w.file(&VOICE, "vocoder.int8.onnx");
        s.tts_json = w.file(&VOICE, "tts.json");
        s.unicode_indexer = w.file(&VOICE, "unicode_indexer.bin");
        s.voice_style = w.file(&VOICE, "voice.bin");
        let t = unsafe { (api.CreateOfflineTts)(&c) };
        if t.is_null() { Err(TROUBLE.into()) } else { Ok(Mouth(t)) }
    }

    /// One sentence, and its rate.
    pub fn say(&self, text: &str, lang: &str, voice: i32, speed: f32) -> (Vec<f32>, u32) {
        let Ok(api) = sys::api() else { return (Vec::new(), RATE as u32) };
        let mut w = Words::default();
        let mut g: sys::GenerationConfig = unsafe { blank() };
        g.silence_scale = 0.2;
        g.speed = speed;
        g.sid = voice.clamp(0, VOICES - 1);
        g.num_steps = 6;
        g.extra = w.put(format!("{{\"lang\":\"{lang}\"}}"));
        let text = w.put(text);
        unsafe {
            let a = (api.OfflineTtsGenerateWithConfig)(self.0, text, &g, None, ptr::null_mut());
            if a.is_null() {
                return (Vec::new(), RATE as u32);
            }
            let pcm = if (*a).samples.is_null() { Vec::new() } else { std::slice::from_raw_parts((*a).samples, (*a).n.max(0) as usize).to_vec() };
            let rate = (*a).sample_rate.max(1) as u32;
            (api.DestroyOfflineTtsGeneratedAudio)(a);
            (pcm, rate)
        }
    }
}

impl Drop for Mouth {
    fn drop(&mut self) {
        if let Ok(api) = sys::api() {
            unsafe { (api.DestroyOfflineTts)(self.0) }
        }
    }
}

// ── somebody speaks ─────────────────────────────────────────────────────────

/// What it's given at a time.
pub const WINDOW: usize = 512;

pub struct Gate(*const sys::Vad);
unsafe impl Send for Gate {}

impl Gate {
    pub fn new() -> Result<Gate, String> {
        let api = sys::api()?;
        if !fetch::here(&GATE, &store()) {
            return Err(TROUBLE.into());
        }
        let mut w = Words::default();
        let mut c: sys::VadModelConfig = unsafe { blank() };
        c.silero_vad.model = w.file(&GATE, "silero_vad.onnx");
        c.silero_vad.threshold = 0.5;
        // how long a pause ends what was said is `voice`'s to judge
        c.silero_vad.min_silence_duration = 0.1;
        c.silero_vad.min_speech_duration = 0.1;
        c.silero_vad.window_size = WINDOW as i32;
        c.silero_vad.max_speech_duration = 60.0;
        c.sample_rate = RATE as i32;
        c.num_threads = 1;
        c.provider = w.put("cpu");
        let v = unsafe { (api.CreateVoiceActivityDetector)(&c, 5.0) };
        if v.is_null() { Err(TROUBLE.into()) } else { Ok(Gate(v)) }
    }

    /// `WINDOW` samples: whether somebody is speaking.
    pub fn push(&self, pcm: &[f32]) -> bool {
        let Ok(api) = sys::api() else { return false };
        unsafe {
            (api.VoiceActivityDetectorAcceptWaveform)(self.0, pcm.as_ptr(), pcm.len() as i32);
            let on = (api.VoiceActivityDetectorDetected)(self.0) != 0;
            // it keeps what it heard for whoever asks; nobody does
            (api.VoiceActivityDetectorClear)(self.0);
            on
        }
    }

    pub fn reset(&self) {
        if let Ok(api) = sys::api() {
            unsafe { (api.VoiceActivityDetectorReset)(self.0) }
        }
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        if let Ok(api) = sys::api() {
            unsafe { (api.DestroyVoiceActivityDetector)(self.0) }
        }
    }
}

// ── "Hey Tubcal" ────────────────────────────────────────────────────────────

/// The ways the name can sound, in the model's own pieces of words. Tried on the
/// app's voices in several accents; "Hey, two calls" is about the nearest thing
/// that wakes it by mistake.
const HEY: &str = "▁HE Y ▁T U B C AL @A
▁HE Y ▁T U B ▁CA L @B
▁HE Y ▁T U B ▁C AL @C
▁HE Y ▁T U B ▁CALL @D
▁HE Y ▁T U B ▁CA R @E
▁HE Y ▁TO P ▁CA L @F
▁HE Y ▁TO P ▁CALL @G
▁HE Y ▁T U B ▁CA LL @H
▁HE Y ▁T A B ▁CA L @I
▁HE Y ▁T U B ▁C O W @J
▁HE Y ▁T U B C A LL @K
▁HE Y ▁T U P ▁CA L @L
▁HE Y ▁T U B ▁K AL @M
";

pub struct Waker(*const sys::Spotter, *const sys::OnlineStream);
unsafe impl Send for Waker {}

impl Waker {
    pub fn new() -> Result<Waker, String> {
        let api = sys::api()?;
        if !fetch::here(&WAKE, &store()) {
            return Err(TROUBLE.into());
        }
        let mut w = Words::default();
        let mut c: sys::KeywordSpotterConfig = unsafe { blank() };
        (c.feat_config.sample_rate, c.feat_config.feature_dim) = (RATE as i32, 80);
        c.model_config.transducer.encoder = w.file(&WAKE, "encoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx");
        c.model_config.transducer.decoder = w.file(&WAKE, "decoder-epoch-12-avg-2-chunk-16-left-64.onnx");
        c.model_config.transducer.joiner = w.file(&WAKE, "joiner-epoch-12-avg-2-chunk-16-left-64.int8.onnx");
        c.model_config.tokens = w.file(&WAKE, "tokens.txt");
        c.model_config.provider = w.put("cpu");
        c.model_config.num_threads = 1;
        c.max_active_paths = 10;
        c.keywords_score = 1.0;
        c.keywords_threshold = 0.25;
        c.keywords_buf = w.put(HEY);
        c.keywords_buf_size = HEY.len() as i32;
        unsafe {
            let k = (api.CreateKeywordSpotter)(&c);
            if k.is_null() {
                return Err(TROUBLE.into());
            }
            let s = (api.CreateKeywordStream)(k);
            if s.is_null() {
                (api.DestroyKeywordSpotter)(k);
                return Err(TROUBLE.into());
            }
            Ok(Waker(k, s))
        }
    }

    /// Whether the name was said just now.
    pub fn push(&self, pcm: &[f32]) -> bool {
        let Ok(api) = sys::api() else { return false };
        let mut woke = false;
        unsafe {
            (api.OnlineStreamAcceptWaveform)(self.1, RATE as i32, pcm.as_ptr(), pcm.len() as i32);
            while (api.IsKeywordStreamReady)(self.0, self.1) != 0 {
                (api.DecodeKeywordStream)(self.0, self.1);
                let r = (api.GetKeywordResult)(self.0, self.1);
                if !r.is_null() {
                    if !(*r).keyword.is_null() && *(*r).keyword != 0 {
                        woke = true;
                        (api.ResetKeywordStream)(self.0, self.1);
                    }
                    (api.DestroyKeywordResult)(r);
                }
            }
        }
        woke
    }
}

impl Drop for Waker {
    fn drop(&mut self) {
        if let Ok(api) = sys::api() {
            unsafe {
                (api.DestroyOnlineStream)(self.1);
                (api.DestroyKeywordSpotter)(self.0);
            }
        }
    }
}

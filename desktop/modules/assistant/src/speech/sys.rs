//! sherpa-onnx's C interface (v2.0.4), the part Tubcal uses: hearing, speaking,
//! noticing a voice and the wake word. Like libmpv it isn't linked: it comes with
//! the module as a part, "speech", and is opened by path the first time.
//!
//! The structs are written out from its c-api.h. Their sizes are checked below: a
//! new version of the library that changes one has to change it here.
#![allow(non_snake_case)]

use std::ffi::{c_char, c_void};
use std::path::PathBuf;
use std::sync::OnceLock;

pub enum OfflineRecognizer {}
pub enum OfflineStream {}
pub enum OfflineTts {}
pub enum Vad {}
pub enum Spotter {}
pub enum OnlineStream {}

#[repr(C)]
pub struct FeatureConfig {
    pub sample_rate: i32,
    pub feature_dim: i32,
}

#[repr(C)]
pub struct OfflineTransducerModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub joiner: *const c_char,
}

#[repr(C)]
pub struct OfflineParaformerModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineNemoEncDecCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineWhisperModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub language: *const c_char,
    pub task: *const c_char,
    pub tail_paddings: i32,
    pub enable_token_timestamps: i32,
    pub enable_segment_timestamps: i32,
}

#[repr(C)]
pub struct OfflineTdnnModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineSenseVoiceModelConfig {
    pub model: *const c_char,
    pub language: *const c_char,
    pub use_itn: i32,
}

#[repr(C)]
pub struct OfflineMoonshineModelConfig {
    pub preprocessor: *const c_char,
    pub encoder: *const c_char,
    pub uncached_decoder: *const c_char,
    pub cached_decoder: *const c_char,
    pub merged_decoder: *const c_char,
}

#[repr(C)]
pub struct OfflineFireRedAsrModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
}

#[repr(C)]
pub struct OfflineDolphinModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineZipformerCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineCanaryModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub src_lang: *const c_char,
    pub tgt_lang: *const c_char,
    pub use_pnc: i32,
}

#[repr(C)]
pub struct OfflineWenetCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineOmnilingualAsrCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineMedAsrCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineFunASRNanoModelConfig {
    pub encoder_adaptor: *const c_char,
    pub llm: *const c_char,
    pub embedding: *const c_char,
    pub tokenizer: *const c_char,
    pub system_prompt: *const c_char,
    pub user_prompt: *const c_char,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub language: *const c_char,
    pub itn: i32,
    pub hotwords: *const c_char,
}

#[repr(C)]
pub struct OfflineFireRedAsrCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineQwen3ASRModelConfig {
    pub conv_frontend: *const c_char,
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub tokenizer: *const c_char,
    pub max_total_len: i32,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub hotwords: *const c_char,
}

#[repr(C)]
pub struct OfflineCohereTranscribeModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub language: *const c_char,
    pub use_punct: i32,
    pub use_itn: i32,
}

#[repr(C)]
pub struct OfflineW2vBertCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct KaldiModelConfig {
    pub model_dir: *const c_char,
}

#[repr(C)]
pub struct OfflineModelConfig {
    pub transducer: OfflineTransducerModelConfig,
    pub paraformer: OfflineParaformerModelConfig,
    pub nemo_ctc: OfflineNemoEncDecCtcModelConfig,
    pub whisper: OfflineWhisperModelConfig,
    pub tdnn: OfflineTdnnModelConfig,
    pub tokens: *const c_char,
    pub num_threads: i32,
    pub debug: i32,
    pub provider: *const c_char,
    pub model_type: *const c_char,
    pub modeling_unit: *const c_char,
    pub bpe_vocab: *const c_char,
    pub telespeech_ctc: *const c_char,
    pub sense_voice: OfflineSenseVoiceModelConfig,
    pub moonshine: OfflineMoonshineModelConfig,
    pub fire_red_asr: OfflineFireRedAsrModelConfig,
    pub dolphin: OfflineDolphinModelConfig,
    pub zipformer_ctc: OfflineZipformerCtcModelConfig,
    pub canary: OfflineCanaryModelConfig,
    pub wenet_ctc: OfflineWenetCtcModelConfig,
    pub omnilingual: OfflineOmnilingualAsrCtcModelConfig,
    pub medasr: OfflineMedAsrCtcModelConfig,
    pub funasr_nano: OfflineFunASRNanoModelConfig,
    pub fire_red_asr_ctc: OfflineFireRedAsrCtcModelConfig,
    pub qwen3_asr: OfflineQwen3ASRModelConfig,
    pub cohere_transcribe: OfflineCohereTranscribeModelConfig,
    pub w2v_bert_ctc: OfflineW2vBertCtcModelConfig,
    pub kaldi: KaldiModelConfig,
}

#[repr(C)]
pub struct OfflineLMConfig {
    pub model: *const c_char,
    pub scale: f32,
}

#[repr(C)]
pub struct HomophoneReplacerConfig {
    pub dict_dir: *const c_char,
    pub lexicon: *const c_char,
    pub rule_fsts: *const c_char,
}

#[repr(C)]
pub struct OfflineCtcFstDecoderConfig {
    pub graph: *const c_char,
    pub max_active: i32,
}

#[repr(C)]
pub struct OfflineRecognizerConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OfflineModelConfig,
    pub lm_config: OfflineLMConfig,
    pub decoding_method: *const c_char,
    pub max_active_paths: i32,
    pub hotwords_file: *const c_char,
    pub hotwords_score: f32,
    pub rule_fsts: *const c_char,
    pub rule_fars: *const c_char,
    pub blank_penalty: f32,
    pub hr: HomophoneReplacerConfig,
    pub ctc_fst_decoder_config: OfflineCtcFstDecoderConfig,
}

#[repr(C)]
pub struct OfflineRecognizerResult {
    pub text: *const c_char,
    pub timestamps: *mut f32,
    pub count: i32,
    pub tokens: *const c_char,
    pub tokens_arr: *const *const c_char,
    pub json: *const c_char,
    pub lang: *const c_char,
    pub emotion: *const c_char,
    pub event: *const c_char,
    pub durations: *mut f32,
    pub ys_log_probs: *mut f32,
    pub segment_timestamps: *const f32,
    pub segment_durations: *const f32,
    pub segment_texts: *const c_char,
    pub segment_texts_arr: *const *const c_char,
    pub segment_count: i32,
}

#[repr(C)]
pub struct OnlineTransducerModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub joiner: *const c_char,
}

#[repr(C)]
pub struct OnlineParaformerModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
}

#[repr(C)]
pub struct OnlineZipformer2CtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OnlineNemoCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OnlineToneCtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OnlineModelConfig {
    pub transducer: OnlineTransducerModelConfig,
    pub paraformer: OnlineParaformerModelConfig,
    pub zipformer2_ctc: OnlineZipformer2CtcModelConfig,
    pub tokens: *const c_char,
    pub num_threads: i32,
    pub provider: *const c_char,
    pub debug: i32,
    pub model_type: *const c_char,
    pub modeling_unit: *const c_char,
    pub bpe_vocab: *const c_char,
    pub tokens_buf: *const c_char,
    pub tokens_buf_size: i32,
    pub nemo_ctc: OnlineNemoCtcModelConfig,
    pub t_one_ctc: OnlineToneCtcModelConfig,
    pub kaldi: KaldiModelConfig,
}

#[repr(C)]
pub struct KeywordSpotterConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OnlineModelConfig,
    pub max_active_paths: i32,
    pub num_trailing_blanks: i32,
    pub keywords_score: f32,
    pub keywords_threshold: f32,
    pub keywords_file: *const c_char,
    pub keywords_buf: *const c_char,
    pub keywords_buf_size: i32,
}

#[repr(C)]
pub struct KeywordResult {
    pub keyword: *const c_char,
    pub tokens: *const c_char,
    pub tokens_arr: *const *const c_char,
    pub count: i32,
    pub timestamps: *mut f32,
    pub start_time: f32,
    pub json: *const c_char,
}

#[repr(C)]
pub struct SileroVadModelConfig {
    pub model: *const c_char,
    pub threshold: f32,
    pub min_silence_duration: f32,
    pub min_speech_duration: f32,
    pub window_size: i32,
    pub max_speech_duration: f32,
}

#[repr(C)]
pub struct TenVadModelConfig {
    pub model: *const c_char,
    pub threshold: f32,
    pub min_silence_duration: f32,
    pub min_speech_duration: f32,
    pub window_size: i32,
    pub max_speech_duration: f32,
}

#[repr(C)]
pub struct VadModelConfig {
    pub silero_vad: SileroVadModelConfig,
    pub sample_rate: i32,
    pub num_threads: i32,
    pub provider: *const c_char,
    pub debug: i32,
    pub ten_vad: TenVadModelConfig,
}

#[repr(C)]
pub struct OfflineTtsVitsModelConfig {
    pub model: *const c_char,
    pub lexicon: *const c_char,
    pub tokens: *const c_char,
    pub data_dir: *const c_char,
    pub noise_scale: f32,
    pub noise_scale_w: f32,
    pub length_scale: f32,
    pub dict_dir: *const c_char,
}

#[repr(C)]
pub struct OfflineTtsMatchaModelConfig {
    pub acoustic_model: *const c_char,
    pub vocoder: *const c_char,
    pub lexicon: *const c_char,
    pub tokens: *const c_char,
    pub data_dir: *const c_char,
    pub noise_scale: f32,
    pub length_scale: f32,
    pub dict_dir: *const c_char,
}

#[repr(C)]
pub struct OfflineTtsKokoroModelConfig {
    pub model: *const c_char,
    pub voices: *const c_char,
    pub tokens: *const c_char,
    pub data_dir: *const c_char,
    pub length_scale: f32,
    pub dict_dir: *const c_char,
    pub lexicon: *const c_char,
    pub lang: *const c_char,
}

#[repr(C)]
pub struct OfflineTtsKittenModelConfig {
    pub model: *const c_char,
    pub voices: *const c_char,
    pub tokens: *const c_char,
    pub data_dir: *const c_char,
    pub length_scale: f32,
    pub lexicon: *const c_char,
}

#[repr(C)]
pub struct OfflineTtsZipvoiceModelConfig {
    pub tokens: *const c_char,
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub vocoder: *const c_char,
    pub data_dir: *const c_char,
    pub lexicon: *const c_char,
    pub feat_scale: f32,
    pub t_shift: f32,
    pub target_rms: f32,
    pub guidance_scale: f32,
}

#[repr(C)]
pub struct OfflineTtsPocketModelConfig {
    pub lm_flow: *const c_char,
    pub lm_main: *const c_char,
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub text_conditioner: *const c_char,
    pub vocab_json: *const c_char,
    pub token_scores_json: *const c_char,
    pub voice_embedding_cache_capacity: i32,
}

#[repr(C)]
pub struct OfflineTtsSupertonicModelConfig {
    pub duration_predictor: *const c_char,
    pub text_encoder: *const c_char,
    pub vector_estimator: *const c_char,
    pub vocoder: *const c_char,
    pub tts_json: *const c_char,
    pub unicode_indexer: *const c_char,
    pub voice_style: *const c_char,
}

#[repr(C)]
pub struct OfflineTtsModelConfig {
    pub vits: OfflineTtsVitsModelConfig,
    pub num_threads: i32,
    pub debug: i32,
    pub provider: *const c_char,
    pub matcha: OfflineTtsMatchaModelConfig,
    pub kokoro: OfflineTtsKokoroModelConfig,
    pub kitten: OfflineTtsKittenModelConfig,
    pub zipvoice: OfflineTtsZipvoiceModelConfig,
    pub pocket: OfflineTtsPocketModelConfig,
    pub supertonic: OfflineTtsSupertonicModelConfig,
}

#[repr(C)]
pub struct OfflineTtsConfig {
    pub model: OfflineTtsModelConfig,
    pub rule_fsts: *const c_char,
    pub max_num_sentences: i32,
    pub rule_fars: *const c_char,
    pub silence_scale: f32,
}

#[repr(C)]
pub struct GeneratedAudio {
    pub samples: *const f32,
    pub n: i32,
    pub sample_rate: i32,
}

#[repr(C)]
pub struct GenerationConfig {
    pub silence_scale: f32,
    pub speed: f32,
    pub sid: i32,
    pub reference_audio: *const f32,
    pub reference_audio_len: i32,
    pub reference_sample_rate: i32,
    pub reference_text: *const c_char,
    pub num_steps: i32,
    pub extra: *const c_char,
    pub phoneme_codepoints: *const i32,
    pub phoneme_codepoints_lens: *const i32,
    pub phoneme_codepoints_num_sentences: i32,
    pub tokens: *const *const c_char,
    pub tokens_lens: *const i32,
    pub tokens_num_sentences: i32,
}

/// Hears how far a sentence has come; 0 stops it.
pub type Told = Option<unsafe extern "C" fn(*const f32, i32, f32, *mut c_void) -> i32>;

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// Every function, looked up once.
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }
        impl Api {
            unsafe fn from(lib: &'static libloading::Library) -> Result<Api, String> {
                Ok(Api {
                    $($name: *unsafe { lib.get(concat!("SherpaOnnx", stringify!($name), "\0").as_bytes()) }.map_err(|e| e.to_string())?,)*
                })
            }
        }
    };
}

api! {
    CreateOfflineRecognizer: fn(*const OfflineRecognizerConfig) -> *const OfflineRecognizer;
    DestroyOfflineRecognizer: fn(*const OfflineRecognizer);
    CreateOfflineStream: fn(*const OfflineRecognizer) -> *const OfflineStream;
    DestroyOfflineStream: fn(*const OfflineStream);
    AcceptWaveformOffline: fn(*const OfflineStream, i32, *const f32, i32);
    DecodeOfflineStream: fn(*const OfflineRecognizer, *const OfflineStream);
    GetOfflineStreamResult: fn(*const OfflineStream) -> *const OfflineRecognizerResult;
    DestroyOfflineRecognizerResult: fn(*const OfflineRecognizerResult);
    CreateOfflineTts: fn(*const OfflineTtsConfig) -> *const OfflineTts;
    DestroyOfflineTts: fn(*const OfflineTts);
    OfflineTtsGenerateWithConfig: fn(*const OfflineTts, *const c_char, *const GenerationConfig, Told, *mut c_void) -> *const GeneratedAudio;
    DestroyOfflineTtsGeneratedAudio: fn(*const GeneratedAudio);
    CreateVoiceActivityDetector: fn(*const VadModelConfig, f32) -> *const Vad;
    DestroyVoiceActivityDetector: fn(*const Vad);
    VoiceActivityDetectorAcceptWaveform: fn(*const Vad, *const f32, i32);
    VoiceActivityDetectorDetected: fn(*const Vad) -> i32;
    VoiceActivityDetectorClear: fn(*const Vad);
    VoiceActivityDetectorReset: fn(*const Vad);
    CreateKeywordSpotter: fn(*const KeywordSpotterConfig) -> *const Spotter;
    DestroyKeywordSpotter: fn(*const Spotter);
    CreateKeywordStream: fn(*const Spotter) -> *const OnlineStream;
    DestroyOnlineStream: fn(*const OnlineStream);
    OnlineStreamAcceptWaveform: fn(*const OnlineStream, i32, *const f32, i32);
    IsKeywordStreamReady: fn(*const Spotter, *const OnlineStream) -> i32;
    DecodeKeywordStream: fn(*const Spotter, *const OnlineStream);
    ResetKeywordStream: fn(*const Spotter, *const OnlineStream);
    GetKeywordResult: fn(*const Spotter, *const OnlineStream) -> *const KeywordResult;
    DestroyKeywordResult: fn(*const KeywordResult);
}

/// The library and what it leans on, in the order they're opened.
const FILES: &[&str] = if cfg!(windows) {
    // Windows has an older onnxruntime.dll of its own: ours is opened first, by
    // its whole path, and the other library then finds it here
    &["onnxruntime.dll", "sherpa-onnx-c-api.dll"]
} else if cfg!(target_os = "macos") {
    &["libonnxruntime.dylib", "libsherpa-onnx-c-api.dylib"]
} else {
    &["libonnxruntime.so", "libsherpa-onnx-c-api.so"]
};

fn folder() -> Option<PathBuf> {
    let here = |d: &PathBuf| FILES.iter().all(|f| d.join(f).is_file());
    let part = tubcal_core::modules::folder("speech");
    // installed by linux/install.sh: beside the program
    let beside = std::env::current_exe().and_then(std::fs::canonicalize).ok().and_then(|p| Some(p.parent()?.join("speech")));
    // a build from the repository: where `bundle.py speech` puts it
    let built = std::env::var_os("TUBCAL_SPEECH_LIB_DIR").map(PathBuf::from).unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/speech").into());
    part.into_iter().chain(beside).chain([built]).find(here)
}

/// The library is on this computer.
pub fn here() -> bool {
    folder().is_some()
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

pub fn api() -> Result<&'static Api, String> {
    API.get_or_init(|| {
        let dir = folder().ok_or("The part that hears and speaks isn't on this computer.")?;
        let mut last = None;
        for f in FILES {
            // only what came with this module, from its own folder
            let lib = unsafe { libloading::Library::new(dir.join(f)) }.map_err(|e| format!("{f} can't be opened: {e}"))?;
            last = Some(&*Box::leak(Box::new(lib)));
        }
        unsafe { Api::from(last.ok_or("nothing to open")?) }
    })
    .as_ref()
    .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shapes_are_the_library_s() {
        // from a C program against c-api.h, on a 64-bit computer
        assert_eq!(size_of::<OfflineModelConfig>(), 520);
        assert_eq!(size_of::<OfflineRecognizerConfig>(), 640);
        assert_eq!(size_of::<OfflineRecognizerResult>(), 128);
        assert_eq!(size_of::<KeywordSpotterConfig>(), 192);
        assert_eq!(size_of::<KeywordResult>(), 56);
        assert_eq!(size_of::<VadModelConfig>(), 88);
        assert_eq!(size_of::<OfflineTtsConfig>(), 456);
        assert_eq!(size_of::<GeneratedAudio>(), 16);
        assert_eq!(size_of::<GenerationConfig>(), 104);
    }
}

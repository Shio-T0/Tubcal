//! Kotlin asks with a word and some JSON, and gets JSON back: `{"ok": …}` or
//! `{"error": "in words"}`. What a room says by itself goes the other way through
//! `tell`. Each room's library has a Kotlin object of its own (`tubcal.news.Lib`),
//! whose two native functions `phone!` fills in as the library is loaded.

use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::sys::{JNI_ERR, JNI_VERSION_1_6, jint, jstring};
use jni::{JNIEnv, JavaVM, NativeMethod};
use serde_json::{Value, json};
use std::ffi::{CString, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;

pub type Answer = Result<Value, String>;

/// What a room's library is to Kotlin.
pub struct Room {
    /// `tubcal/news/Lib`
    pub class: &'static str,
    pub open: fn() -> Result<(), String>,
    pub call: fn(&str, Value) -> Answer,
}

static ROOM: OnceLock<&'static Room> = OnceLock::new();
static VM: OnceLock<JavaVM> = OnceLock::new();
static LIB: OnceLock<GlobalRef> = OnceLock::new();
static CONTEXT: OnceLock<GlobalRef> = OnceLock::new();

/// `phone!("tubcal/news/Lib", open, call);`
#[macro_export]
macro_rules! phone {
    ($class:literal, $open:expr, $call:expr) => {
        static PHONE: $crate::bridge::Room = $crate::bridge::Room { class: $class, open: $open, call: $call };

        #[unsafe(no_mangle)]
        pub extern "system" fn JNI_OnLoad(vm: $crate::jni::JavaVM, _: *mut ::std::ffi::c_void) -> $crate::jni::sys::jint {
            $crate::bridge::loaded(vm, &PHONE)
        }
    };
}

pub fn loaded(vm: JavaVM, room: &'static Room) -> jint {
    let done = (|| -> jni::errors::Result<()> {
        let mut env = vm.get_env()?;
        let class = env.find_class(room.class)?;
        env.register_native_methods(
            class,
            &[
                NativeMethod { name: "open".into(), sig: "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;".into(), fn_ptr: open as *mut c_void },
                NativeMethod { name: "call".into(), sig: "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;".into(), fn_ptr: call as *mut c_void },
            ],
        )
    })();
    let _ = ROOM.set(room);
    let _ = VM.set(vm);
    if done.is_ok() { JNI_VERSION_1_6 } else { JNI_ERR }
}

fn string(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn give(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

extern "system" fn open(mut env: JNIEnv, this: JObject, context: JObject, state: JString, cache: JString) -> jstring {
    let (state, cache) = (string(&mut env, &state), string(&mut env, &cache));
    std::panic::set_hook(Box::new(|p| log(6, &p.to_string())));
    // as in the desktop's core: whoever doesn't say which library to encrypt with gets this one
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    crate::local::open(&state, &cache);
    if let Ok(r) = env.new_global_ref(this) {
        let _ = LIB.set(r);
    }
    if let Ok(r) = env.new_global_ref(context) {
        let _ = CONTEXT.set(r);
    }
    let said = match catch_unwind(|| ROOM.get().map(|r| (r.open)())) {
        Ok(Some(Ok(()))) => String::new(),
        Ok(Some(Err(e))) => e,
        _ => "This room couldn't be started.".into(),
    };
    give(&mut env, &said)
}

extern "system" fn call(mut env: JNIEnv, _: JObject, what: JString, body: JString) -> jstring {
    let (what, body) = (string(&mut env, &what), string(&mut env, &body));
    let a = answer(&what, serde_json::from_str(&body).unwrap_or(Value::Null));
    give(&mut env, &a.to_string())
}

fn answer(what: &str, body: Value) -> Value {
    let Some(room) = ROOM.get() else { return json!({ "error": "This room isn't open." }) };
    // every room is told, and one with more to do about it does it
    if what == "private" {
        crate::local::set("private", json!(yes(&body, "on")));
        let _ = catch_unwind(AssertUnwindSafe(|| (room.call)(what, body)));
        return json!({ "ok": null });
    }
    match catch_unwind(AssertUnwindSafe(|| (room.call)(what, body))) {
        Ok(Ok(v)) => json!({ "ok": v }),
        Ok(Err(e)) => json!({ "error": if e.is_empty() { "Something went wrong.".into() } else { e } }),
        Err(_) => json!({ "error": "Something went wrong inside Tubcal." }),
    }
}

/// Something Kotlin hasn't asked for. From any thread.
pub fn tell(v: Value) {
    let (Some(vm), Some(lib)) = (VM.get(), LIB.get()) else { return };
    let Ok(mut env) = vm.attach_current_thread_as_daemon() else { return };
    let sent = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
        let s = env.new_string(v.to_string())?;
        env.call_method(lib, "told", "(Ljava/lang/String;)V", &[JValue::Object(&s)])?;
        Ok(())
    });
    if sent.is_err() {
        let _ = env.exception_clear();
    }
}

/// One of Kotlin's own functions on the room's object: a string in, a string back.
fn kotlin(name: &str, words: &str) -> Option<String> {
    let (vm, lib) = (VM.get()?, LIB.get()?);
    let mut env = vm.attach_current_thread_as_daemon().ok()?;
    let back = env.with_local_frame(8, |env| -> jni::errors::Result<Option<String>> {
        let s = env.new_string(words)?;
        let r = env.call_method(lib, name, "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&s)])?.l()?;
        if r.is_null() {
            return Ok(None);
        }
        Ok(Some(env.get_string(&JString::from(r))?.into()))
    });
    if back.is_err() {
        let _ = env.exception_clear();
    }
    back.ok().flatten()
}

/// A secret as it's kept: sealed with a key that never leaves the phone's keystore.
pub fn seal(secret: &str) -> Result<String, String> {
    kotlin("seal", secret).ok_or_else(|| "Android's keystore couldn't encrypt it. Try again.".into())
}

pub fn unseal(sealed: &str) -> Option<String> {
    kotlin("unseal", sealed)
}

/// Java's machine and Android's context, for the libraries that ask Android something.
pub fn android<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> T) -> Option<T> {
    let (vm, c) = (VM.get()?, CONTEXT.get()?);
    let mut env = vm.attach_current_thread_as_daemon().ok()?;
    Some(f(&mut env, c.as_obj()))
}

pub fn vm() -> Option<&'static JavaVM> {
    VM.get()
}

pub fn context() -> Option<&'static GlobalRef> {
    CONTEXT.get()
}

#[cfg(target_os = "android")]
pub fn log(level: c_int, words: &str) {
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(level: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    if let Ok(w) = CString::new(words.replace('\0', "")) {
        // SAFETY: both strings end in a zero and live through the call
        unsafe { __android_log_write(level, c"tubcal".as_ptr(), w.as_ptr()) };
    }
}

#[cfg(not(target_os = "android"))]
pub fn log(_: c_int, words: &str) {
    let _ = (CString::new(words), std::mem::size_of::<c_char>());
    eprintln!("{words}");
}

/// A field as text, whole number, yes or no.
pub fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

pub fn n(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).unwrap_or(0)
}

pub fn yes(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// A film's subtitles as files, yours and English ones first.
pub fn captions(all: Vec<crate::backend::MovieSubtitle>, lang: &str) -> Vec<Value> {
    let known = |x: &str, l: &str| !l.is_empty() && x.to_ascii_lowercase().starts_with(l);
    let mut all: Vec<_> = all.into_iter().map(|c| (if known(&c.lang, lang) { 0 } else if known(&c.lang, "en") { 1 } else { 2 }, c)).collect();
    all.sort_by_key(|x| x.0);
    all.truncate(8);
    let dir = crate::local::cache_dir().join("subtitles");
    let _ = std::fs::remove_dir_all(&dir);
    let work: Vec<_> = all
        .into_iter()
        .enumerate()
        .map(|(i, (_, c))| {
            let path = dir.join(format!("{i}.srt"));
            std::thread::spawn(move || {
                let text = c.text().ok()?;
                let kind = if text.trim_start_matches('\u{feff}').trim_start().starts_with("WEBVTT") { "vtt" } else { "srt" };
                let path = path.with_extension(kind);
                crate::local::write_private(&path, text.as_bytes(), false).ok()?;
                Some(json!({ "url": path.to_string_lossy(), "label": c.label, "lang": c.lang }))
            })
        })
        .collect();
    work.into_iter().filter_map(|w| w.join().ok().flatten()).collect()
}

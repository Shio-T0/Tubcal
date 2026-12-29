//! A small, safe face on libmpv: one player, told what to do with commands and
//! properties, telling us what happens through events. The picture is drawn by
//! `render.rs` into a texture the window shows.

pub mod render;
pub mod sys;

use std::ffi::{CStr, CString, c_void};
use std::os::raw::c_char;

pub struct Mpv {
    h: *mut sys::mpv_handle,
    api: &'static sys::Api,
}

// libmpv's client API is thread-safe.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

#[derive(Debug, Clone)]
pub enum Prop {
    None,
    Flag(bool),
    Double(f64),
    Int(i64),
    Str(String),
}

#[derive(Debug, Clone)]
pub enum Event {
    Property { name: String, value: Prop },
    StartFile(i64),
    FileLoaded,
    PlaybackRestart,
    EndFile { entry: i64, reason: EndReason, error: String },
    Idle,
    Seek,
    Shutdown,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EndReason {
    Eof,
    Stop,
    Quit,
    Error,
    Redirect(Option<i64>),
    Unknown,
}

fn err_str(code: i32) -> String {
    match sys::api() {
        Ok(api) => unsafe { CStr::from_ptr((api.mpv_error_string)(code)).to_string_lossy().into_owned() },
        Err(e) => e,
    }
}

fn check(code: i32) -> Result<(), String> {
    if code < 0 { Err(err_str(code)) } else { Ok(()) }
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

impl Mpv {
    /// A player for sound alone (the podcasts). An episode is small beside a
    /// video, so all of it that fits is read ahead: a short break in the
    /// connection isn't heard.
    pub fn sound() -> Result<Mpv, String> {
        Self::start(&[
            ("vid", "no"),
            ("vo", "null"),
            ("audio-display", "no"),
            ("config", "no"),
            ("load-scripts", "no"),
            ("osc", "no"),
            ("input-default-bindings", "no"),
            ("terminal", "no"),
            ("ytdl", "no"),
            ("sid", "no"),
            ("keep-open", "no"),
            ("idle", "yes"),
            ("audio-client-name", "Tubcal"),
            ("title", "Tubcal"),
            ("cache", "yes"),
            ("demuxer-max-bytes", "150MiB"),
            ("demuxer-max-back-bytes", "50MiB"),
            ("network-timeout", "30"),
            ("save-position-on-quit", "no"),
            ("resume-playback", "no"),
        ])
    }

    pub fn new() -> Result<Mpv, String> {
        let verbose = std::env::var("TUBCAL_MPV_LOG").is_ok_and(|v| v == "1");
        let hwdec = std::env::var("TUBCAL_HWDEC").unwrap_or_else(|_| "auto-safe".into());
        Self::start(&[
            ("vo", "libmpv"),
            ("config", "no"),            // not the user's mpv.conf: its scripts would draw on our picture
            ("load-scripts", "no"),
            ("osc", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("terminal", if verbose { "yes" } else { "no" }),
            ("msg-level", if verbose { "all=v" } else { "all=warn" }),
            ("ytdl", "no"),
            ("hwdec", hwdec.as_str()),
            ("keep-open", "no"),
            ("idle", "yes"),
            ("audio-client-name", "Tubcal"),
            ("title", "Tubcal"),
            // read ahead as far as 200 MiB goes (minutes of 1080p), keep some
            // behind for seeking back
            ("cache", "yes"),
            ("demuxer-max-bytes", "200MiB"),
            ("demuxer-max-back-bytes", "60MiB"),
            ("demuxer-readahead-secs", "90"),
            // start, and go on after a stop, only with 3 s in hand: one wait
            // instead of a stutter every second on a slow connection
            ("cache-pause-initial", "yes"),
            ("cache-pause-wait", "3"),
            // an HLS segment that fails is asked for again; ffmpeg's own
            // default gives up after a few tries and skips it (a 4 s jump)
            ("demuxer-lavf-o", "seg_max_retry=5"),
            ("network-timeout", "25"),
            ("osd-level", "0"),
            ("sub-auto", "no"),
            ("save-position-on-quit", "no"),
            ("resume-playback", "no"),
            ("video-sync", "audio"),
        ])
    }

    fn start(opts: &[(&str, &str)]) -> Result<Mpv, String> {
        // mpv refuses to run unless numbers are formatted the C way
        #[cfg(unix)]
        unsafe {
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
        }
        let api = sys::api()?;
        let h = unsafe { (api.mpv_create)() };
        if h.is_null() {
            return Err("mpv couldn't start".into());
        }
        let m = Mpv { h, api };
        for (k, v) in opts {
            let (k, v) = (cstr(k), cstr(v));
            unsafe { (m.api.mpv_set_option_string)(m.h, k.as_ptr(), v.as_ptr()) };
        }
        check(unsafe { (m.api.mpv_initialize)(m.h) })?;
        Ok(m)
    }

    /// A command, as mpv's input.conf would write it.
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        check(unsafe { (self.api.mpv_command)(self.h, ptrs.as_mut_ptr()) })
    }

    /// Replace leaves one playlist entry, even while the file is still opening.
    /// Its ID distinguishes queued events from a previous load of the same URL.
    pub fn load(&self, url: &str) -> Result<i64, String> {
        self.command(&["loadfile", url, "replace"])?;
        let mut id = 0i64;
        check(unsafe {
            (self.api.mpv_get_property)(self.h, c"playlist/0/id".as_ptr(), sys::FORMAT_INT64, &mut id as *mut i64 as *mut c_void)
        })?;
        Ok(id)
    }

    pub fn set_str(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (cstr(name), cstr(value));
        check(unsafe { (self.api.mpv_set_property_string)(self.h, n.as_ptr(), v.as_ptr()) })
    }

    pub fn set_f64(&self, name: &str, mut value: f64) -> Result<(), String> {
        let n = cstr(name);
        check(unsafe {
            (self.api.mpv_set_property)(self.h, n.as_ptr(), sys::FORMAT_DOUBLE, &mut value as *mut f64 as *mut c_void)
        })
    }

    pub fn set_flag(&self, name: &str, value: bool) -> Result<(), String> {
        let n = cstr(name);
        let mut v: i32 = value as i32;
        check(unsafe { (self.api.mpv_set_property)(self.h, n.as_ptr(), sys::FORMAT_FLAG, &mut v as *mut i32 as *mut c_void) })
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let n = cstr(name);
        let mut v: f64 = 0.0;
        let r = unsafe { (self.api.mpv_get_property)(self.h, n.as_ptr(), sys::FORMAT_DOUBLE, &mut v as *mut f64 as *mut c_void) };
        (r >= 0).then_some(v)
    }

    pub fn get_str(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        let p = unsafe { (self.api.mpv_get_property_string)(self.h, n.as_ptr()) };
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() };
        unsafe { (self.api.mpv_free)(p as *mut c_void) };
        Some(s)
    }

    /// Not for one key of a filter's metadata: mpv before 0.39 (the Mac's is 0.36)
    /// goes through a null pointer for it once something plays. Watch all of it.
    pub fn observe(&self, id: u64, name: &str, format: PropFormat) {
        debug_assert!(
            !["af-metadata/", "vf-metadata/"].iter().any(|m| name.strip_prefix(m).is_some_and(|rest| rest.contains('/'))),
            "{name} ends the program with an older mpv"
        );
        let n = cstr(name);
        let f = match format {
            PropFormat::Flag => sys::FORMAT_FLAG,
            PropFormat::Double => sys::FORMAT_DOUBLE,
            PropFormat::Int => sys::FORMAT_INT64,
            PropFormat::Str => sys::FORMAT_STRING,
            PropFormat::None => sys::FORMAT_NONE,
        };
        unsafe { (self.api.mpv_observe_property)(self.h, id, n.as_ptr(), f) };
    }

    /// Wait up to `timeout` seconds (-1: forever) for the next event.
    pub fn wait(&self, timeout: f64) -> Option<Event> {
        let ev = unsafe { &*(self.api.mpv_wait_event)(self.h, timeout) };
        use sys::*;
        let out = match ev.event_id {
            EVENT_NONE => return None,
            EVENT_SHUTDOWN => Event::Shutdown,
            EVENT_START_FILE => {
                let start = unsafe { &*(ev.data as *const mpv_event_start_file) };
                Event::StartFile(start.playlist_entry_id)
            }
            EVENT_FILE_LOADED => Event::FileLoaded,
            EVENT_PLAYBACK_RESTART => Event::PlaybackRestart,
            EVENT_IDLE => Event::Idle,
            EVENT_SEEK => Event::Seek,
            EVENT_END_FILE => {
                let ef = unsafe { &*(ev.data as *const mpv_event_end_file) };
                let reason = match ef.reason {
                    END_EOF => EndReason::Eof,
                    END_STOP => EndReason::Stop,
                    END_QUIT => EndReason::Quit,
                    END_ERROR => EndReason::Error,
                    END_REDIRECT => {
                        EndReason::Redirect((ef.playlist_insert_num_entries > 0).then_some(ef.playlist_insert_id))
                    }
                    _ => EndReason::Unknown,
                };
                let error = if ef.error < 0 { err_str(ef.error) } else { String::new() };
                Event::EndFile { entry: ef.playlist_entry_id, reason, error }
            }
            EVENT_PROPERTY_CHANGE => {
                let p = unsafe { &*(ev.data as *const mpv_event_property) };
                let name = unsafe { CStr::from_ptr(p.name).to_string_lossy().into_owned() };
                let value = unsafe {
                    if p.data.is_null() {
                        Prop::None
                    } else {
                        match p.format {
                            FORMAT_FLAG => Prop::Flag(*(p.data as *const i32) != 0),
                            FORMAT_DOUBLE => Prop::Double(*(p.data as *const f64)),
                            FORMAT_INT64 => Prop::Int(*(p.data as *const i64)),
                            FORMAT_STRING => {
                                let s = *(p.data as *const *const c_char);
                                if s.is_null() { Prop::None } else { Prop::Str(CStr::from_ptr(s).to_string_lossy().into_owned()) }
                            }
                            _ => Prop::None,
                        }
                    }
                };
                Event::Property { name, value }
            }
            _ => Event::Other,
        };
        Some(out)
    }

    pub fn wakeup(&self) {
        unsafe { (self.api.mpv_wakeup)(self.h) };
    }
}

#[derive(Clone, Copy)]
pub enum PropFormat {
    Flag,
    Double,
    Int,
    Str,
    #[allow(dead_code)]
    None,
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe { (self.api.mpv_terminate_destroy)(self.h) };
    }
}

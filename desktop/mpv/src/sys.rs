//! libmpv's C interface, the part Tubcal uses. The library isn't linked: it
//! comes with a module, so it's opened by path the first time something plays,
//! from the folder `look_in` names, else the computer's own copy.
#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub enum mpv_handle {}
pub enum mpv_render_context {}

pub const FORMAT_NONE: c_int = 0;
pub const FORMAT_STRING: c_int = 1;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;

pub const EVENT_NONE: c_int = 0;
pub const EVENT_SHUTDOWN: c_int = 1;
pub const EVENT_START_FILE: c_int = 6;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_FILE_LOADED: c_int = 8;
pub const EVENT_IDLE: c_int = 11;
pub const EVENT_SEEK: c_int = 20;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;
pub const EVENT_PROPERTY_CHANGE: c_int = 22;

pub const END_EOF: c_int = 0;
pub const END_STOP: c_int = 2;
pub const END_QUIT: c_int = 3;
pub const END_ERROR: c_int = 4;
pub const END_REDIRECT: c_int = 5;

pub const RENDER_INVALID: c_int = 0;
pub const RENDER_API_TYPE: c_int = 1;
pub const RENDER_OPENGL_INIT_PARAMS: c_int = 2;
pub const RENDER_OPENGL_FBO: c_int = 3;
pub const RENDER_FLIP_Y: c_int = 4;
pub const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_start_file {
    pub playlist_entry_id: i64,
}

#[repr(C)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
pub struct mpv_opengl_init_params {
    pub get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

#[repr(C)]
pub struct mpv_render_param {
    pub type_: c_int,
    pub data: *mut c_void,
}

pub type UpdateFn = Option<unsafe extern "C" fn(*mut c_void)>;

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// Every function, looked up once.
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }
        impl Api {
            unsafe fn from(lib: &'static libloading::Library) -> Result<Api, String> {
                Ok(Api {
                    $($name: *unsafe { lib.get(concat!(stringify!($name), "\0").as_bytes()) }.map_err(|e| e.to_string())?,)*
                })
            }
        }
    };
}

api! {
    mpv_create: fn() -> *mut mpv_handle;
    mpv_initialize: fn(*mut mpv_handle) -> c_int;
    mpv_set_option_string: fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int;
    mpv_command: fn(*mut mpv_handle, *mut *const c_char) -> c_int;
    mpv_get_property: fn(*mut mpv_handle, *const c_char, c_int, *mut c_void) -> c_int;
    mpv_get_property_string: fn(*mut mpv_handle, *const c_char) -> *mut c_char;
    mpv_set_property: fn(*mut mpv_handle, *const c_char, c_int, *mut c_void) -> c_int;
    mpv_set_property_string: fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int;
    mpv_free: fn(*mut c_void);
    mpv_observe_property: fn(*mut mpv_handle, u64, *const c_char, c_int) -> c_int;
    mpv_wait_event: fn(*mut mpv_handle, f64) -> *mut mpv_event;
    mpv_wakeup: fn(*mut mpv_handle);
    mpv_terminate_destroy: fn(*mut mpv_handle);
    mpv_error_string: fn(c_int) -> *const c_char;
    mpv_render_context_create: fn(*mut *mut mpv_render_context, *mut mpv_handle, *mut mpv_render_param) -> c_int;
    mpv_render_context_set_update_callback: fn(*mut mpv_render_context, UpdateFn, *mut c_void);
    mpv_render_context_update: fn(*mut mpv_render_context) -> u64;
    mpv_render_context_render: fn(*mut mpv_render_context, *mut mpv_render_param) -> c_int;
    mpv_render_context_report_swap: fn(*mut mpv_render_context);
    mpv_render_context_free: fn(*mut mpv_render_context);
}

static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// The folder a release's own libmpv is in. Before the first use.
pub fn look_in(folder: PathBuf) {
    *FOLDER.lock().unwrap() = Some(folder);
}

fn names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.dylib", "libmpv.2.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so"]
    }
}

/// libmpv, opened at the first call. It stays open as long as the app runs.
pub fn api() -> Result<&'static Api, String> {
    API.get_or_init(|| {
        let folder = FOLDER.lock().unwrap().clone();
        let own = folder.iter().flat_map(|f| names().iter().map(move |n| f.join(n))).filter(|p| p.is_file());
        let mut trouble = String::from("no libmpv on this computer");
        for path in own.chain(names().iter().map(PathBuf::from)) {
            match unsafe { libloading::Library::new(&path) } {
                Ok(lib) => return unsafe { Api::from(Box::leak(Box::new(lib))) },
                Err(e) => trouble = e.to_string(),
            }
        }
        Err(trouble)
    })
    .as_ref()
    .map_err(String::clone)
}

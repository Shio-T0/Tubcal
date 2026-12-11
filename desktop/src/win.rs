//! What only Windows needs: one Tubcal at a time, a server that can't outlive the
//! app, and fonts every Windows has.

use crate::{AppWindow, Theme};
use slint::ComponentHandle;
use std::os::windows::io::AsRawHandle;
use std::process::Child;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};

/// CREATE_NO_WINDOW: a console program (Python, yt-dlp) runs without a window,
/// and so does every console program it starts in turn.
pub const NO_WINDOW: u32 = 0x0800_0000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// True when Tubcal already runs for this user: that window comes forward and this
/// one should quit. Two would share one server, and the first to close would take
/// it from the other.
pub fn another_instance() -> bool {
    let name = wide("Local\\Tubcal.desktop");
    // held until this process ends
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if mutex.is_null() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return false;
    }
    unsafe { CloseHandle(mutex) };
    let title = wide("Tubcal");
    let window = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    if !window.is_null() {
        unsafe {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
    }
    true
}

struct Job(HANDLE);
// a kernel handle, used from any thread
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

/// A job object that ends every process in it when its last handle closes, which
/// Windows does when this app ends, however it ends.
fn job() -> Option<HANDLE> {
    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const std::ffi::c_void,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set == 0 {
            CloseHandle(job);
            return None;
        }
        Some(Job(job))
    })
    .as_ref()
    .map(|j| j.0)
}

/// `child`, and whatever it starts, ends with this app.
pub fn keep_with_app(child: &Child) {
    if let Some(job) = job() {
        unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) };
    }
}

/// End every process the app started.
pub fn end_children() {
    if let Some(job) = job() {
        unsafe { TerminateJobObject(job, 1) };
    }
}

/// The interface asks for Noto's CJK fonts, which Windows doesn't have. Segoe UI
/// and Georgia are on every Windows; Japanese falls back to the system's own fonts.
pub fn fonts(window: &AppWindow) {
    let theme = window.global::<Theme>();
    theme.set_sans("Segoe UI".into());
    theme.set_serif("Georgia".into());
}

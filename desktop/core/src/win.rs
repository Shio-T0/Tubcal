//! Single instance and Windows fonts.
use crate::{AppWindow, Theme};
use slint::ComponentHandle;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Started by a Tubcal that's closing (modules.rs `restart_now`): let it end.
fn after_the_last() {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    let Some(pid) = std::env::var("TUBCAL_AFTER").ok().and_then(|p| p.parse().ok()) else { return };
    unsafe {
        let last = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !last.is_null() {
            WaitForSingleObject(last, 15_000);
            CloseHandle(last);
        }
    }
}

/// True when Tubcal already runs for this user: that window comes forward and this
/// one should quit.
pub fn another_instance() -> bool {
    after_the_last();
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

/// The interface asks for Noto's CJK fonts, which Windows doesn't have. Segoe UI
/// and Georgia are on every Windows; Japanese falls back to the system's own fonts.
pub fn fonts(window: &AppWindow) {
    let theme = window.global::<Theme>();
    theme.set_sans("Segoe UI".into());
    theme.set_serif("Georgia".into());
}

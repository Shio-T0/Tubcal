//! The rest of the computer: notices, where downloads go, and which files are
//! better not opened from here.

use crate::toast;
use std::path::{Path, PathBuf};

/// Files that run code when opened: saved, never opened from here.
pub fn runs_code(name: &str) -> bool {
    let low = name.trim_end_matches(|c: char| c == '.' || c.is_whitespace()).to_ascii_lowercase();
    [
        ".exe", ".bat", ".cmd", ".com", ".msi", ".scr", ".ps1", ".vbs", ".js", ".jse", ".wsf", ".hta", ".lnk", ".jar", ".sh", ".desktop", ".appimage", ".run", ".py", ".pl", ".reg", ".iso",
        ".dmg", ".app", ".deb", ".rpm", ".docm", ".xlsm", ".pptm", ".svg", ".html", ".htm", ".xhtml",
        ".command", ".scpt", ".pkg", ".url", ".website", ".webloc", ".shortcut", ".application", ".gadget", ".cpl", ".msc", ".msix", ".msp",
        ".vbe", ".ws", ".wsh", ".sct", ".psm1", ".psd1", ".bash", ".zsh", ".fish", ".svgz", ".mht", ".mhtml",
    ]
    .iter()
    .any(|e| low.ends_with(e))
}

pub fn downloads() -> PathBuf {
    let home = crate::local::home();
    let d = home.join("Downloads");
    if d.is_dir() { d } else { home }
}

/// Hands a file to whatever opens its kind.
pub fn open_file(path: &Path) {
    if open::that_detached(path).is_err() {
        toast::bad("Nothing on this computer opens that kind of file.");
    }
}

/// A notice from the desktop. `icon` is a name from the system's own icons.
#[cfg(not(windows))]
pub fn notice(icon: &str, title: &str, body: &str) {
    let one_line = |t: &str| t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>();
    // the body may be read as markup by the desktop that shows it
    let (title, body) = (one_line(title), one_line(body).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
    let icon = icon.to_string();
    std::thread::spawn(move || {
        let mut cmd = if cfg!(target_os = "macos") {
            // the words go in as arguments, never into the script
            let body = body.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
            let mut c = std::process::Command::new("osascript");
            c.args(["-e", "on run argv", "-e", "display notification (item 2 of argv) with title (item 1 of argv)", "-e", "end run", "--", &title, &body]);
            c
        } else {
            let mut c = std::process::Command::new("notify-send");
            c.args(["-a", "Tubcal", "-i", &icon, "--", &title, &body]);
            c
        };
        let _ = cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    });
}

#[cfg(windows)]
pub fn notice(_icon: &str, title: &str, body: &str) {
    toast::say(&if body.is_empty() { title.to_string() } else { format!("{title}: {body}") });
}

/// Whether the window is the one you're using.
pub fn in_front() -> bool {
    // a test's window is never in front: it stays out of the way
    #[cfg(debug_assertions)]
    if std::env::var_os("TUBCAL_DRIVE_FRONT").is_some() {
        return true;
    }
    use slint::ComponentHandle;
    let w = crate::ui().window();
    !w.is_minimized() && slint::private_unstable_api::re_exports::WindowInner::from_pub(w).active()
}

#[cfg(test)]
mod tests {
    #[test]
    fn files_that_run_code_are_save_only() {
        for name in ["notes.Cmd. ", "invoice.pdf.url", "shortcut.desktop", "setup.command", "image.svgz"] {
            assert!(super::runs_code(name), "{name}");
        }
        assert!(!super::runs_code("résumé.pdf"));
    }
}

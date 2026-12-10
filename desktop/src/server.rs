//! The Tubcal server this app shows. It's usually running already (the
//! launcher starts it); if not, the app starts it, the way the launcher would,
//! and stops it again on the way out only if the app started it itself.

use crate::api::api;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static OURS: Mutex<Option<Child>> = Mutex::new(None);

pub fn port() -> u16 {
    std::env::var("TUBCAL_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5000)
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

/// The checkout this app belongs to: `TUBCAL_REPO`, else the folder above the
/// app's own source (a build from the repository).
fn repo() -> Option<PathBuf> {
    let candidates = [
        std::env::var_os("TUBCAL_REPO").map(PathBuf::from),
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")),
        Some(crate::local::home().join(".local/share/tubcal/app")),
    ];
    candidates.into_iter().flatten().find(|d| d.join("main.py").is_file() && d.join("server").is_dir())
}

fn wait_for(secs: u64, note: &dyn Fn(&str)) -> bool {
    let start = Instant::now();
    let mut said = false;
    while start.elapsed() < Duration::from_secs(secs) {
        if api().health().is_some() {
            return true;
        }
        if !said && start.elapsed() > Duration::from_secs(6) {
            note("Still starting. The first start after an update takes longer.");
            said = true;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    false
}

/// Make sure the server answers. `note` says what's happening meanwhile.
pub fn ensure(note: &dyn Fn(&str)) -> Result<(), String> {
    if api().health().is_some() {
        return Ok(());
    }
    if let Some(launcher) = on_path("tubcal") {
        note("Starting the Tubcal server…");
        let _ = Command::new(launcher).arg("start").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if wait_for(60, note) {
            return Ok(());
        }
    }
    let Some(dir) = repo() else {
        return Err("The Tubcal server isn't running, and this app can't find it to start it. Start it with `tubcal start`.".into());
    };
    note("Starting the Tubcal server…");
    let log_dir = crate::local::state_dir();
    let _ = std::fs::create_dir_all(&log_dir);
    let log = std::fs::File::create(log_dir.join("desktop-server.log")).map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let venv = dir.join(if cfg!(windows) { ".venv/Scripts/python.exe" } else { ".venv/bin/python" });
    let mut cmd = if venv.is_file() {
        let mut c = Command::new(venv);
        c.arg("main.py");
        c
    } else if let Some(uv) = on_path("uv") {
        let mut c = Command::new(uv);
        c.args(["run", "python", "main.py"]);
        c
    } else {
        return Err("The Tubcal server isn't running, and uv isn't installed to start it.".into());
    };
    cmd.current_dir(&dir).env("TUBCAL_PORT", port().to_string()).stdin(Stdio::null()).stdout(log).stderr(err);
    let child = cmd.spawn().map_err(|e| format!("The Tubcal server wouldn't start ({e})."))?;
    *OURS.lock().unwrap() = Some(child);
    if wait_for(90, note) {
        Ok(())
    } else {
        stop();
        Err(format!("The Tubcal server didn't answer. Its log is in {}.", log_dir.join("desktop-server.log").display()))
    }
}

/// Stop the server, if this app started it.
pub fn stop() {
    let Some(mut child) = OURS.lock().unwrap().take() else { return };
    #[cfg(unix)]
    unsafe {
        libc::kill(child.id() as i32, libc::SIGTERM);
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

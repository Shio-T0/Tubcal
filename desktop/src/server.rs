//! The Tubcal server this app shows. It's usually running already (the
//! launcher starts it); if not, the app starts it, the way the launcher would,
//! and stops it again on the way out only if the app started it itself.
//!
//! The Windows install carries a server of its own beside the app (made by
//! windows/bundle.py): `backend\` (the server's code), `python\` (its own Python)
//! and `bin\` (yt-dlp, and Node for yt-dlp's YouTube challenges). That server keeps
//! its data in %APPDATA%\Tubcal\data, runs without a console window, and closes
//! with the app (win.rs: a job object Windows closes when the app ends).

use crate::api::api;
use std::path::{Path, PathBuf};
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

const PYTHON: &str = if cfg!(windows) { "python/python.exe" } else { "python/bin/python3" };

/// The folder of an install that carries its own server (the Windows one).
fn bundle() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    (dir.join("backend/main.py").is_file() && dir.join(PYTHON).is_file()).then_some(dir)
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

fn log_file() -> Result<(std::fs::File, std::fs::File, PathBuf), String> {
    let dir = crate::local::state_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("desktop-server.log");
    let log = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    Ok((log, err, path))
}

/// Start `cmd` as our server and wait for it to answer.
fn run(mut cmd: Command, log_path: &Path, note: &dyn Fn(&str)) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::win::NO_WINDOW);
    }
    let child = cmd.spawn().map_err(|e| format!("The Tubcal server wouldn't start ({e})."))?;
    #[cfg(windows)]
    crate::win::keep_with_app(&child);
    *OURS.lock().unwrap() = Some(child);
    if wait_for(90, note) {
        Ok(())
    } else {
        stop();
        Err(format!("The Tubcal server didn't answer. Its log is in {}.", log_path.display()))
    }
}

/// Make sure the server answers. `note` says what's happening meanwhile.
pub fn ensure(note: &dyn Fn(&str)) -> Result<(), String> {
    if api().health().is_some() {
        return Ok(());
    }
    if let Some(dir) = bundle() {
        return start_bundled(&dir, note);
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
    let (log, err, log_path) = log_file()?;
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
    run(cmd, &log_path, note)
}

/// The server an install carries. Its own `.env` says which rooms it has.
fn start_bundled(dir: &Path, note: &dyn Fn(&str)) -> Result<(), String> {
    let data = crate::local::state_dir().join("data");
    std::fs::create_dir_all(&data).map_err(|e| format!("Tubcal can't keep its data in {} ({e}).", data.display()))?;
    let (log, err, log_path) = log_file()?;
    // its own tools come first; the rest of PATH stays for whatever else it calls
    let mut paths = vec![dir.join("bin")];
    paths.extend(std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default());
    let path = std::env::join_paths(paths).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(dir.join(PYTHON));
    // UTF-8 whatever the system's code page; no PYTHON* variables or user packages
    // from this computer reach the server's own Python
    cmd.args(["-X", "utf8", "-E", "-s", "main.py"])
        .current_dir(dir.join("backend"))
        .env("TUBCAL_PORT", port().to_string())
        .env("TUBCAL_DATA_DIR", &data)
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err);
    run(cmd, &log_path, note)?;
    refresh_ytdlp(dir);
    Ok(())
}

/// YouTube changes often and yt-dlp follows it, so the copy an install carries
/// updates itself (`yt-dlp -U`, which checks the release's signature) at most once
/// a day, in the background.
fn refresh_ytdlp(dir: &Path) {
    let exe = dir.join("bin").join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
    let stamp = crate::local::state_dir().join("yt-dlp.checked");
    let fresh = std::fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < Duration::from_secs(20 * 3600)));
    if fresh || !exe.is_file() {
        return;
    }
    std::thread::spawn(move || {
        let mut cmd = Command::new(&exe);
        cmd.arg("-U").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(crate::win::NO_WINDOW);
        }
        let Ok(mut child) = cmd.spawn() else { return };
        #[cfg(windows)]
        crate::win::keep_with_app(&child);
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() {
                        let _ = std::fs::write(&stamp, b"");
                    }
                    return;
                }
                Ok(None) if start.elapsed() < Duration::from_secs(300) => std::thread::sleep(Duration::from_millis(500)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
            }
        }
    });
}

/// Whether this app started the server it shows.
pub fn ours() -> bool {
    OURS.lock().unwrap().is_some()
}

/// Stop the server, if this app started it.
pub fn stop() {
    let Some(mut child) = OURS.lock().unwrap().take() else { return };
    // Windows has no polite way to ask a windowless process to stop; SQLite keeps
    // the database whole either way, and whatever the server started goes with it
    #[cfg(windows)]
    {
        crate::win::end_children();
        let _ = child.kill();
        let _ = child.wait();
    }
    #[cfg(unix)]
    {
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
}

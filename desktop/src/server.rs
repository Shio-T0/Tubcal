//! The Tubcal server this app shows. It's usually running already (the
//! launcher starts it); if not, the app starts it, the way the launcher would,
//! and stops it again on the way out only if the app started it itself.
//!
//! A release (Windows' installer, the Mac's .pkg, the Linux AppImage) carries a
//! server of its own beside the app, made by bundle.py: `backend/` (the server's
//! code), `python/` (its own Python) and `bin/` (yt-dlp, and Node for yt-dlp's
//! YouTube challenges). That server keeps its data in the app's own folder
//! (local::state_dir()/data: %APPDATA%\Tubcal\data, ~/Library/Application
//! Support/Tubcal/data, ~/.local/state/tubcal/data) and closes with the app: on
//! Windows through a job object (win.rs), elsewhere it watches for the app to go
//! (TUBCAL_PARENT, main.py). On a Mac and in an AppImage the program's folder can't
//! be written to, so yt-dlp updates itself in a copy of its own (ytdlp_dir()).
//! On Linux a Tubcal installed with install.sh (the `tubcal` launcher) is the
//! user's own server, with their data, so it comes before the one the AppImage
//! carries.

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

/// The folder of an install that carries its own server (a release).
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
    let bundled = bundle();
    if bundled.is_none() || cfg!(unix) {
        if let Some(launcher) = on_path("tubcal") {
            note("Starting the Tubcal server…");
            let started = Command::new(launcher)
                .arg("start")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            // a launcher that failed leaves the release's own server to start at once
            if (started || bundled.is_none()) && wait_for(60, note) {
                return Ok(());
            }
        }
    }
    if let Some(dir) = bundled {
        return start_bundled(&dir, note);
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
    // its own tools come first (yt-dlp's copy that updates, where there is one);
    // the rest of PATH stays for whatever else it calls
    let ytdlp = ytdlp_dir(dir);
    let mut paths = vec![ytdlp.clone(), dir.join("bin")];
    paths.dedup();
    paths.extend(std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default());
    let path = std::env::join_paths(paths).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(dir.join(PYTHON));
    // UTF-8 whatever the system's code page; no PYTHON* variables or user packages
    // from this computer reach the server's own Python
    cmd.args(["-X", "utf8", "-E", "-s"]);
    #[cfg(unix)]
    {
        // the program's folder is read-only (an AppImage) or sealed (a Mac app):
        // its Python files come compiled, nothing is written beside them, the
        // anime scraper isn't upgraded in place (a new release brings the new one),
        // and the server goes when the app does
        cmd.arg("-B").env("TUBCAL_AUTO_UPDATE", "0").env("TUBCAL_PARENT", std::process::id().to_string());
    }
    cmd.arg("main.py")
        .current_dir(dir.join("backend"))
        .env("TUBCAL_PORT", port().to_string())
        .env("TUBCAL_DATA_DIR", &data)
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err);
    run(cmd, &log_path, note)?;
    refresh_ytdlp(&ytdlp);
    Ok(())
}

const YTDLP: &str = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };

/// Where the yt-dlp the server uses lives. Windows: the install's own `bin\`, which
/// the user may write to. Elsewhere a copy in the app's folder, made from the
/// release's (and made again when a release brings a newer one than the copy has
/// updated itself to), with its yt-dlp.conf beside it.
fn ytdlp_dir(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    if cfg!(windows) || !bin.join(YTDLP).is_file() {
        return bin;
    }
    let home = crate::local::state_dir().join("yt-dlp");
    let version = |p: &Path| -> Vec<u64> {
        std::fs::read_to_string(p).unwrap_or_default().trim().split('.').map(|n| n.parse().unwrap_or(0)).collect()
    };
    let ours = version(&bin.join("yt-dlp.version"));
    let copied = home.join(YTDLP).is_file() && home.join("yt-dlp.conf").is_file();
    if copied && version(&home.join("version")) >= ours {
        return home;
    }
    let copy = || -> std::io::Result<()> {
        std::fs::create_dir_all(&home)?;
        let tmp = home.join("yt-dlp.new");
        std::fs::copy(bin.join(YTDLP), &tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&tmp, home.join(YTDLP))?;
        std::fs::copy(bin.join("yt-dlp.conf"), home.join("yt-dlp.conf"))?;
        std::fs::copy(bin.join("yt-dlp.version"), home.join("version"))?;
        // the next look at GitHub can come tomorrow
        let _ = std::fs::remove_file(crate::local::state_dir().join("yt-dlp.checked"));
        Ok(())
    };
    // the release's own copy still plays, if the copy can't be made
    if copy().is_ok() { home } else { bin }
}

/// YouTube changes often and yt-dlp follows it, so the copy an install carries
/// updates itself (`yt-dlp -U`, which checks the release's signature) at most once
/// a day, in the background.
fn refresh_ytdlp(dir: &Path) {
    let exe = dir.join(YTDLP);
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
                        note_ytdlp_version(&exe);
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

/// After `yt-dlp -U`: the version the copy is at now, so a release's older one
/// doesn't replace it.
fn note_ytdlp_version(exe: &Path) {
    if cfg!(windows) {
        return;
    }
    let Some(version_file) = exe.parent().map(|d| d.join("version")) else { return };
    let out = Command::new(exe).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output();
    if let Some(out) = out.ok().filter(|o| o.status.success()) {
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.') {
            let _ = std::fs::write(version_file, v);
        }
    }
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

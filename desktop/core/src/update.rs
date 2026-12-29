//! New versions of Tubcal, from the repository's GitHub releases, through Velopack:
//! the Windows installer's copy, the Mac's (installed from its .pkg) and the Linux
//! AppImage. Each reads its own feed in a release (releases.win.json,
//! releases.osx-arm64.json, releases.linux-x64.json: the channel it was packed for).
//!
//! Apart from the modules (modules.rs fetches the ones you pick, and the rooms read
//! their own sources), this is the one thing the app fetches from the internet. Half a minute after the start, and every six
//! hours after that, it reads GitHub's list of releases. When one is newer, its
//! package downloads in the background and goes in when Tubcal closes, without a
//! word (or at once, when you press Restart). If Tubcal stopped before that, the
//! next start puts it in first. A copy that didn't come from a release (one built
//! from the repository) never looks. TUBCAL_UPDATES=0 turns looking off, and so does
//! the switch in Settings → About (which can still look once, when you press Look).
//! TUBCAL_UPDATE_FEED=<folder> reads a folder of packages instead of GitHub, to try
//! an update before it's released.

use crate::{Prefs, toast, ui};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use velopack::sources::{FileSource, GithubSource, UpdateSource};
use velopack::{UpdateCheck, UpdateManager, VelopackAsset};

const REPO: &str = "https://github.com/Shio-T0/Tubcal";
const FIRST: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(6 * 3600);

thread_local! {
    static TIMER: slint::Timer = slint::Timer::default();
    /// A package on disk, waiting to go in.
    static READY: RefCell<Option<VelopackAsset>> = const { RefCell::new(None) };
}
static LOOKING: AtomicBool = AtomicBool::new(false);
/// Someone pressed Look and waits for the answer, maybe of a look already under way.
static ASKED: AtomicBool = AtomicBool::new(false);

fn manager() -> Option<UpdateManager> {
    let source: Box<dyn UpdateSource> = match std::env::var_os("TUBCAL_UPDATE_FEED") {
        Some(dir) if !dir.is_empty() => Box::new(FileSource::new(dir)),
        _ => Box::new(GithubSource::new(REPO, None, false)),
    };
    UpdateManager::new_boxed(source, None, None).ok()
}

/// Whether this copy came from a release, and so can update itself.
pub fn installed() -> bool {
    manager().is_some()
}

fn off_by_env() -> bool {
    std::env::var("TUBCAL_UPDATES").is_ok_and(|v| v == "0")
}

fn note(text: &str, busy: bool) {
    let p = ui().global::<Prefs>();
    p.set_update_note(text.into());
    p.set_update_busy(busy);
}

/// Once the database opens. Call it on the interface thread.
pub fn start() {
    if off_by_env() {
        note("TUBCAL_UPDATES=0 is set, so Tubcal doesn't look.", false);
        return;
    }
    if manager().is_none() {
        note("Not installed from a release, so it can't update itself.", false);
        return;
    }
    note(&format!("You have version {}.", env!("CARGO_PKG_VERSION")), false);
    slint::Timer::single_shot(FIRST, look);
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, EVERY, look));
}

fn look() {
    if crate::settings::updates_on() {
        look_with(false);
    }
}

/// Settings → About → Look: look now, and say what came of it.
pub fn look_now() {
    if off_by_env() || manager().is_none() {
        return;
    }
    if let Some(v) = READY.with(|r| r.borrow().as_ref().map(|p| p.Version.clone())) {
        note(&format!("Tubcal {v} is downloaded and installs when you close Tubcal."), false);
        return;
    }
    look_with(true);
}

fn look_with(report: bool) {
    if READY.with(|r| r.borrow().is_some()) {
        return;
    }
    if report {
        ASKED.store(true, Ordering::Release);
        note("Looking on GitHub…", true);
    }
    if LOOKING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let found = fetch();
        LOOKING.store(false, Ordering::Release);
        let _ = slint::invoke_from_event_loop(move || {
            let report = ASKED.swap(false, Ordering::AcqRel);
            match found {
                Ok(Some(package)) => ready(package),
                Ok(None) if report => {
                    note(&format!("You have the newest version, {}.", env!("CARGO_PKG_VERSION")), false);
                }
                Err(e) if report => note(&e, false),
                _ => {}
            }
        });
    });
}

/// A newer version's package, once it's downloaded. A failure (offline, GitHub's
/// limit of 60 questions an hour) waits for the next look.
fn fetch() -> Result<Option<VelopackAsset>, String> {
    let um = manager().ok_or("This copy can't update itself.")?;
    let check = um.check_for_updates().map_err(|_| "GitHub didn't answer. Tubcal will check again later.".to_string())?;
    let UpdateCheck::UpdateAvailable(info) = check else { return Ok(None) };
    um.download_updates(&info, None).map_err(|_| "The new version couldn't be downloaded. Tubcal will try again later.".to_string())?;
    // the modules made for it, so it opens with everything there. Any that don't
    // come now come when it starts
    crate::modules::fetch_for(&info.TargetFullRelease.Version);
    Ok(Some(info.TargetFullRelease))
}

fn ready(package: VelopackAsset) {
    let version = package.Version.clone();
    READY.with(|r| *r.borrow_mut() = Some(package));
    note(&format!("Tubcal {version} is downloaded and installs when you close Tubcal."), false);
    toast::offer(&format!("Tubcal {version} is ready. It starts the next time you open Tubcal."), "Restart now", restart);
}

fn restart() {
    let (Some(package), Some(um)) = (READY.with(|r| r.borrow_mut().take()), manager()) else { return };
    for m in crate::shell::all() {
        m.shutdown();
    }
    // Velopack's updater waits for this process to end, puts the version in, and
    // opens Tubcal again; this call ends the process, unless the updater won't start
    if um.apply_updates_and_restart(&package).is_err() {
        READY.with(|r| *r.borrow_mut() = Some(package));
        toast::bad("The update couldn't start. It installs when you close Tubcal.");
    }
}

/// After the window has closed: hand a downloaded version to Velopack's updater,
/// which puts it in once this process has ended, and with `again` opens it.
/// Whether there was one.
pub fn on_exit(again: bool) -> bool {
    let (Some(package), Some(um)) = (READY.with(|r| r.borrow_mut().take()), manager()) else { return false };
    um.wait_exit_then_apply_updates(&package, true, again, Vec::<String>::new()).is_ok()
}

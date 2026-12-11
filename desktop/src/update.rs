//! Windows: new versions of Tubcal, from the repository's GitHub releases, through
//! Velopack (the installer's own updater).
//!
//! This is the one thing the app fetches from the internet itself; everything else
//! goes through the local server. Half a minute after the start, and every six
//! hours after that, it reads GitHub's list of releases. When one is newer, its
//! package downloads in the background and goes in when Tubcal closes, without a
//! word (or at once, when you press Restart). If Tubcal stopped before that, the
//! next start puts it in first. A copy that wasn't installed (run from cargo)
//! never looks. TUBCAL_UPDATES=0 turns looking off.

use crate::toast;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use velopack::sources::GithubSource;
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

fn manager() -> Option<UpdateManager> {
    UpdateManager::new(GithubSource::new(REPO, None, false), None, None).ok()
}

/// Once the server answers. Call it on the interface thread.
pub fn start() {
    if std::env::var("TUBCAL_UPDATES").is_ok_and(|v| v == "0") || manager().is_none() {
        return;
    }
    slint::Timer::single_shot(FIRST, look);
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, EVERY, look));
}

fn look() {
    if READY.with(|r| r.borrow().is_some()) || LOOKING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        let found = fetch();
        LOOKING.store(false, Ordering::Release);
        if let Some(package) = found {
            let _ = slint::invoke_from_event_loop(move || ready(package));
        }
    });
}

/// A newer version's package, once it's downloaded. Any failure (offline, GitHub's
/// limit of 60 questions an hour) waits for the next look.
fn fetch() -> Option<VelopackAsset> {
    let um = manager()?;
    let UpdateCheck::UpdateAvailable(info) = um.check_for_updates().ok()? else { return None };
    um.download_updates(&info, None).ok()?;
    Some(info.TargetFullRelease)
}

fn ready(package: VelopackAsset) {
    let version = package.Version.clone();
    READY.with(|r| *r.borrow_mut() = Some(package));
    toast::offer(&format!("Tubcal {version} is ready. It starts the next time you open Tubcal."), "Restart now", restart);
}

fn restart() {
    let (Some(package), Some(um)) = (READY.with(|r| r.borrow_mut().take()), manager()) else { return };
    crate::player::shutdown();
    crate::server::stop();
    // Velopack's updater waits for this process to end, puts the version in, and
    // opens Tubcal again; this call ends the process, unless the updater won't start
    if um.apply_updates_and_restart(&package).is_err() {
        READY.with(|r| *r.borrow_mut() = Some(package));
        toast::bad("The update didn't start. It goes in when Tubcal closes.");
        // the server again, as it was
        std::thread::spawn(|| {
            let _ = crate::server::ensure(&|_| {});
        });
    }
}

/// After the window has closed: hand a downloaded version to Velopack's updater,
/// which puts it in once this process has ended.
pub fn on_exit() {
    let (Some(package), Some(um)) = (READY.with(|r| r.borrow_mut().take()), manager()) else { return };
    let _ = um.wait_exit_then_apply_updates(&package, true, false, Vec::<String>::new());
}

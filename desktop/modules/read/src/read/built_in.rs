//! The Sumidoku server that's part of this room. Nothing listens on the network: a
//! question goes straight to its router, so there's no address, and with nobody else able
//! to ask, no name and password either. It starts at the first question and runs until
//! Tubcal closes. `sumidoku` and `shops` ask it.
//!
//! `state/sumidoku` (0700) has its database, its sources and their sign-ins; downloads
//! are with Tubcal's data (on the phone in the same folder), covers in `cache/sumidoku`.
//! It uses the SQLite that's in the core.

use crate::local;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, header};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{File, TryLockError};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use sumidoku_server::config::Config;
use tokio::runtime::Runtime;
use tower::ServiceExt;

/// A source may take its time; the server gives up on one before this.
const WAIT: Duration = Duration::from_secs(120);

struct Running {
    runtime: Runtime,
    app: Router,
    /// Held while Tubcal runs: two servers on one folder would undo each other's work.
    _alone: File,
}

static RUNNING: OnceLock<Running> = OnceLock::new();
static STARTING: Mutex<()> = Mutex::new(());

pub fn folder() -> PathBuf {
    local::state_dir().join("sumidoku")
}

#[cfg(phone)]
fn downloads() -> PathBuf {
    folder().join("downloads")
}

#[cfg(not(phone))]
fn downloads() -> PathBuf {
    crate::api::data_dir().join("sumidoku")
}

/// Whether it was ever asked for. What Tubcal does by itself doesn't start it before.
pub fn used() -> bool {
    RUNNING.get().is_some() || folder().join("sumidoku.db").is_file()
}

/// What its books' keys say of it: every device's own server has another.
pub fn tag() -> &'static str {
    static TAG: OnceLock<String> = OnceLock::new();
    TAG.get_or_init(|| {
        let kept = std::fs::read_to_string(folder().join("tag")).unwrap_or_default();
        if kept.len() == 8 && kept.bytes().all(|b| b.is_ascii_hexdigit()) {
            return kept;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        Sha256::digest(format!("{now} {} {}", std::process::id(), folder().display())).iter().take(4).map(|b| format!("{b:02x}")).collect()
    })
}

/// A folder nobody else on this computer can look into, from the moment it's there.
fn own(dir: &std::path::Path) -> std::io::Result<()> {
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(dir)?.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn start() -> Result<Running, String> {
    let dir = folder();
    let trouble = |e: std::io::Error| format!("Sumidoku's folder can't be written to: {e}");
    // first of all: it has the names and passwords for the sources
    own(&dir).map_err(|e| format!("Sumidoku's folder can't be kept private: {e}"))?;
    for d in [downloads(), local::cache_dir().join("sumidoku")] {
        std::fs::create_dir_all(&d).map_err(trouble)?;
        // the downloads may be on a disk that has no such thing
        let _ = own(&d);
    }
    let alone = File::create(dir.join("in-use")).map_err(trouble)?;
    // Android has no such locks, and no second Tubcal
    if let Err(TryLockError::WouldBlock) = alone.try_lock() {
        return Err("Another Tubcal is using Sumidoku. Close that one first.".into());
    }
    local::write_private(&dir.join("tag"), tag().as_bytes(), true).map_err(trouble)?;
    let new = !dir.join("sumidoku.db").exists();
    // the address of a database is read as a URL's
    let name = dir.join("sumidoku.db").to_str().ok_or("Sumidoku can't use a folder with this name.")?.replace('%', "%25").replace('?', "%3F");
    let phone = cfg!(phone);
    let config = Config {
        database_url: format!("sqlite://{name}?mode=rwc"),
        covers_dir: local::cache_dir().join("sumidoku"),
        downloads_dir: downloads(),
        call_concurrency: if phone { 4 } else { 8 },
        // what a source list has, once a day
        repo_refresh_interval_hours: 24,
        // files put in your folders meanwhile
        local_scan_on_startup: true,
        local_scan_secs: 3600,
        config_dir: dir,
        ..Config::default()
    };
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(if phone { 2 } else { 4 }).thread_name("sumidoku").enable_all().build().map_err(|e| e.to_string())?;
    let app = runtime.block_on(sumidoku_server::build_app(config)).map_err(|e| format!("Sumidoku couldn't be started: {e}"))?;
    let r = Running { runtime, app, _alone: alone };
    if new {
        // it comes with a source for a folder nobody chose
        let (_, all) = put(&r, "GET", "/api/v1/sources", None, "application/json", 1 << 20)?;
        for s in serde_json::from_slice::<Value>(&all).unwrap_or_default().as_array().into_iter().flatten().filter(|s| s["kind"] == "local") {
            put(&r, "DELETE", &format!("/api/v1/sources/{}", s["id"]), None, "application/json", 1 << 16)?;
        }
    }
    Ok(r)
}

fn running() -> Result<&'static Running, String> {
    if let Some(r) = RUNNING.get() {
        return Ok(r);
    }
    let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    match RUNNING.get() {
        Some(r) => Ok(r),
        None => start().map(|r| RUNNING.get_or_init(|| r)),
    }
}

/// Ask it, and wait for the whole answer: its status and at most `max` bytes. Never from
/// the interface's thread.
pub fn ask(method: &str, path: &str, body: Option<&Value>, accept: &str, max: u64) -> Result<(u16, Vec<u8>), String> {
    catch_unwind(AssertUnwindSafe(|| put(running()?, method, path, body, accept, max))).unwrap_or_else(|_| Err("Sumidoku stopped halfway.".into()))
}

fn put(s: &Running, method: &str, path: &str, body: Option<&Value>, accept: &str, max: u64) -> Result<(u16, Vec<u8>), String> {
    let mut r = Request::builder().method(method).uri(path).header(header::ACCEPT, accept);
    if body.is_some() {
        r = r.header(header::CONTENT_TYPE, "application/json");
    }
    let r = r.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string()))).map_err(|_| "Sumidoku can't be asked that.")?;
    let app = s.app.clone();
    // the clock belongs to the runtime, so it's asked for inside it
    s.runtime.block_on(async move {
        let answered = tokio::time::timeout(WAIT, async move {
            let Ok(r) = app.oneshot(r).await;
            (r.status().as_u16(), to_bytes(r.into_body(), max as usize).await)
        });
        match answered.await {
            Ok((status, Ok(b))) => Ok((status, b.to_vec())),
            Ok(_) => Err("Sumidoku's answer is too big to read.".to_string()),
            Err(_) => Err("The source took too long to answer.".to_string()),
        }
    })
}

#[cfg(test)]
#[path = "built_in_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "stranger_tests.rs"]
mod stranger_tests;

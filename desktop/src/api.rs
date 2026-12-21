//! Shared handle to the backend embedded in this process.
use std::path::PathBuf;
use std::sync::OnceLock;
use tubcal_backend::Backend;
pub use tubcal_backend::{Get, query, seg};

static API: OnceLock<Backend> = OnceLock::new();

pub fn api() -> &'static Backend {
    API.get().expect("database open before rooms start")
}

pub fn set_p2p_disabled(disabled: bool) {
    if let Some(backend) = API.get() {
        backend.set_p2p_disabled(disabled);
    }
}

fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TUBCAL_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let installed = crate::local::state_dir().join("data");
    // Source builds used the checkout's database. A release must never
    // trust a path embedded by the build machine.
    #[cfg(debug_assertions)]
    {
        let checkout = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../data");
        if checkout.join("tubcal.db").is_file() && !installed.join("tubcal.db").is_file() {
            return checkout;
        }
    }
    installed
}

pub fn init(private: bool) -> Result<(), String> {
    if API.get().is_some() {
        return Ok(());
    }
    let exe = if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let tool = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("bin").join(exe)))
        .filter(|p| p.is_file())
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(exe))
                .find(|p| p.is_file())
        })
        .unwrap_or_default();
    let backend = Backend::open(&data_dir(), tool, private)?;
    backend.set_p2p_disabled(crate::films::store::p2p_disabled());
    if API.set(backend).is_ok() {
        #[cfg(target_os = "linux")]
        api().start_notifications();
    }
    Ok(())
}

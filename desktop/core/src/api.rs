//! The shared handle to the backend embedded in this process. Modules add what
//! they answer to it as they open.
pub use crate::backend::{Get, query, seg};
use crate::backend::Backend;
use std::path::PathBuf;
use std::sync::OnceLock;

static API: OnceLock<Backend> = OnceLock::new();

pub fn api() -> &'static Backend {
    API.get().expect("database open before rooms start")
}

/// Whether the database is open yet.
pub fn ready() -> bool {
    API.get().is_some()
}

/// The folder the database is in.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TUBCAL_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let installed = crate::local::state_dir().join("data");
    // Source builds used the checkout's database. A release must never
    // trust a path embedded by the build machine.
    #[cfg(debug_assertions)]
    {
        let checkout = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        if checkout.join("tubcal.db").is_file() && !installed.join("tubcal.db").is_file() {
            return checkout;
        }
    }
    installed
}

pub fn init(private: bool) -> Result<(), String> {
    if API.get().is_none() {
        let _ = API.set(Backend::open(&data_dir(), private)?);
    }
    Ok(())
}

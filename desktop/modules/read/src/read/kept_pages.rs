//! Where a chapter's pictures wait on disk: for two weeks, so going back a page
//! or two, or reopening a chapter, costs the site nothing.

use crate::local::cache_dir;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const DISK_DAYS: u64 = 14;

pub fn path(url: &str) -> PathBuf {
    let name: String = Sha256::digest(url.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    cache_dir().join("read-pages").join(name)
}

/// Pages a fortnight old go (at start, off the interface thread).
pub fn prune() {
    std::thread::spawn(|| {
        let Ok(entries) = std::fs::read_dir(cache_dir().join("read-pages")) else { return };
        for e in entries.flatten() {
            let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > DISK_DAYS * 86400);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    });
}

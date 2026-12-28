//! Where a chapter's pictures wait on disk: for two weeks, so going back a page
//! or two, or reopening a chapter, costs the site nothing.

use crate::local::cache_dir;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const DISK_DAYS: u64 = 14;

pub fn path(url: &str) -> PathBuf {
    let mut h = Sha256::new();
    // a MANGA Plus page's address carries a view token that changes: the
    // picture is the same, so it's kept by the address without it
    let stable = match url.strip_prefix("mplus:") {
        Some(rest) => rest.splitn(3, ':').nth(2).unwrap_or(rest).split('?').next().unwrap_or(rest).to_string(),
        None => url.to_string(),
    };
    h.update(stable.as_bytes());
    let name: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manga_plus_page_is_kept_without_its_token() {
        let a = path("mplus:ab12:token-one:https://jumpg-assets.tokyo-cdn.com/secure/title/1/chapter/2/manga_page/super_high/3.jpg?hash=x&expires=1");
        let b = path("mplus:ab12:token-two:https://jumpg-assets.tokyo-cdn.com/secure/title/1/chapter/2/manga_page/super_high/3.jpg?hash=y&expires=2");
        assert_eq!(a, b);
        assert_ne!(a, path("https://webtoon-phinf.pstatic.net/a.jpg"));
    }
}

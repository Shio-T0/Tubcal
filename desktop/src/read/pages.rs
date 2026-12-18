//! A chapter's pictures for the reader. They're the biggest pictures in the
//! app and there are dozens to a chapter, so they're kept apart from
//! `images.rs` (whose memory holds 900 small ones): a few dozen decoded in
//! memory, nearest first, and the files on disk for two weeks, so going back
//! a page or two, or reopening a chapter, costs the site nothing.

use crate::local::cache_dir;
use crate::pool;
use sha2::{Digest, Sha256};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;

/// Decoded pages kept in memory.
const KEEP: usize = 36;
/// Wider than this is drawn smaller (no screen needs more).
const MAX_W: u32 = 1800;
const DISK_DAYS: u64 = 14;

type Arrived = Box<dyn Fn(&str, &Image)>;

/// The pages of the chapter that's open. A fetch still queued for a page of
/// a chapter you've left goes without asking the site.
static WANTED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn still_wanted(url: &str) -> bool {
    WANTED.lock().map(|w| w.as_ref().is_none_or(|w| w.contains(url))).unwrap_or(true)
}

/// A new chapter: these are its pages (and nothing else is wanted).
pub fn chapter(urls: &[String]) {
    if let Ok(mut w) = WANTED.lock() {
        *w = Some(urls.iter().cloned().collect());
    }
}

thread_local! {
    static MEM: RefCell<(HashMap<String, Image>, VecDeque<String>)> = RefCell::new((HashMap::new(), VecDeque::new()));
    static PENDING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static FAILED: RefCell<HashMap<String, std::time::Instant>> = RefCell::new(HashMap::new());
    static ARRIVED: RefCell<Option<Arrived>> = RefCell::new(None);
}

/// What to do when a page arrives (the reader puts it on screen).
pub fn on_arrive(f: impl Fn(&str, &Image) + 'static) {
    ARRIVED.with(|a| *a.borrow_mut() = Some(Box::new(f)));
}

pub fn get(url: &str) -> Option<Image> {
    MEM.with(|m| m.borrow().0.get(url).cloned())
}

fn remember(url: &str, img: Image) {
    MEM.with(|m| {
        let (map, order) = &mut *m.borrow_mut();
        if map.insert(url.to_string(), img).is_none() {
            order.push_back(url.to_string());
        }
        while order.len() > KEEP {
            if let Some(old) = order.pop_front() {
                map.remove(&old);
            }
        }
    });
}

/// Keep these in memory a while longer (the pages around where you are).
pub fn touch(urls: &[String]) {
    MEM.with(|m| {
        let (map, order) = &mut *m.borrow_mut();
        for u in urls {
            if map.contains_key(u) {
                order.retain(|x| x != u);
                order.push_back(u.clone());
            }
        }
    });
}

/// Ask for these pages, the most wanted first.
pub fn want(urls: &[String]) {
    // the picture pool takes the newest request first: ask in reverse
    for url in urls.iter().rev() {
        if url.is_empty() || get(url).is_some() {
            continue;
        }
        let recent_failure = FAILED.with(|f| f.borrow().get(url).is_some_and(|t| t.elapsed().as_secs() < 20));
        if recent_failure || !PENDING.with(|p| p.borrow_mut().insert(url.clone())) {
            continue;
        }
        let owned = url.clone();
        pool::picture(
            move || {
                if !still_wanted(&owned) && !disk_path(&owned).exists() {
                    return Err((owned, false));
                }
                load(&owned).map(|px| (owned.clone(), px)).map_err(|_| (owned, true))
            },
            |res| match res {
                Ok((url, px)) => {
                    PENDING.with(|p| p.borrow_mut().remove(&url));
                    let img = Image::from_rgba8(px);
                    remember(&url, img.clone());
                    ARRIVED.with(|a| {
                        if let Some(f) = a.borrow().as_ref() {
                            f(&url, &img);
                        }
                    });
                }
                Err((url, failed)) => {
                    PENDING.with(|p| p.borrow_mut().remove(&url));
                    if failed {
                        FAILED.with(|f| f.borrow_mut().insert(url, std::time::Instant::now()));
                    }
                }
            },
        );
    }
}

fn disk_path(url: &str) -> PathBuf {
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

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    if url.starts_with("mplus:") || super::net::is_picture_host(url) {
        super::net::picture(url)
    } else {
        // a novel's illustration, from wherever the author put it: through
        // the backend's guarded picture door, as the rest of the app does
        crate::api::api().bytes(&format!("/img{}", crate::api::query(&[("u", url)])))
    }
}

fn load(url: &str) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let path = disk_path(url);
    let kept = std::fs::read(&path).ok();
    let bytes = match kept {
        Some(b) => b,
        None => {
            let b = fetch(url)?;
            if !crate::local::private() {
                if let Some(dir) = path.parent() {
                    if std::fs::create_dir_all(dir).is_ok() {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
                        }
                        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                        let tmp = path.with_extension(format!("part{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
                        if std::fs::write(&tmp, &b).is_ok() && std::fs::rename(&tmp, &path).is_err() {
                            let _ = std::fs::remove_file(&tmp);
                        }
                    }
                }
            }
            b
        }
    };
    let mut rgba = image::load_from_memory(&bytes).map_err(|_| {
        let _ = std::fs::remove_file(&path);
        "That page isn't a picture Tubcal can show.".to_string()
    })?.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w > MAX_W {
        let nh = ((h as f64) * (MAX_W as f64) / (w as f64)).round().max(1.0) as u32;
        rgba = image::imageops::resize(&rgba, MAX_W, nh, image::imageops::FilterType::Triangle);
    }
    let (w, h) = rgba.dimensions();
    Ok(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h))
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
        let a = disk_path("mplus:ab12:token-one:https://jumpg-assets.tokyo-cdn.com/secure/title/1/chapter/2/manga_page/super_high/3.jpg?hash=x&expires=1");
        let b = disk_path("mplus:ab12:token-two:https://jumpg-assets.tokyo-cdn.com/secure/title/1/chapter/2/manga_page/super_high/3.jpg?hash=y&expires=2");
        assert_eq!(a, b);
        assert_ne!(a, disk_path("https://webtoon-phinf.pstatic.net/a.jpg"));
    }
}

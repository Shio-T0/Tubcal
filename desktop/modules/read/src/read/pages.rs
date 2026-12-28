//! A chapter's pictures for the reader. They're the biggest pictures in the
//! app and there are dozens to a chapter, so they're kept apart from
//! `images.rs` (whose memory holds 900 small ones): a few dozen decoded in
//! memory, nearest first, and the files on disk for two weeks, so going back
//! a page or two, or reopening a chapter, costs the site nothing.

use super::kept_pages::path;
pub use super::kept_pages::prune;
use crate::pool;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

/// Decoded pages kept in memory.
const KEEP: usize = 36;
/// Wider than this is drawn smaller (no screen needs more).
const MAX_W: u32 = 1800;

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
                if !still_wanted(&owned) && !path(&owned).exists() {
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
    let path = path(url);
    let (bytes, cached) = match std::fs::read(&path) {
        Ok(b) => (b, true),
        Err(_) => (fetch(url)?, false),
    };
    let mut rgba = crate::images::decode(&bytes, crate::images::Picture::Page).ok_or_else(|| {
        if cached {
            let _ = std::fs::remove_file(&path);
        }
        "That page isn't a picture Tubcal can show.".to_string()
    })?;
    if !cached && !crate::local::private() {
        let _ = crate::local::write_private(&path, &bytes, false);
    }
    let (w, h) = rgba.dimensions();
    if w > MAX_W {
        let nh = ((h as f64) * (MAX_W as f64) / (w as f64)).round().max(1.0) as u32;
        rgba = image::imageops::resize(&rgba, MAX_W, nh, image::imageops::FilterType::Triangle);
    }
    let (w, h) = rgba.dimensions();
    Ok(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h))
}

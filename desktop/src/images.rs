//! Pictures. They come through the server's `/api/img` (so the app itself never
//! reaches the internet), are kept on disk for a week, decoded and sized off the
//! interface thread, and kept in memory while they're likely to be shown again.
//!
//! A row in a model carries its picture's address; when the picture arrives,
//! every live model that shows it gets it (`watch_model`), and one-off places
//! (the player's poster, a page's header) ask with `when`.

use crate::api::{api, query};
use crate::local::cache_dir;
use sha2::{Digest, Sha256};
use slint::{Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

const MEMORY: usize = 900;
const DISK_DAYS: u64 = 7;

#[derive(Clone, Copy)]
pub enum Size {
    Face,   // avatars: 160 px
    Thumb,  // tiles: 480 px wide
    Large,  // the big picture on Today: 1280 px
}

impl Size {
    fn max(self) -> u32 {
        match self {
            Size::Face => 160,
            Size::Thumb => 480,
            Size::Large => 1280,
        }
    }
}

type Target = Box<dyn Fn(&str, &Image) -> bool>;

thread_local! {
    static MEM: RefCell<(HashMap<String, Image>, VecDeque<String>)> = RefCell::new((HashMap::new(), VecDeque::new()));
    static PENDING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    // pictures that couldn't be had, and when: asked again after a while,
    // since most failures pass (a slow host, too many at once)
    static FAILED: RefCell<HashMap<String, std::time::Instant>> = RefCell::new(HashMap::new());
    static TARGETS: RefCell<Vec<Target>> = RefCell::new(Vec::new());
}

fn remember(url: &str, img: &Image) {
    MEM.with(|m| {
        let (map, order) = &mut *m.borrow_mut();
        if map.insert(url.to_string(), img.clone()).is_none() {
            order.push_back(url.to_string());
        }
        while order.len() > MEMORY {
            if let Some(old) = order.pop_front() {
                map.remove(&old);
            }
        }
    });
}

pub fn cached(url: &str) -> Option<Image> {
    MEM.with(|m| m.borrow().0.get(url).cloned())
}

/// The picture at `url` if it's here; otherwise it's fetched and an empty image
/// stands in until it arrives.
pub fn get(url: &str, size: Size) -> Image {
    if url.is_empty() {
        return Image::default();
    }
    if let Some(img) = cached(url) {
        return img;
    }
    fetch(url, size, None);
    Image::default()
}

/// Call `f` with the picture once it's here (now, if it already is).
pub fn when(url: &str, size: Size, f: impl Fn(Image) + 'static) {
    if url.is_empty() {
        return;
    }
    if let Some(img) = cached(url) {
        f(img);
        return;
    }
    let want = url.to_string();
    TARGETS.with(|t| {
        t.borrow_mut().push(Box::new(move |u, img| {
            if u == want {
                f(img.clone());
                false
            } else {
                true
            }
        }))
    });
    fetch(url, size, None);
}

/// Like `when`, but `fallback` runs if the picture can't be had (a video
/// without a full-size still answers with a tiny placeholder).
pub fn when_or(url: &str, size: Size, f: impl Fn(Image) + 'static, fallback: impl FnOnce() + 'static) {
    if let Some(img) = cached(url) {
        f(img);
        return;
    }
    if failed(url) {
        fallback();
        return;
    }
    let want = url.to_string();
    TARGETS.with(|t| {
        t.borrow_mut().push(Box::new(move |u, img| {
            if u == want {
                f(img.clone());
                false
            } else {
                true
            }
        }))
    });
    fetch(url, size, Some(Box::new(fallback)));
}

/// Keep a model's pictures filled in as they arrive. `apply` sets the picture
/// on a row that shows `url` and says whether it did.
pub fn watch_model<T: Clone + 'static>(model: &Rc<VecModel<T>>, apply: fn(&mut T, &str, &Image) -> bool) {
    let weak: Weak<VecModel<T>> = Rc::downgrade(model);
    TARGETS.with(|t| {
        t.borrow_mut().push(Box::new(move |url, img| {
            let Some(m) = weak.upgrade() else { return false };
            for i in 0..m.row_count() {
                if let Some(mut row) = m.row_data(i) {
                    if apply(&mut row, url, img) {
                        m.set_row_data(i, row);
                    }
                }
            }
            true
        }))
    });
}

fn arrived(url: &str, img: Image) {
    remember(url, &img);
    PENDING.with(|p| p.borrow_mut().remove(url));
    // targets may add targets while they run: take the list out first
    let targets = TARGETS.with(|t| std::mem::take(&mut *t.borrow_mut()));
    let kept: Vec<Target> = targets.into_iter().filter(|t| t(url, &img)).collect();
    TARGETS.with(|t| {
        let mut t = t.borrow_mut();
        let added = std::mem::take(&mut *t);
        *t = kept;
        t.extend(added);
    });
}

/// It couldn't be had a moment ago.
fn failed(url: &str) -> bool {
    FAILED.with(|f| f.borrow().get(url).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(120)))
}

fn fetch(url: &str, size: Size, fallback: Option<Box<dyn FnOnce()>>) {
    if failed(url) {
        if let Some(fb) = fallback {
            fb();
        }
        return;
    }
    if let Some(fb) = fallback {
        FALLBACKS.with(|f| f.borrow_mut().insert(url.to_string(), fb));
    }
    let fresh = PENDING.with(|p| p.borrow_mut().insert(url.to_string()));
    if !fresh {
        return;
    }
    let owned = url.to_string();
    let max = size.max();
    crate::pool::picture(
        move || load(&owned, max).map(|px| (owned.clone(), px)).map_err(|_| owned),
        move |res| match res {
            Ok((url, px)) => {
                FALLBACKS.with(|f| f.borrow_mut().remove(&url));
                arrived(&url, Image::from_rgba8(px));
            }
            Err(url) => {
                PENDING.with(|p| p.borrow_mut().remove(&url));
                FAILED.with(|f| f.borrow_mut().insert(url.clone(), std::time::Instant::now()));
                if let Some(fb) = FALLBACKS.with(|f| f.borrow_mut().remove(&url)) {
                    fb();
                }
            }
        },
    );
}

thread_local! {
    static FALLBACKS: RefCell<HashMap<String, Box<dyn FnOnce()>>> = RefCell::new(HashMap::new());
}

fn disk_path(url: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    let name: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    cache_dir().join("desktop-img").join(name)
}

/// Fetch (or read from disk), decode, crop YouTube's letterbox and size it.
fn load(url: &str, max: u32) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let path = disk_path(url);
    let fresh_on_disk = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() < DISK_DAYS * 86400);
    let bytes = if fresh_on_disk {
        std::fs::read(&path).map_err(|_| url.to_string())?
    } else {
        let b = api().bytes(&format!("/img{}", query(&[("u", url)]))).map_err(|_| url.to_string())?;
        if let Some(dir) = path.parent() {
            if std::fs::create_dir_all(dir).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
                }
                let _ = std::fs::write(&path, &b);
            }
        }
        b
    };
    let mut rgba = match fullest_frame(&bytes) {
        Some(frame) => frame,
        None => image::load_from_memory(&bytes).map_err(|_| url.to_string())?.to_rgba8(),
    };
    let (w, h) = rgba.dimensions();
    // a missing full-size still is a 120 px grey placeholder, not an error
    if url.contains("maxresdefault") && w <= 120 {
        return Err(url.to_string());
    }
    // YouTube's 4:3 stills carry black bars around a 16:9 picture
    if url.contains("ytimg.com") && w * 3 == h * 4 {
        let nh = w * 9 / 16;
        rgba = image::imageops::crop_imm(&rgba, 0, (h - nh) / 2, w, nh).to_image();
    }
    let (w, h) = rgba.dimensions();
    if w > max {
        let nh = ((h as f64) * (max as f64) / (w as f64)).round().max(1.0) as u32;
        rgba = image::imageops::thumbnail(&rgba, max, nh);
    }
    let (w, h) = rgba.dimensions();
    Ok(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h))
}

/// An animated GIF is drawn still: as the frame with the most of the picture
/// in it, since many start empty and draw themselves in. None for anything
/// that isn't a GIF of several frames.
fn fullest_frame(bytes: &[u8]) -> Option<image::RgbaImage> {
    use image::AnimationDecoder;
    if !bytes.starts_with(b"GIF8") {
        return None;
    }
    let frames = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?.into_frames();
    let mut best: Option<(usize, image::RgbaImage)> = None;
    let mut count = 0;
    for frame in frames.take(90) {
        let buffer = frame.ok()?.into_buffer();
        count += 1;
        let seen = buffer.pixels().filter(|p| p.0[3] > 16).count();
        if best.as_ref().is_none_or(|(most, _)| seen > *most) {
            best = Some((seen, buffer));
        }
    }
    best.filter(|_| count > 1).map(|(_, b)| b)
}

/// Where pictures are kept between runs.
pub fn disk_dir() -> std::path::PathBuf {
    cache_dir().join("desktop-img")
}

/// Drop week-old pictures from the disk cache (at start, off the interface thread).
pub fn prune_disk() {
    std::thread::spawn(|| {
        let dir = cache_dir().join("desktop-img");
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        for e in entries.flatten() {
            let old = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > DISK_DAYS * 86400);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    });
}

//! Pictures fetched by the backend are cached on disk for a week, sized off the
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
use std::sync::RwLock;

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

/// A module's own way to a picture. The rest come through the backend, which
/// fetches anonymously and only from the open internet.
#[derive(Clone, Copy)]
pub struct Source {
    /// Whether this address is the module's. Asked off the interface thread.
    pub is_mine: fn(&str) -> bool,
    pub fetch: fn(&str) -> Option<Vec<u8>>,
    /// It's from this computer: read each time, never kept in the cache.
    pub local: bool,
}

static SOURCES: RwLock<Vec<Source>> = RwLock::new(Vec::new());

pub(crate) fn add_source(source: Source) {
    SOURCES.write().unwrap().push(source);
}

fn source_of(url: &str) -> Option<Source> {
    SOURCES.read().unwrap().iter().find(|s| (s.is_mine)(url)).copied()
}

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

/// The file a picture came as, whole: from the module it's in, the cache, or
/// the web. Off the interface thread.
pub fn original(url: &str) -> Option<Vec<u8>> {
    file_of(url).map(|(bytes, _)| bytes)
}

/// A picture's file, and whether it was fetched now, so it goes in the cache
/// once it's known to be a picture.
fn file_of(url: &str) -> Option<(Vec<u8>, bool)> {
    let source = source_of(url);
    if source.is_some_and(|s| s.local) {
        return source.and_then(|s| (s.fetch)(url)).map(|b| (b, false));
    }
    let path = disk_path(url);
    let fresh_on_disk = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() < DISK_DAYS * 86400);
    if fresh_on_disk {
        return std::fs::read(&path).ok().map(|b| (b, false));
    }
    let bytes = match source {
        Some(s) => (s.fetch)(url)?,
        None => api().bytes(&format!("/img{}", query(&[("u", url)]))).ok()?,
    };
    Some((bytes, true))
}

/// Fetch (or read from disk), decode, crop YouTube's letterbox and size it.
/// `wide:<address>` is that picture (a poster) made wide: set at full height
/// on a dimmed blur of itself.
fn load(url: &str, max: u32) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    if let Some(inner) = url.strip_prefix("wide:") {
        if inner.starts_with("wide:") {
            return Err(url.to_owned());
        }
        let px = load(inner, 1280).map_err(|_| url.to_string())?;
        let src = image::RgbaImage::from_raw(px.width(), px.height(), px.as_bytes().to_vec()).ok_or_else(|| url.to_string())?;
        let out = widen(&src, max);
        let (w, h) = out.dimensions();
        return Ok(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(out.as_raw(), w, h));
    }
    let (bytes, fetched) = file_of(url).ok_or_else(|| url.to_owned())?;
    let mut rgba = decode(&bytes, Picture::Artwork).ok_or_else(|| url.to_owned())?;
    if fetched {
        let _ = crate::local::write_private(&disk_path(url), &bytes, false);
    }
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

pub enum Picture {
    Artwork,
    Page,
}

/// A picture about to be read, when it's of a kind Tubcal opens. The library knows more
/// kinds (the Sumidoku server in Read asks for them all), and a stranger's file isn't
/// tried on those.
pub fn reader(bytes: &[u8]) -> Option<image::ImageReader<std::io::Cursor<&[u8]>>> {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    let kind = image::guess_format(bytes).ok().filter(|k| matches!(k, Jpeg | Png | Gif | WebP))?;
    Some(image::ImageReader::with_format(std::io::Cursor::new(bytes), kind))
}

/// Check the dimensions before allocating the output. Reader pages can be
/// long vertical strips, so give them a taller canvas than thumbnails.
pub fn decode(bytes: &[u8], kind: Picture) -> Option<image::RgbaImage> {
    use image::ImageDecoder;
    let mut reader = reader(bytes)?;
    let (height, pixels) = match kind {
        Picture::Artwork => (16_384, 32_000_000),
        Picture::Page => (131_072, 64_000_000),
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(height);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > pixels {
        return None;
    }
    if matches!(kind, Picture::Artwork) && let Some(frame) = fullest_frame(bytes) {
        return Some(frame);
    }
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    // a phone held upright writes its photo on its side, with a note to turn it
    let turn = decoder.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(turn) = turn {
        img.apply_orientation(turn);
    }
    Some(img.into_rgba8())
}

/// A tall picture on a 16:9 ground made of itself: stretched over the whole
/// ground, blurred and dimmed, with the picture whole in the middle.
fn widen(src: &image::RgbaImage, max: u32) -> image::RgbaImage {
    use image::imageops::{self, FilterType};
    let (sw, sh) = src.dimensions();
    let h = sh.clamp(180, 720).min(max * 9 / 16);
    let w = h * 16 / 9;
    // the ground: cover the frame, then blur by going small and back
    let cover = (w as f64 / sw as f64).max(h as f64 / sh as f64);
    let (cw, ch) = (((sw as f64) * cover).ceil() as u32, ((sh as f64) * cover).ceil() as u32);
    // Crop first for extreme aspect ratios. Scaling an entire vertical strip
    // to the banner's width can allocate a huge off-screen image.
    let cropped = if cw > 4 * w || ch > 4 * h {
        let x = ((w as f64 / cover).round() as u32).clamp(1, sw);
        let y = ((h as f64 / cover).round() as u32).clamp(1, sh);
        let view = imageops::crop_imm(src, (sw - x) / 2, (sh - y) / 2, x, y);
        imageops::resize(&*view, w, h, FilterType::Triangle)
    } else {
        let big = imageops::resize(src, cw, ch, FilterType::Triangle);
        imageops::crop_imm(&big, (cw - w) / 2, (ch - h) / 2, w, h).to_image()
    };
    let small = imageops::resize(&cropped, (w / 24).max(4), (h / 24).max(3), FilterType::Triangle);
    let mut ground = imageops::resize(&small, w, h, FilterType::CatmullRom);
    for p in ground.pixels_mut() {
        for c in 0..3 {
            p.0[c] = (p.0[c] as f32 * 0.42) as u8;
        }
        p.0[3] = 255;
    }
    // the picture, its full height
    let fit = (h as f64 / sh as f64).min(w as f64 / sw as f64);
    let (pw, ph) = (((sw as f64) * fit).round().max(1.0) as u32, ((sh as f64) * fit).round().max(1.0) as u32);
    let pic = if (pw, ph) == (sw, sh) { src.clone() } else { imageops::resize(src, pw, ph, FilterType::CatmullRom) };
    imageops::overlay(&mut ground, &pic, ((w - pw) / 2) as i64, ((h - ph) / 2) as i64);
    ground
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
        if seen == buffer.len() / 4 {
            return Some(buffer);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_keeps_pixels_and_accepts_long_reader_pages() {
        for h in [12, 17_000] {
            let src = image::RgbaImage::from_pixel(3, h, image::Rgba([90, 110, 150, 128]));
            let mut png = std::io::Cursor::new(Vec::new());
            src.write_to(&mut png, image::ImageFormat::Png).unwrap();
            let bytes = png.into_inner();
            assert_eq!(decode(&bytes, Picture::Page).unwrap(), src);
            assert_eq!(decode(&bytes, Picture::Artwork).is_some(), h <= 16_384);
        }
        assert!(decode(&[], Picture::Page).is_none());
    }

    #[test]
    fn a_photo_taken_upright_is_shown_upright() {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(40, 20).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        let plain = out.into_inner();
        // the note a camera leaves: turn it a quarter to the right
        let note = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut turned = plain[..2].to_vec();
        turned.extend([0xff, 0xe1, 0, note.len() as u8 + 2]);
        turned.extend(note);
        turned.extend(&plain[2..]);
        assert_eq!(decode(&plain, Picture::Artwork).unwrap().dimensions(), (40, 20));
        assert_eq!(decode(&turned, Picture::Artwork).unwrap().dimensions(), (20, 40));
    }

    #[test]
    fn banners_stay_bounded_for_unusual_dimensions() {
        assert!(load("wide:wide:", 480).is_err());
        for (w, h) in [(1, 16_384), (1280, 1), (270, 480)] {
            let banner = widen(&image::RgbaImage::new(w, h), 160);
            assert_eq!(banner.dimensions(), (160, 90));
        }
    }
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

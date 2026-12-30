//! Pictures on their way: from a camera or a screen into the call, and from the
//! call to the window. A picture in a call is I420 (all the light, a quarter of the
//! colour); a window wants RGBA.

use livekit::webrtc::native::yuv_helper;
use livekit::webrtc::prelude::{I420Buffer, VideoBuffer, VideoRotation};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

// ── to the window ───────────────────────────────────────────────────────────

static WAITING: Mutex<Option<HashMap<String, Pixels>>> = Mutex::new(None);
static RUNG: AtomicBool = AtomicBool::new(false);

/// Hands a picture to the window. One that hasn't been shown when the next comes is
/// dropped: what's seen is always the newest.
pub fn show(key: &str, p: Pixels) {
    if let Ok(mut w) = WAITING.lock() {
        w.get_or_insert_default().insert(key.to_string(), p);
    }
    if !RUNG.swap(true, Ordering::AcqRel) {
        let _ = slint::invoke_from_event_loop(|| {
            RUNG.store(false, Ordering::Release);
            let all = WAITING.lock().ok().and_then(|mut w| w.take()).unwrap_or_default();
            crate::room::pictures(all);
        });
    }
}

/// The size a picture of `w` × `h` has inside a box, never larger than it is, and
/// even both ways.
pub fn fit(w: u32, h: u32, into: (u32, u32)) -> (u32, u32) {
    let (bw, bh) = into;
    if w == 0 || h == 0 || bw == 0 || bh == 0 {
        return (2, 2);
    }
    let by = (f64::from(bw) / f64::from(w)).min(f64::from(bh) / f64::from(h)).min(1.0);
    let even = |v: u32| ((f64::from(v) * by).round() as u32 & !1).max(2);
    (even(w), even(h))
}

/// How a picture sits in its place on the window.
#[derive(Clone, Copy, PartialEq)]
pub enum As {
    /// It fills its place: somebody's camera.
    Face,
    /// The same, as in a mirror: yours.
    Mirror,
    /// All of it is seen: a screen.
    Whole,
}

/// As it's drawn: the right way up, and no larger than it's shown.
pub fn pixels(b: &mut I420Buffer, turned: VideoRotation, room: (u32, u32), how: As) -> Pixels {
    let quarter = matches!(turned, VideoRotation::VideoRotation90 | VideoRotation::VideoRotation270);
    let (w, h) = (b.width(), b.height());
    let up = if quarter { (h, w) } else { (w, h) };
    let want = if how == As::Whole { fit(up.0, up.1, room) } else { fill(up, room) };
    let want = if quarter { (want.1, want.0) } else { want };
    let small;
    let b = if want == (w, h) { &*b } else { small = b.scale(want.0 as i32, want.1 as i32); &small };
    let (w, h) = (b.width(), b.height());
    let mut out = Pixels::new(w, h);
    let ((y, u, v), (sy, su, sv)) = (b.data(), b.strides());
    // libyuv names them the other way round: its ABGR is R, G, B, A in memory
    yuv_helper::i420_to_abgr(y, sy, u, su, v, sv, out.make_mut_bytes(), w * 4, w as i32, h as i32);
    let out = match turned {
        VideoRotation::VideoRotation0 => out,
        VideoRotation::VideoRotation90 => turn(&out, h, w, |x, y| (y, h - 1 - x)),
        VideoRotation::VideoRotation180 => turn(&out, w, h, |x, y| (w - 1 - x, h - 1 - y)),
        VideoRotation::VideoRotation270 => turn(&out, h, w, |x, y| (w - 1 - y, x)),
    };
    if how == As::Mirror {
        let w = out.width();
        turn(&out, w, out.height(), |x, y| (w - 1 - x, y))
    } else {
        out
    }
}

/// The size at which a picture just covers a box, never larger than it is.
fn fill((w, h): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (2, 2);
    }
    let by = (f64::from(room.0) / f64::from(w)).max(f64::from(room.1) / f64::from(h)).min(1.0);
    let even = |v: u32| ((f64::from(v) * by).ceil() as u32).next_multiple_of(2).min(v).max(2);
    (even(w), even(h))
}

fn turn(from: &Pixels, w: u32, h: u32, at: impl Fn(u32, u32) -> (u32, u32)) -> Pixels {
    let mut to = Pixels::new(w, h);
    let (src, sw) = (from.as_slice(), from.width());
    let dst = to.make_mut_slice();
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = at(x, y);
            dst[(y * w + x) as usize] = src[(sy * sw + sx) as usize];
        }
    }
    to
}

// ── into the call ───────────────────────────────────────────────────────────

/// Two pixels in four bytes: light, blue, light, red (what cheap cameras send).
#[cfg(any(target_os = "linux", test))]
pub fn from_yuyv(src: &[u8], stride: usize, w: u32, h: u32) -> Option<I420Buffer> {
    let (w, h) = (w & !1, h & !1);
    if w == 0 || h == 0 || stride < w as usize * 2 || src.len() < stride * (h as usize - 1) + w as usize * 2 {
        return None;
    }
    let mut out = I420Buffer::new(w, h);
    let (sy, su, sv) = out.strides();
    let (y, u, v) = out.data_mut();
    for row in 0..h as usize {
        let line = &src[row * stride..][..w as usize * 2];
        for (i, p) in line.chunks_exact(2).enumerate() {
            y[row * sy as usize + i] = p[0];
        }
        if row % 2 == 0 {
            for (i, p) in line.chunks_exact(4).enumerate() {
                u[row / 2 * su as usize + i] = p[1];
                v[row / 2 * sv as usize + i] = p[3];
            }
        }
    }
    Some(out)
}

/// The light, then the two colours by turns.
pub fn from_nv12(light: &[u8], stride: usize, colour: &[u8], colour_stride: usize, w: u32, h: u32) -> Option<I420Buffer> {
    let (w, h) = (w & !1, h & !1);
    let whole = |len: usize, stride: usize, rows: usize| stride >= w as usize && len >= stride * (rows - 1) + w as usize;
    if w == 0 || h == 0 || !whole(light.len(), stride, h as usize) || !whole(colour.len(), colour_stride, h as usize / 2) {
        return None;
    }
    let mut out = I420Buffer::new(w, h);
    let (sy, su, sv) = out.strides();
    let (y, u, v) = out.data_mut();
    for row in 0..h as usize {
        y[row * sy as usize..][..w as usize].copy_from_slice(&light[row * stride..][..w as usize]);
    }
    for row in 0..h as usize / 2 {
        for (i, p) in colour[row * colour_stride..][..w as usize].chunks_exact(2).enumerate() {
            u[row * su as usize + i] = p[0];
            v[row * sv as usize + i] = p[1];
        }
    }
    Some(out)
}

/// A JPEG, as most webcams send anything larger than a stamp.
#[cfg(any(target_os = "linux", test))]
pub fn from_jpeg(src: &[u8]) -> Option<I420Buffer> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let o = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::YCbCr).set_max_width(4096).set_max_height(4096);
    let mut d = JpegDecoder::new_with_options(ZCursor::new(src), o);
    let px = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    let (tw, th) = (w & !1, h & !1);
    if tw == 0 || th == 0 || px.len() < w * h * 3 {
        return None;
    }
    let mut out = I420Buffer::new(tw as u32, th as u32);
    let (sy, su, sv) = out.strides();
    let (y, u, v) = out.data_mut();
    // a JPEG's light goes from 0 to 255, a call's from 16 to 235
    let light = |v: u8| (16 + (u32::from(v) * 219 + 127) / 255) as u8;
    let colour = |v: u8| (128 + (i32::from(v) - 128) * 224 / 255) as u8;
    for row in 0..th {
        let line = &px[row * w * 3..][..tw * 3];
        for (i, p) in line.chunks_exact(3).enumerate() {
            y[row * sy as usize + i] = light(p[0]);
            if row % 2 == 0 && i % 2 == 0 {
                u[row / 2 * su as usize + i / 2] = colour(p[1]);
                v[row / 2 * sv as usize + i / 2] = colour(p[2]);
            }
        }
    }
    Some(out)
}

/// A screen's: blue, green, red and nothing.
pub fn from_screen(src: &[u8], stride: u32, w: u32, h: u32, into: (u32, u32)) -> Option<I420Buffer> {
    let (w, h) = (w & !1, h & !1);
    if w == 0 || h == 0 || (src.len() as u64) < u64::from(stride) * u64::from(h) || stride < w * 4 {
        return None;
    }
    let mut out = I420Buffer::new(w, h);
    let (sy, su, sv) = out.strides();
    let (y, u, v) = out.data_mut();
    yuv_helper::argb_to_i420(src, stride, y, sy, u, su, v, sv, w as i32, h as i32);
    let want = fit(w, h, into);
    Some(if want == (w, h) { out } else { out.scale(want.0 as i32, want.1 as i32) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_its_box_and_never_grows() {
        assert_eq!(fit(3840, 2160, (1920, 1200)), (1920, 1080));
        assert_eq!(fit(1080, 1920, (1920, 1200)), (674, 1200));
        assert_eq!(fit(801, 601, (1920, 1200)), (800, 600));
        assert_eq!(fit(0, 5, (10, 10)), (2, 2));
        assert_eq!(fill((1280, 720), (320, 180)), (320, 180));
        assert_eq!(fill((1280, 720), (320, 320)), (570, 320));
        assert_eq!(fill((640, 480), (4000, 4000)), (640, 480));
    }

    fn grey(b: &I420Buffer) -> Vec<u8> {
        b.data().0.to_vec()
    }

    #[test]
    fn yuyv_and_nv12_keep_every_pixel_in_its_place() {
        // 4 × 2, with four bytes of nothing after each line
        let line = |a: u8| [a, 90, a + 1, 160, a + 2, 91, a + 3, 161, 0, 0, 0, 0];
        let src: Vec<u8> = line(20).into_iter().chain(line(30)).collect();
        let b = from_yuyv(&src, 12, 4, 2).unwrap();
        assert_eq!(grey(&b), [20, 21, 22, 23, 30, 31, 32, 33]);
        assert_eq!((b.data().1, b.data().2), (&[90, 91][..], &[160, 161][..]));
        assert!(from_yuyv(&src[..15], 12, 4, 2).is_none());
        let b = from_nv12(&[1, 2, 3, 4, 0, 5, 6, 7, 8, 0], 5, &[90, 160, 91, 161], 4, 4, 2).unwrap();
        assert_eq!(grey(&b), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!((b.data().1, b.data().2), (&[90, 91][..], &[160, 161][..]));
        assert!(from_nv12(&[1; 4], 4, &[1; 4], 4, 4, 2).is_none());
    }

    /// A picture with a white corner at the top left.
    fn corner() -> I420Buffer {
        let mut b = I420Buffer::new(8, 4);
        let s = b.strides().0 as usize;
        let (y, u, v) = b.data_mut();
        y.fill(16);
        u.fill(128);
        v.fill(128);
        for r in 0..2 {
            y[r * s..][..2].fill(235);
        }
        b
    }

    #[test]
    fn a_turned_picture_is_shown_the_right_way_up() {
        let lit = |p: &Pixels, x: u32, y: u32| p.as_slice()[(y * p.width() + x) as usize].r > 200;
        let all = (4000, 4000);
        let p = pixels(&mut corner(), VideoRotation::VideoRotation0, all, As::Face);
        assert!((p.width(), p.height()) == (8, 4) && lit(&p, 0, 0) && !lit(&p, 7, 0));
        // turned by a quarter to the right, the top left corner is at the top right
        let p = pixels(&mut corner(), VideoRotation::VideoRotation90, all, As::Face);
        assert!((p.width(), p.height()) == (4, 8) && lit(&p, 3, 0) && !lit(&p, 0, 0));
        let p = pixels(&mut corner(), VideoRotation::VideoRotation180, all, As::Face);
        assert!(lit(&p, 7, 3) && !lit(&p, 0, 0));
        let p = pixels(&mut corner(), VideoRotation::VideoRotation270, all, As::Face);
        assert!((p.width(), p.height()) == (4, 8) && lit(&p, 0, 7) && !lit(&p, 0, 0));
        let p = pixels(&mut corner(), VideoRotation::VideoRotation0, all, As::Mirror);
        assert!(lit(&p, 7, 0) && !lit(&p, 0, 0));
    }

    #[test]
    fn colours_come_out_as_they_went_in() {
        // blue, green, red, nothing: a red screen
        let src: Vec<u8> = [20u8, 30, 220, 255].repeat(16 * 16);
        let mut b = from_screen(&src, 64, 16, 16, (100, 100)).unwrap();
        let p = pixels(&mut b, VideoRotation::VideoRotation0, (100, 100), As::Whole);
        let c = p.as_slice()[100];
        assert!(c.r > 200 && c.g < 60 && c.b < 50 && c.a == 255, "{c:?}");
        assert!(from_screen(&src[..100], 64, 16, 16, (100, 100)).is_none());
        assert!(from_jpeg(b"not a picture").is_none());
    }
}

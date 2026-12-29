//! A crest for whoever has no picture: drawn from their address, in the way of
//! Japanese family crests (petals, diamonds, wells, waves, joined circles, a
//! tortoise's shell, usually in a ring). The same address always gets the same
//! one, so people are told apart at a glance and nothing is asked of anyone.

use sha2::{Digest, Sha256};
use std::f32::consts::{PI, TAU};

/// Each pixel is looked at this many times each way.
const FINE: u32 = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Crest {
    kind: u8,
    n: u8,
    ring: u8,
    /// A second choice within the kind.
    way: bool,
    turn: f32,
}

fn of(id: &str) -> Crest {
    let h = Sha256::digest(id.as_bytes());
    let n = 3 + h[1] % 6;
    Crest { kind: h[0] % 10, n, ring: h[2] % 4, way: h[3] & 1 == 1, turn: if h[4] & 1 == 1 { PI / f32::from(n) } else { 0.0 } }
}

/// How much ink is on each point of a square, 0 to 255.
pub fn ink(id: &str, side: u32) -> Vec<u8> {
    let c = of(id);
    let at = |i: u32, k: u32| (i as f32 + (k as f32 + 0.5) / FINE as f32) / side as f32 * 2.0 - 1.0;
    (0..side * side)
        .map(|i| {
            let n: u32 = (0..FINE * FINE).map(|k| u32::from(inked(&c, at(i % side, k % FINE), at(i / side, k / FINE)))).sum();
            (n * 255 / (FINE * FINE)) as u8
        })
        .collect()
}

#[cfg(not(phone))]
pub use shown::image;

#[cfg(not(phone))]
mod shown {
    use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
    use std::cell::RefCell;
    use std::collections::HashMap;

    const SIDE: u32 = 72;

    thread_local! {
        static KNOWN: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
    }

    /// Black on nothing: the page gives it its ink.
    pub fn image(id: &str) -> Image {
        if let Some(i) = KNOWN.with(|k| k.borrow().get(id).cloned()) {
            return i;
        }
        let mut px = SharedPixelBuffer::<Rgba8Pixel>::new(SIDE, SIDE);
        for (p, n) in px.make_mut_slice().iter_mut().zip(super::ink(id, SIDE)) {
            *p = Rgba8Pixel::new(0, 0, 0, n);
        }
        let img = Image::from_rgba8(px);
        KNOWN.with(|k| {
            let mut k = k.borrow_mut();
            if k.len() > 3000 {
                k.clear();
            }
            k.insert(id.to_string(), img.clone());
        });
        img
    }
}

/// Is there ink at this point? The whole crest is within 1 of the middle.
fn inked(c: &Crest, x: f32, y: f32) -> bool {
    let r = x.hypot(y);
    // the ring, and how much room it leaves
    let (ring, room) = match c.ring {
        0 => (r > 0.90 && r < 0.97, 0.74),
        1 => (r > 0.83 && r < 0.97, 0.68),
        2 => ((r > 0.93 && r < 0.97) || (r > 0.82 && r < 0.87), 0.68),
        _ => (false, 0.88),
    };
    ring || mark(c, x / room, y / room)
}

fn turned(x: f32, y: f32, a: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (x * c - y * s, x * s + y * c)
}

fn mark(c: &Crest, x: f32, y: f32) -> bool {
    let r = x.hypot(y);
    if r > 1.02 {
        return false;
    }
    let n = f32::from(c.n);
    // the point, turned into the one petal that stands upright
    let slice = |x: f32, y: f32, n: f32, turn: f32| {
        let a = (x.atan2(-y) + turn).rem_euclid(TAU / n);
        let a = if a > PI / n { a - TAU / n } else { a };
        let r = x.hypot(y);
        (r * a.sin(), r * a.cos())
    };
    match c.kind {
        // a flower: round petals with a cut in each, and a heart
        0 => {
            let (u, v) = slice(x, y, n, c.turn);
            let wide = (0.62 * (PI / n).sin() * 1.02).min(0.36);
            let petal = u.hypot(v - 0.62) < wide || (v > 0.24 && v < 0.62 && u.abs() < wide * (v - 0.12) / 0.5);
            let notch = c.way && u.abs() < 0.035 && v > 0.62;
            let gap = r > 0.24 && r < 0.31;
            (petal && !notch && !gap && r > 0.31) || r < 0.19
        }
        // bellflower: pointed petals, a vein down each
        1 => {
            let (u, v) = slice(x, y, n.max(4.0), c.turn);
            let edge = 0.46 * (PI / n.max(4.0)).tan() * (1.0 - ((v - 0.52) / 0.48).abs().powf(1.6));
            (v > 0.2 && v < 0.99 && u.abs() < edge.max(0.0) + 0.02 * (1.0 - v) && u.abs() > 0.022) || r < 0.12
        }
        // four diamonds
        2 => {
            let d = |cx: f32, cy: f32, s: f32| (x - cx).abs() / 0.58 + (y - cy).abs() < s;
            let all = [(0.0, -0.5), (0.0, 0.5), (-0.29, 0.0), (0.29, 0.0)];
            let hit = |s: f32| all.iter().any(|(a, b)| d(*a * 1.65, *b, s));
            hit(0.44) && !(c.way && hit(0.2))
        }
        // stars: a round one in the middle and the rest about it
        3 => {
            let (u, v) = slice(x, y, n, c.turn);
            let size = (0.66 * (PI / n).sin() * 0.88).min(0.3);
            u.hypot(v - 0.68) < size || r < (0.66 - size) * 0.84 && !(c.way && r < 0.12)
        }
        // a well's kerb
        4 => {
            let (u, v) = turned(x, y, if c.way { PI / 4.0 } else { 0.0 });
            let bar = |a: f32, b: f32| (a.abs() - 0.34).abs() < 0.1 && b.abs() < 0.84;
            bar(u, v) || bar(v, u) || (c.n % 2 == 0 && u.abs() < 0.12 && v.abs() < 0.12)
        }
        // commas chasing each other
        5 => {
            let k = if c.way { 3.0 } else { 2.0 };
            let (hr, at) = if c.way { (0.27, 0.5) } else { (0.36, 0.46) };
            let a = (y.atan2(x) + c.turn).rem_euclid(TAU / k);
            // the head sits at the start of its share, the tail thins out after it
            let head = {
                let (px, py) = (r * a.cos() - at, r * a.sin());
                let (qx, qy) = (r * (a - TAU / k).cos() - at, r * (a - TAU / k).sin());
                px.hypot(py) < hr || qx.hypot(qy) < hr
            };
            let tail = |a: f32| {
                let t = a / (TAU / k * 1.35);
                (0.0..1.0).contains(&t) && r < 0.93 && r > 0.93 - (0.93 - (at - hr * 0.2)) * (1.0 - t).powf(0.9)
            };
            head || tail(a) || tail(a + TAU / k)
        }
        // joined circles
        6 => {
            let near = |cx: f32, cy: f32| {
                let d = (x - cx).hypot(y - cy);
                (d - 0.94).abs() < 0.055
            };
            r < 0.97 && (near(0.94, 0.0) || near(-0.94, 0.0) || near(0.0, 0.94) || near(0.0, -0.94) || (r - 0.92).abs() < 0.05)
                || (c.way && x.abs() / 0.8 + y.abs() / 0.8 < 0.2)
        }
        // a tortoise's shell
        7 => {
            let hex = |s: f32| {
                let (x, y) = if c.way { (y, x) } else { (x, y) };
                x.abs() < s * 0.866 && (x.abs() * 0.5 + y.abs() * 0.866) < s * 0.866
            };
            let (u, v) = slice(x, y, 6.0, 0.0);
            (hex(0.98) && !hex(0.84)) || (hex(0.76) && !hex(0.69)) || u.hypot(v - 0.36) < 0.15 || r < 0.13
        }
        // waves, one behind the other
        8 => {
            if r > 0.96 {
                return false;
            }
            let rows = [0.96f32, 0.5, 0.04, -0.42];
            for (k, base) in rows.iter().enumerate() {
                let shift = if k % 2 == 0 { 0.0 } else { 0.5 };
                let u = ((x / 0.92 + shift + 0.5).rem_euclid(1.0) - 0.5) * 0.92;
                let d = u.hypot(y - base);
                if d < 0.5 {
                    return d > 0.41 || (d > 0.22 && d < 0.32) || d < 0.12;
                }
            }
            false
        }
        // a hollow square on its corner, or paulownia-like leaves around it
        _ => {
            let d = x.abs() + y.abs();
            let hollow = x.abs().max(y.abs()) < if c.way { 0.2 } else { 0.27 };
            (d < 0.92 && !hollow) && !(c.n % 2 == 0 && (d - 0.72).abs() < 0.035)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_address_has_the_same_crest() {
        assert_eq!(of("@anna:example.org"), of("@anna:example.org"));
        let all: std::collections::HashSet<String> = (0..60).map(|i| format!("{:?}", of(&format!("@p{i}:x.org")))).collect();
        assert!(all.len() > 45, "{}", all.len());
    }

    #[test]
    fn every_crest_has_ink_and_paper_and_stays_inside() {
        for kind in 0..10 {
            for n in 3..9 {
                for ring in 0..4 {
                    for way in [false, true] {
                        let c = Crest { kind, n, ring, way, turn: 0.0 };
                        let mut ink = 0;
                        for i in 0..1600 {
                            let (x, y) = ((i % 40) as f32 / 19.5 - 1.0, (i / 40) as f32 / 19.5 - 1.0);
                            if inked(&c, x, y) {
                                assert!(x.hypot(y) < 1.0, "{c:?} runs over");
                                ink += 1;
                            }
                        }
                        assert!((150..1150).contains(&ink), "{c:?}: {ink}");
                    }
                }
            }
        }
    }

    /// `cargo test crest_sheet -- --ignored` writes a sheet of them to look at.
    #[test]
    #[ignore]
    fn crest_sheet() {
        let mut sheet = image::RgbImage::from_pixel(80 * 16, 80 * 10, image::Rgb([238, 234, 226]));
        for k in 0..160u32 {
            let c = if k < 80 { Crest { kind: (k / 8) as u8, n: 3 + (k % 6) as u8, ring: (k % 4) as u8, way: k % 2 == 1, turn: 0.0 } } else { of(&format!("@p{k}:x.org")) };
            for p in 0..72 * 72 {
                let (x, y) = (p % 72, p / 72);
                let mut n = 0;
                for f in 0..9 {
                    n += u32::from(inked(&c, (x as f32 + (f % 3) as f32 / 3.0 + 0.16) / 36.0 - 1.0, (y as f32 + (f / 3) as f32 / 3.0 + 0.16) / 36.0 - 1.0));
                }
                let v = 238 - (n * 190 / 9) as u8;
                sheet.put_pixel(k % 16 * 80 + 4 + x, k / 16 * 80 + 4 + y, image::Rgb([v, v, v]));
            }
        }
        sheet.save(std::env::var("CREST_SHEET").unwrap_or_else(|_| "crests.png".into())).unwrap();
    }
}

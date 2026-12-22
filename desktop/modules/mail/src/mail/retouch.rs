//! What the quick editor does to a picture: turn it, mirror it, crop it, change
//! its light and colour, draw on it. Nothing here knows the window or the mail.
//!
//! An `Edit` is a list of wishes, never pixels: the same one is drawn on a
//! small copy while you work and on the whole picture when you save. The order
//! is fixed: light and colour, then what's drawn, then the turn, then the crop.
//! So a drawing sits on the picture itself and turns with it.

use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, RgbaImage, imageops};

/// A part of the picture as it's turned now, in shares of its width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Part {
    pub const WHOLE: Part = Part { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
}

/// Light and colour, each from -100 to 100. 0 leaves the picture as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone {
    pub light: f32,
    pub contrast: f32,
    pub colour: f32,
    pub warmth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Pen,
    /// A solid block: what's under it is gone from the copy.
    Cover,
}

/// Something drawn, in shares of the picture before it's turned.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub tool: Tool,
    pub ink: [u8; 3],
    /// The line's thickness, in shares of the picture's longer side.
    pub nib: f32,
    /// A line's points, or a block's two corners.
    pub points: Vec<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Quarter turns to the right, after the mirror.
    pub turns: u8,
    pub mirror: bool,
    pub crop: Part,
    pub tone: Tone,
    pub marks: Vec<Mark>,
}

impl Default for Edit {
    fn default() -> Self {
        Edit { turns: 0, mirror: false, crop: Part::WHOLE, tone: Tone::default(), marks: Vec::new() }
    }
}

impl Edit {
    pub fn turn_right(&mut self) {
        self.turns = (self.turns + 1) % 4;
        let c = self.crop;
        self.crop = Part { x: 1.0 - c.y - c.h, y: c.x, w: c.h, h: c.w };
    }

    pub fn turn_left(&mut self) {
        self.turns = (self.turns + 3) % 4;
        let c = self.crop;
        self.crop = Part { x: c.y, y: 1.0 - c.x - c.w, w: c.h, h: c.w };
    }

    /// Mirrors what's on screen, left to right.
    pub fn flip(&mut self) {
        self.turns = (4 - self.turns) % 4;
        self.mirror = !self.mirror;
        self.crop.x = 1.0 - self.crop.x - self.crop.w;
    }

    /// The turned picture's size, from the size it has unturned.
    pub fn turned(&self, w: u32, h: u32) -> (u32, u32) {
        if self.turns % 2 == 1 { (h, w) } else { (w, h) }
    }

    /// A point of the cropped picture on screen, as a point of the picture
    /// before the turn.
    pub fn under(&self, x: f32, y: f32) -> (f32, f32) {
        let (mut x, mut y) = (self.crop.x + x * self.crop.w, self.crop.y + y * self.crop.h);
        for _ in 0..self.turns {
            (x, y) = (y, 1.0 - x);
        }
        (if self.mirror { 1.0 - x } else { x }, y)
    }

    /// The crop in whole pixels: x, y, width, height.
    pub fn cut(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let edge = |at: f32, of: u32| ((at * of as f32).round().max(0.0) as u32).min(of);
        let (w, h) = (w.max(1), h.max(1));
        let (x0, y0) = (edge(self.crop.x, w).min(w - 1), edge(self.crop.y, h).min(h - 1));
        let (x1, y1) = (edge(self.crop.x + self.crop.w, w).max(x0 + 1), edge(self.crop.y + self.crop.h, h).max(y0 + 1));
        (x0, y0, x1 - x0, y1 - y0)
    }
}

// ── the crop's frame ────────────────────────────────────────────────────────

/// What the pointer holds of the frame: -1 the left (or top) edge, 1 the right
/// (or bottom) one, 0 neither. (0, 0) is the whole frame.
pub type Grip = (i8, i8);

/// The smallest crop, in shares.
const LEAST: f32 = 0.03;

/// What's under a point: an edge or a corner when it's within `reach` of one,
/// the frame itself inside it.
pub fn grip_at(c: Part, x: f32, y: f32, reach: (f32, f32)) -> Option<Grip> {
    let (rx, ry) = reach;
    if x < c.x - rx || x > c.x + c.w + rx || y < c.y - ry || y > c.y + c.h + ry {
        return None;
    }
    // the nearer edge, so a frame smaller than the reach can still be made larger
    let near = |at: f32, from: f32, len: f32, reach: f32| {
        let (a, b) = ((at - from).abs(), (at - from - len).abs());
        if a.min(b) > reach { 0 } else if a < b { -1 } else { 1 }
    };
    Some((near(x, c.x, c.w, rx), near(y, c.y, c.h, ry)))
}

/// The frame after its grip moved by `dx`, `dy`. `shape` is the width over the
/// height it keeps, in shares.
pub fn pulled(from: Part, grip: Grip, dx: f32, dy: f32, shape: Option<f32>) -> Part {
    let (gx, gy) = (grip.0 as f32, grip.1 as f32);
    let (right, bottom) = (from.x + from.w, from.y + from.h);
    if grip == (0, 0) {
        return Part { x: (from.x + dx).clamp(0.0, (1.0 - from.w).max(0.0)), y: (from.y + dy).clamp(0.0, (1.0 - from.h).max(0.0)), ..from };
    }
    let Some(shape) = shape else {
        let mut c = from;
        if grip.0 < 0 {
            c.x = (from.x + dx).clamp(0.0, (right - LEAST).max(0.0));
            c.w = right - c.x;
        } else if grip.0 > 0 {
            c.w = (from.w + dx).clamp(LEAST, (1.0 - from.x).max(LEAST));
        }
        if grip.1 < 0 {
            c.y = (from.y + dy).clamp(0.0, (bottom - LEAST).max(0.0));
            c.h = bottom - c.y;
        } else if grip.1 > 0 {
            c.h = (from.h + dy).clamp(LEAST, (1.0 - from.y).max(LEAST));
        }
        return c;
    };
    // the side opposite the grip stays; along an edge, the middle does
    let room = |g: i8, from: f32, len: f32| match g {
        1 => 1.0 - from,
        -1 => from + len,
        _ => 2.0 * (from + len / 2.0).min(1.0 - from - len / 2.0),
    };
    let (most_w, most_h) = (room(grip.0, from.x, from.w), room(grip.1, from.y, from.h));
    let (want_w, want_h) = (from.w + gx * dx, from.h + gy * dy);
    let w = match grip {
        (_, 0) => want_w,
        (0, _) => want_h * shape,
        _ => want_w.max(want_h * shape),
    };
    let w = w.max(LEAST.max(LEAST * shape)).min(most_w.min(most_h * shape));
    let h = w / shape;
    let place = |g: i8, from: f32, len: f32, new: f32| match g {
        1 => from,
        -1 => from + len - new,
        _ => from + (len - new) / 2.0,
    };
    Part { x: place(grip.0, from.x, from.w, w).max(0.0), y: place(grip.1, from.y, from.h, h).max(0.0), w, h }
}

/// The largest frame of a shape, as near as it can be to where the frame was.
pub fn shaped(from: Part, shape: f32) -> Part {
    let (w, h) = if shape >= 1.0 { (1.0, 1.0 / shape) } else { (shape, 1.0) };
    let (cx, cy) = (from.x + from.w / 2.0, from.y + from.h / 2.0);
    Part { x: (cx - w / 2.0).clamp(0.0, 1.0 - w), y: (cy - h / 2.0).clamp(0.0, 1.0 - h), w, h }
}

// ── light and colour ────────────────────────────────────────────────────────

/// The picture with a tone laid over it. Black stays black and white stays
/// white, unless it's made warmer or cooler.
fn tone(img: &mut RgbaImage, t: Tone) {
    if t == Tone::default() {
        return;
    }
    let part = |v: f32| (v / 100.0).clamp(-1.0, 1.0);
    let (light, contrast, colour, warmth) = (part(t.light), part(t.contrast), part(t.colour), part(t.warmth));
    let curve = |channel: usize| -> [u8; 256] {
        // warmer takes blue away and lifts red; cooler the other way round
        let (lift, gain) = match channel {
            0 => (warmth.max(0.0), 1.0 - 0.22 * (-warmth).max(0.0)),
            2 => ((-warmth).max(0.0), 1.0 - 0.22 * warmth.max(0.0)),
            _ => (0.0, 1.0),
        };
        let bend = 2f32.powf(-light - 0.3 * lift);
        std::array::from_fn(|i| {
            let v = (i as f32 / 255.0).powf(bend) * gain;
            let soft = |v: f32| v * v * (3.0 - 2.0 * v);
            let v = if contrast >= 0.0 { v + (soft(soft(v)) - v) * contrast } else { 0.5 + (v - 0.5) * (1.0 + 0.7 * contrast) };
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        })
    };
    let curves = [curve(0), curve(1), curve(2)];
    let keep = if colour < 0.0 { 1.0 + colour } else { 1.0 + 0.9 * colour };
    for p in img.pixels_mut() {
        let c: [u8; 3] = std::array::from_fn(|i| curves[i][p.0[i] as usize]);
        if colour == 0.0 {
            p.0[..3].copy_from_slice(&c);
        } else {
            let grey = 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
            for i in 0..3 {
                p.0[i] = (grey + (c[i] as f32 - grey) * keep).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

// ── drawing ─────────────────────────────────────────────────────────────────

fn draw(img: &mut RgbaImage, m: &Mark) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let at: Vec<(f32, f32)> = m.points.iter().map(|(x, y)| (x * w, y * h)).collect();
    match m.tool {
        Tool::Cover => {
            let (Some(a), Some(b)) = (at.first(), at.last()) else { return };
            // outward to whole pixels: nothing shows through at an edge
            let (x0, x1) = (a.0.min(b.0).clamp(0.0, w).floor() as u32, a.0.max(b.0).clamp(0.0, w).ceil() as u32);
            let (y0, y1) = (a.1.min(b.1).clamp(0.0, h).floor() as u32, a.1.max(b.1).clamp(0.0, h).ceil() as u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, image::Rgba([m.ink[0], m.ink[1], m.ink[2], 255]));
                }
            }
        }
        Tool::Pen => line(img, &smooth(&at), (m.nib * w.max(h)).max(1.0) / 2.0, m.ink),
    }
}

/// A line through the middles of the points it was given, bent toward each.
fn smooth(at: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if at.len() < 3 {
        return at.to_vec();
    }
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mut out = vec![at[0], mid(at[0], at[1])];
    for i in 1..at.len() - 1 {
        let (a, p, b) = (mid(at[i - 1], at[i]), at[i], mid(at[i], at[i + 1]));
        for n in 1..=6 {
            let t = n as f32 / 6.0;
            let (u, v, z) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
            out.push((u * a.0 + v * p.0 + z * b.0, u * a.1 + v * p.1 + z * b.1));
        }
    }
    out.push(at[at.len() - 1]);
    out
}

/// A round-ended line. Where it crosses itself it's no darker, so it's worked
/// out whole before any of it goes on the picture.
fn line(img: &mut RgbaImage, at: &[(f32, f32)], r: f32, ink: [u8; 3]) {
    let (w, h) = img.dimensions();
    let least = |f: fn(&(f32, f32)) -> f32| at.iter().map(f).fold(f32::MAX, f32::min);
    let most = |f: fn(&(f32, f32)) -> f32| at.iter().map(f).fold(f32::MIN, f32::max);
    if at.is_empty() || w == 0 || h == 0 {
        return;
    }
    let low = |v: f32, of: u32| ((v - r - 1.0).floor().max(0.0) as u32).min(of);
    let high = |v: f32, of: u32| ((v + r + 2.0).ceil().max(0.0) as u32).min(of);
    let (x0, x1, y0, y1) = (low(least(|p| p.0), w), high(most(|p| p.0), w), low(least(|p| p.1), h), high(most(|p| p.1), h));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let wide = (x1 - x0) as usize;
    let mut cover = vec![0u8; wide * (y1 - y0) as usize];
    let ends = if at.len() == 1 { vec![(at[0], at[0])] } else { at.windows(2).map(|p| (p[0], p[1])).collect() };
    for (a, b) in ends {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx * dx + dy * dy;
        for y in low(a.1.min(b.1), h).max(y0)..high(a.1.max(b.1), h).min(y1) {
            for x in low(a.0.min(b.0), w).max(x0)..high(a.0.max(b.0), w).min(x1) {
                let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                let t = if len > 0.0 { ((px * dx + py * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
                let far = ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt();
                let share = ((r + 0.5 - far).clamp(0.0, 1.0) * 255.0) as u8;
                let c = &mut cover[(y - y0) as usize * wide + (x - x0) as usize];
                *c = (*c).max(share);
            }
        }
    }
    for y in y0..y1 {
        for x in x0..x1 {
            let a = cover[(y - y0) as usize * wide + (x - x0) as usize] as u32;
            if a == 0 {
                continue;
            }
            let p = img.get_pixel_mut(x, y);
            for i in 0..3 {
                p.0[i] = ((ink[i] as u32 * a + p.0[i] as u32 * (255 - a) + 127) / 255) as u8;
            }
            p.0[3] = p.0[3].max(a as u8);
        }
    }
}

// ── all of it ───────────────────────────────────────────────────────────────

fn marked(mut img: RgbaImage, e: &Edit) -> RgbaImage {
    for m in &e.marks {
        draw(&mut img, m);
    }
    if e.mirror {
        imageops::flip_horizontal_in_place(&mut img);
    }
    match e.turns % 4 {
        1 => imageops::rotate90(&img),
        2 => {
            imageops::rotate180_in_place(&mut img);
            img
        }
        3 => imageops::rotate270(&img),
        _ => img,
    }
}

/// The picture with everything done to it.
pub fn finish(mut img: RgbaImage, e: &Edit) -> RgbaImage {
    tone(&mut img, e.tone);
    let img = marked(img, e);
    let (x, y, w, h) = e.cut(img.width(), img.height());
    if (w, h) == img.dimensions() { img } else { imageops::crop_imm(&img, x, y, w, h).to_image() }
}

/// The small copy you work on. Its light and colour are kept, so a line drawn
/// on it doesn't work them out again at every step.
pub struct Bench {
    img: RgbaImage,
    toned: Option<(Tone, RgbaImage)>,
}

impl Bench {
    pub fn new(img: RgbaImage) -> Self {
        Bench { img, toned: None }
    }

    /// Everything but the crop, which the page shows itself.
    pub fn show(&mut self, e: &Edit) -> RgbaImage {
        if e.tone == Tone::default() {
            self.toned = None;
            return marked(self.img.clone(), e);
        }
        if self.toned.as_ref().is_none_or(|(t, _)| *t != e.tone) {
            let mut img = self.img.clone();
            tone(&mut img, e.tone);
            self.toned = Some((e.tone, img));
        }
        marked(self.toned.as_ref().map(|(_, i)| i.clone()).unwrap_or_default(), e)
    }
}

// ── reading and writing pictures ────────────────────────────────────────────

/// A picture's pixels, the right way up.
pub struct Opened {
    pub img: DynamicImage,
    /// What its numbers mean as colours (a phone's wider reds and greens).
    pub profile: Option<Vec<u8>>,
}

/// Reads a picture. The limits keep a small file from unfolding into all the
/// memory there is; a phone's largest photos (108 megapixels) are within them.
pub fn read(bytes: &[u8]) -> Option<Opened> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut l = image::Limits::default();
    l.max_image_width = Some(20_000);
    l.max_image_height = Some(20_000);
    l.max_alloc = Some(480 * 1024 * 1024);
    r.limits(l);
    let mut d = r.into_decoder().ok()?;
    let (w, h) = d.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 120_000_000 {
        return None;
    }
    let turn = d.orientation().ok();
    // a profile for inks or greys doesn't fit the red, green and blue read here
    let profile = d.icc_profile().ok().flatten().filter(|p| p.get(16..20) == Some(b"RGB "));
    let mut img = DynamicImage::from_decoder(d).ok()?;
    if let Some(t) = turn {
        img.apply_orientation(t);
    }
    Some(Opened { img, profile })
}

/// What a copy can be written as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
}

impl Kind {
    pub fn ending(self) -> &'static str {
        match self {
            Kind::Jpeg => "jpg",
            Kind::Png => "png",
            Kind::Webp => "webp",
        }
    }

    /// The kind a file's name asks for.
    pub fn of_name(name: &str) -> Option<Kind> {
        match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => Some(Kind::Jpeg),
            "png" => Some(Kind::Png),
            "webp" => Some(Kind::Webp),
            _ => None,
        }
    }

    /// The kind an edited copy is, when nobody says: as it was for a JPEG or a
    /// PNG. A GIF becomes a PNG. A WebP becomes a JPEG, unless it has
    /// see-through parts.
    pub fn after(bytes: &[u8]) -> Kind {
        match image::guess_format(bytes) {
            Ok(ImageFormat::Jpeg) => Kind::Jpeg,
            Ok(ImageFormat::WebP) if !see_through(bytes) => Kind::Jpeg,
            _ => Kind::Png,
        }
    }
}

fn see_through(bytes: &[u8]) -> bool {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok().and_then(|r| r.into_decoder().ok()).is_some_and(|d| d.color_type().has_alpha())
}

/// The picture as a file. Only the pixels and what their colours mean go in:
/// not the place, the camera or the small copy the first file may have carried.
pub fn write(img: RgbaImage, kind: Kind, profile: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    fn put(img: DynamicImage, mut e: impl ImageEncoder, profile: Option<Vec<u8>>) -> Result<(), String> {
        if let Some(p) = profile {
            let _ = e.set_icc_profile(p);
        }
        img.write_with_encoder(e).map_err(|e| e.to_string())
    }
    let mut out = Vec::new();
    let clear = img.pixels().any(|p| p.0[3] < 255);
    let img = DynamicImage::ImageRgba8(img);
    match kind {
        Kind::Jpeg => {
            // a JPEG has no see-through parts: they turn white, as on paper
            let flat = if clear { on_white(img.into_rgba8()) } else { img.into_rgb8() };
            put(flat.into(), image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92), profile)?;
        }
        Kind::Png => put(if clear { img } else { img.into_rgb8().into() }, image::codecs::png::PngEncoder::new(&mut out), profile)?,
        Kind::Webp => put(if clear { img } else { img.into_rgb8().into() }, image::codecs::webp::WebPEncoder::new_lossless(&mut out), profile)?,
    }
    Ok(out)
}

fn on_white(img: RgbaImage) -> image::RgbImage {
    image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y).0;
        let a = p[3] as u32;
        image::Rgb(std::array::from_fn(|i| ((p[i] as u32 * a + 255 * (255 - a) + 127) / 255) as u8))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba};

    /// Every pixel different: x in red, y in green.
    fn grid(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| Rgba([(x * 20) as u8, (y * 20) as u8, 7, 255]))
    }

    fn near(a: Part, b: Part) -> bool {
        [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)].iter().all(|(a, b)| (a - b).abs() < 1e-4)
    }

    fn some_edits() -> Vec<Edit> {
        let mut all = vec![Edit::default()];
        for steps in ["r", "rr", "l", "f", "fr", "rf", "lf", "rrf", "frl", "rfrf", "flr"] {
            let mut e = Edit { crop: Part { x: 0.25, y: 0.5, w: 0.5, h: 0.25 }, ..Default::default() };
            for s in steps.chars() {
                match s {
                    'r' => e.turn_right(),
                    'l' => e.turn_left(),
                    _ => e.flip(),
                }
            }
            all.push(e);
        }
        all
    }

    #[test]
    fn a_turn_and_its_undoing_leave_the_picture_as_it_was() {
        let start = Edit { crop: Part { x: 0.1, y: 0.2, w: 0.3, h: 0.4 }, ..Default::default() };
        let mut e = start.clone();
        e.turn_right();
        assert_eq!(e.turned(8, 4), (4, 8));
        e.turn_left();
        assert!(near(e.crop, start.crop) && e.turns == 0);
        for _ in 0..4 {
            e.turn_right();
        }
        assert!(near(e.crop, start.crop) && e.turns == 0);
        e.turn_right();
        e.flip();
        e.flip();
        e.turn_left();
        assert!(near(e.crop, start.crop) && e.turns == 0 && !e.mirror);
        // what's on screen is mirrored, however it's turned
        let mut e = Edit::default();
        e.turn_right();
        let before = finish(grid(8, 4), &e);
        e.flip();
        assert_eq!(finish(grid(8, 4), &e), imageops::flip_horizontal(&before));
    }

    #[test]
    fn the_crop_follows_the_picture_as_it_turns() {
        // the same pixels are kept, whichever way they're shown
        let kept = |e: &Edit| {
            let mut p: Vec<[u8; 4]> = finish(grid(8, 8), e).pixels().map(|p| p.0).collect();
            p.sort();
            p
        };
        let edits = some_edits();
        for e in &edits[1..] {
            assert_eq!(kept(e), kept(&edits[1]), "{e:?}");
        }
    }

    #[test]
    fn a_point_on_screen_is_the_same_point_of_the_picture() {
        let img = grid(8, 4);
        for e in some_edits() {
            let shown = finish(img.clone(), &e);
            for y in 0..shown.height() {
                for x in 0..shown.width() {
                    let (sx, sy) = e.under((x as f32 + 0.5) / shown.width() as f32, (y as f32 + 0.5) / shown.height() as f32);
                    let from = img.get_pixel((sx * 8.0) as u32, (sy * 4.0) as u32);
                    assert_eq!(shown.get_pixel(x, y), from, "{e:?} at {x} {y}");
                }
            }
        }
    }

    #[test]
    fn the_frame_stays_on_the_picture() {
        let c = Part { x: 0.2, y: 0.2, w: 0.4, h: 0.4 };
        let inside = |p: Part| p.x >= -1e-4 && p.y >= -1e-4 && p.x + p.w <= 1.0001 && p.y + p.h <= 1.0001 && p.w >= LEAST - 1e-4 && p.h > 0.0;
        for gx in -1..=1 {
            for gy in -1..=1 {
                for shape in [None, Some(1.0), Some(0.4), Some(2.5)] {
                    let from = shape.map(|s| shaped(c, s)).unwrap_or(c);
                    for d in [-3.0, -0.3, -0.01, 0.0, 0.01, 0.3, 3.0] {
                        for (dx, dy) in [(d, d), (d, 0.0), (-d, d)] {
                            let p = pulled(from, (gx, gy), dx, dy, shape);
                            assert!(inside(p), "{gx} {gy} {shape:?} {dx} {dy}: {p:?}");
                            if let Some(s) = shape {
                                assert!((p.w / p.h - s).abs() < 1e-3, "{gx} {gy} {s} {dx} {dy}: {p:?}");
                            }
                        }
                    }
                }
            }
        }
        // the sides that aren't held stay where they are
        assert!(near(pulled(c, (-1, -1), 0.1, 0.05, None), Part { x: 0.3, y: 0.25, w: 0.3, h: 0.35 }));
        assert!(near(pulled(c, (1, 0), 0.1, 0.9, None), Part { x: 0.2, y: 0.2, w: 0.5, h: 0.4 }));
        assert!(near(pulled(c, (0, 0), 0.9, -0.1, None), Part { x: 0.6, y: 0.1, w: 0.4, h: 0.4 }));
        assert!(near(pulled(c, (1, 1), 0.1, 0.0, Some(1.0)), Part { x: 0.2, y: 0.2, w: 0.5, h: 0.5 }));
    }

    #[test]
    fn the_pointer_takes_what_is_under_it() {
        let c = Part { x: 0.2, y: 0.2, w: 0.6, h: 0.6 };
        let r = (0.03, 0.03);
        assert_eq!(grip_at(c, 0.21, 0.19, r), Some((-1, -1)));
        assert_eq!(grip_at(c, 0.79, 0.5, r), Some((1, 0)));
        assert_eq!(grip_at(c, 0.5, 0.81, r), Some((0, 1)));
        assert_eq!(grip_at(c, 0.5, 0.5, r), Some((0, 0)));
        assert_eq!(grip_at(c, 0.05, 0.5, r), None);
    }

    #[test]
    fn a_shape_is_the_largest_that_fits_near_the_frame() {
        assert!(near(shaped(Part::WHOLE, 2.0), Part { x: 0.0, y: 0.25, w: 1.0, h: 0.5 }));
        assert!(near(shaped(Part { x: 0.8, y: 0.8, w: 0.2, h: 0.2 }, 0.5), Part { x: 0.5, y: 0.0, w: 0.5, h: 1.0 }));
    }

    #[test]
    fn light_and_colour() {
        let one = |c: [u8; 3], t: Tone| {
            let mut i = RgbaImage::from_pixel(1, 1, Rgba([c[0], c[1], c[2], 200]));
            tone(&mut i, t);
            i.get_pixel(0, 0).0
        };
        let grey = [120, 120, 120];
        assert_eq!(one([12, 130, 250], Tone::default()), [12, 130, 250, 200]);
        let brighter = one(grey, Tone { light: 40.0, ..Default::default() });
        let darker = one(grey, Tone { light: -40.0, ..Default::default() });
        assert!(brighter[0] > 130 && darker[0] < 110, "{brighter:?} {darker:?}");
        for v in [0, 255] {
            let t = Tone { light: 70.0, contrast: 60.0, colour: 50.0, warmth: 0.0 };
            assert_eq!(one([v; 3], t), [v, v, v, 200], "black and white stay");
        }
        let strong = Tone { contrast: 80.0, ..Default::default() };
        assert!(one([60; 3], strong)[0] < 60 && one([200; 3], strong)[0] > 200);
        let warm = one(grey, Tone { warmth: 60.0, ..Default::default() });
        let cool = one(grey, Tone { warmth: -60.0, ..Default::default() });
        assert!(warm[0] > warm[2] && cool[2] > cool[0], "{warm:?} {cool:?}");
        let none = one([200, 40, 90], Tone { colour: -100.0, ..Default::default() });
        assert!(none[0] == none[1] && none[1] == none[2], "{none:?}");
    }

    #[test]
    fn what_is_covered_is_gone() {
        let img = RgbaImage::from_fn(200, 120, |x, y| Rgba([(x % 256) as u8, (y * 2) as u8, 200, 255]));
        let cover = Mark { tool: Tool::Cover, ink: [0, 0, 0], nib: 0.0, points: vec![(0.61, 0.7), (0.253, 0.204)] };
        let mut e = Edit { marks: vec![cover], ..Default::default() };
        e.turn_right();
        let out = finish(img, &e);
        assert_eq!(out.dimensions(), (120, 200));
        // turned: x is 1 - y, y is x
        for y in 51..122 {
            for x in 36..95 {
                assert_eq!(out.get_pixel(x, y).0, [0, 0, 0, 255], "{x} {y}");
            }
        }
        assert_ne!(out.get_pixel(30, 100).0, [0, 0, 0, 255]);
    }

    #[test]
    fn a_line_is_as_thick_as_its_nib_and_even_where_it_crosses() {
        let white = RgbaImage::from_pixel(100, 100, Rgba([255; 4]));
        let pen = |points: Vec<(f32, f32)>| Edit { marks: vec![Mark { tool: Tool::Pen, ink: [200, 0, 0], nib: 0.1, points }], ..Default::default() };
        let out = finish(white.clone(), &pen(vec![(0.1, 0.5), (0.9, 0.5)]));
        let thick = (0..100).filter(|y| out.get_pixel(50, *y).0[1] < 128).count();
        assert_eq!(thick, 10);
        assert_eq!(out.get_pixel(50, 50).0, [200, 0, 0, 255]);
        assert_eq!(out.get_pixel(50, 40).0, [255; 4]);
        // a dot, and lines that leave the picture, are nothing to fall over
        assert_eq!(finish(white.clone(), &pen(vec![(0.5, 0.5)])).get_pixel(50, 50).0, [200, 0, 0, 255]);
        finish(white.clone(), &pen(vec![(-0.5, -0.5), (1.5, 1.5), (3.0, 3.0)]));
        finish(white, &pen(vec![(2.0, 2.0), (3.0, 3.0)]));
    }

    #[test]
    fn the_bench_shows_what_is_saved() {
        let img = grid(12, 8);
        let mut e = Edit { tone: Tone { light: 30.0, colour: -40.0, ..Default::default() }, ..Default::default() };
        e.marks.push(Mark { tool: Tool::Pen, ink: [1, 2, 3], nib: 0.2, points: vec![(0.1, 0.1), (0.5, 0.9), (0.9, 0.2)] });
        e.turn_left();
        let mut bench = Bench::new(img.clone());
        assert_eq!(bench.show(&e), finish(img.clone(), &e));
        assert_eq!(bench.show(&e), finish(img.clone(), &e), "the second time too");
        e.tone.light = -10.0;
        assert_eq!(bench.show(&e), finish(img.clone(), &e));
        e.tone = Tone::default();
        assert_eq!(bench.show(&e), finish(img, &e));
    }

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let img = RgbImage::from_fn(w, h, |x, _| if x < w / 2 { Rgb([230, 30, 30]) } else { Rgb([30, 30, 230]) });
        DynamicImage::from(img).write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)).unwrap();
        out
    }

    /// The JPEG with an EXIF note: held a quarter turn round, and where it was.
    fn with_note(jpeg: &[u8]) -> Vec<u8> {
        let mut note = b"Exif\0\0II*\0\x08\0\0\0".to_vec();
        // two entries: the orientation (6: turn it right), and the camera's make
        note.extend([2, 0]);
        note.extend([0x0f, 0x01, 2, 0, 16, 0, 0, 0, 38, 0, 0, 0]);
        note.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        note.extend([0; 4]);
        note.extend(b"SecretCameraHere");
        let mut out = jpeg[..2].to_vec();
        out.extend([0xff, 0xe1]);
        out.extend(((note.len() + 2) as u16).to_be_bytes());
        out.extend(note);
        out.extend(&jpeg[2..]);
        out
    }

    #[test]
    fn a_photo_comes_the_right_way_up_and_leaves_its_notes_behind() {
        let b = with_note(&jpeg(40, 20));
        assert!(b.windows(12).any(|w| w == b"SecretCamera"));
        let o = read(&b).unwrap();
        let img = o.img.into_rgba8();
        assert_eq!(img.dimensions(), (20, 40));
        assert!(img.get_pixel(10, 5).0[0] > 180 && img.get_pixel(10, 35).0[2] > 180);
        for kind in [Kind::Jpeg, Kind::Png, Kind::Webp] {
            let out = write(img.clone(), kind, None).unwrap();
            assert_eq!(Kind::of_name(&format!("x.{}", kind.ending())), Some(kind));
            assert!(!out.windows(4).any(|w| w == b"Exif" || w == b"Secr"), "{kind:?}");
            let again = read(&out).unwrap().img;
            assert_eq!((again.width(), again.height()), (20, 40), "{kind:?}: not turned twice");
        }
    }

    #[test]
    fn colours_keep_their_meaning() {
        let mut profile = vec![0u8; 200];
        profile[16..20].copy_from_slice(b"RGB ");
        let img = grid(8, 4);
        for kind in [Kind::Jpeg, Kind::Png, Kind::Webp] {
            let out = write(img.clone(), kind, Some(profile.clone())).unwrap();
            assert_eq!(read(&out).unwrap().profile, Some(profile.clone()), "{kind:?}");
        }
        profile[16..20].copy_from_slice(b"CMYK");
        let out = write(img, Kind::Jpeg, Some(profile)).unwrap();
        assert_eq!(read(&out).unwrap().profile, None);
    }

    #[test]
    fn a_copy_is_the_kind_it_was() {
        assert_eq!(Kind::after(&jpeg(8, 8)), Kind::Jpeg);
        let whole = grid(8, 8);
        let mut holes = whole.clone();
        holes.get_pixel_mut(0, 0).0[3] = 0;
        assert_eq!(Kind::after(&write(whole.clone(), Kind::Png, None).unwrap()), Kind::Png);
        assert_eq!(Kind::after(&write(whole, Kind::Webp, None).unwrap()), Kind::Jpeg);
        assert_eq!(Kind::after(&write(holes.clone(), Kind::Webp, None).unwrap()), Kind::Png);
        assert_eq!(Kind::after(b"GIF89a"), Kind::Png);
        // see-through parts are white in a JPEG, not black
        let flat = read(&write(RgbaImage::new(8, 8), Kind::Jpeg, None).unwrap()).unwrap().img.into_rgb8();
        assert!(flat.pixels().all(|p| p.0.iter().all(|v| *v > 250)));
    }

    #[test]
    fn a_picture_that_says_it_is_huge_is_refused() {
        assert!(read(b"not a picture").is_none());
        let mut huge = write(grid(4, 4), Kind::Png, None).unwrap();
        huge[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        assert!(read(&huge).is_none());
    }
}

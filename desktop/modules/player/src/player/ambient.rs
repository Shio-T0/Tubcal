//! The light around the picture. A few times a minute the renderer reads a
//! small copy of the frame on screen; here it becomes a soft glow in the
//! picture's colours, wider and taller than the picture, fading out at its
//! edges. The theatre lays it behind the picture, so the dark around the screen
//! takes on the scene's light. Before the first frame, the poster does the same.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// The colours are read at this many points across and down the picture.
const GX: usize = 32;
const GY: usize = 18;
/// The glow: the picture's part of it, and the whole of it.
const FRAME_W: usize = 48;
const FRAME_H: usize = 27;
const CANVAS_W: usize = 96;
const CANVAS_H: usize = 51;
const OX: usize = (CANVAS_W - FRAME_W) / 2;
const OY: usize = (CANVAS_H - FRAME_H) / 2;

/// Average `px` (RGBA, `w`×`h`, rows top down) into the GX×GY grid.
fn grid(px: &[u8], w: usize, h: usize) -> Option<Vec<[f32; 3]>> {
    if w == 0 || h == 0 || px.len() < w * h * 4 {
        return None;
    }
    let mut out = vec![[0f32; 3]; GX * GY];
    // big pictures (a poster) are read every few pixels: plenty for an average
    let step = ((w / (GX * 8)).max(1)).min((h / (GY * 8)).max(1));
    for gy in 0..GY {
        let (y0, y1) = (gy * h / GY, ((gy + 1) * h / GY).max(gy * h / GY + 1).min(h));
        for gx in 0..GX {
            let (x0, x1) = (gx * w / GX, ((gx + 1) * w / GX).max(gx * w / GX + 1).min(w));
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let i = (y * w + x) * 4;
                    r += px[i] as u32;
                    g += px[i + 1] as u32;
                    b += px[i + 2] as u32;
                    n += 1;
                    x += step;
                }
                y += step;
            }
            let n = n.max(1) as f32;
            out[gy * GX + gx] = [r as f32 / n, g as f32 / n, b as f32 / n];
        }
    }
    Some(out)
}

/// The grid's colour at (u, v), both 0..1, between its points.
fn at(g: &[[f32; 3]], u: f32, v: f32) -> [f32; 3] {
    let x = (u * GX as f32 - 0.5).clamp(0.0, (GX - 1) as f32);
    let y = (v * GY as f32 - 0.5).clamp(0.0, (GY - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(GX - 1), (y0 + 1).min(GY - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let p = |xx: usize, yy: usize| g[yy * GX + xx];
    let mut c = [0f32; 3];
    for (k, ck) in c.iter_mut().enumerate() {
        let top = p(x0, y0)[k] * (1.0 - fx) + p(x1, y0)[k] * fx;
        let bot = p(x0, y1)[k] * (1.0 - fx) + p(x1, y1)[k] * fx;
        *ck = top * (1.0 - fy) + bot * fy;
    }
    c
}

/// One box blur pass along rows, then along columns, of premultiplied RGBA.
fn blur(buf: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
    let mut tmp = vec![[0f32; 4]; w * h];
    let n = (2 * r + 1) as f32;
    for y in 0..h {
        for x in 0..w {
            let mut s = [0f32; 4];
            for d in 0..=2 * r {
                let xx = (x + d).saturating_sub(r).min(w - 1);
                let p = buf[y * w + xx];
                for k in 0..4 {
                    s[k] += p[k];
                }
            }
            tmp[y * w + x] = s.map(|v| v / n);
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut s = [0f32; 4];
            for d in 0..=2 * r {
                let yy = (y + d).saturating_sub(r).min(h - 1);
                let p = tmp[yy * w + x];
                for k in 0..4 {
                    s[k] += p[k];
                }
            }
            buf[y * w + x] = s.map(|v| v / n);
        }
    }
}

/// The glow as straight RGBA, CANVAS_W×CANVAS_H, from a picture's pixels.
fn glow_pixels(px: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let g = grid(px, w, h)?;
    let mut buf = vec![[0f32; 4]; CANVAS_W * CANVAS_H];
    let (mx, my) = (OX as f32, OY as f32);
    for cy in 0..CANVAS_H {
        for cx in 0..CANVAS_W {
            let u = (cx as f32 + 0.5 - OX as f32) / FRAME_W as f32;
            let v = (cy as f32 + 0.5 - OY as f32) / FRAME_H as f32;
            // how far outside the picture, as a share of the room around it
            let dx = (-u).max(u - 1.0).max(0.0) * FRAME_W as f32 / mx;
            let dy = (-v).max(v - 1.0).max(0.0) * FRAME_H as f32 / my;
            let d = (dx * dx + dy * dy).sqrt();
            let a = (1.0 - d).clamp(0.0, 1.0).powf(2.2);
            let c = at(&g, u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
            // a calmer light than the picture: a little less colour, a little less bright
            let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let c = c.map(|ch| (ch * 0.82 + luma * 0.18) * 0.92 / 255.0);
            buf[cy * CANVAS_W + cx] = [c[0] * a, c[1] * a, c[2] * a, a];
        }
    }
    for _ in 0..3 {
        blur(&mut buf, CANVAS_W, CANVAS_H, 3);
    }
    let mut out = Vec::with_capacity(CANVAS_W * CANVAS_H * 4);
    for p in buf {
        let a = p[3];
        let un = |v: f32| if a > 1e-4 { (v / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        out.extend_from_slice(&[un(p[0]), un(p[1]), un(p[2]), (a * 255.0).round().clamp(0.0, 255.0) as u8]);
    }
    Some(out)
}

/// The glow, ready to show.
pub fn glow(px: &[u8], w: usize, h: usize) -> Option<Image> {
    let rgba = glow_pixels(px, w, h)?;
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, CANVAS_W as u32, CANVAS_H as u32);
    Some(Image::from_rgba8(buf))
}

/// The glow from a picture already loaded (the poster).
pub fn glow_of(img: &Image) -> Option<Image> {
    let buf = img.to_rgba8()?;
    glow(buf.as_bytes(), buf.width() as usize, buf.height() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let c = f(x, y);
                v.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        v
    }

    fn px(g: &[u8], x: usize, y: usize) -> [u8; 4] {
        let i = (y * CANVAS_W + x) * 4;
        [g[i], g[i + 1], g[i + 2], g[i + 3]]
    }

    #[test]
    fn the_light_fades_out_before_the_edges() {
        let p = picture(128, 72, |_, _| [200, 120, 60]);
        let g = glow_pixels(&p, 128, 72).unwrap();
        assert_eq!(g.len(), CANVAS_W * CANVAS_H * 4);
        for (x, y) in [(0, 0), (CANVAS_W - 1, 0), (0, CANVAS_H - 1), (CANVAS_W - 1, CANVAS_H - 1)] {
            assert!(px(&g, x, y)[3] < 8, "corner {x},{y} is lit: {:?}", px(&g, x, y));
        }
        // the middle is the picture's own colour, calmed
        let mid = px(&g, CANVAS_W / 2, CANVAS_H / 2);
        assert!(mid[3] > 240);
        assert!(mid[0] > mid[1] && mid[1] > mid[2], "{mid:?}");
        // just outside the picture it's still bright
        assert!(px(&g, OX - 2, CANVAS_H / 2)[3] > 120);
    }

    #[test]
    fn each_side_takes_its_own_colour() {
        // red on the left half, blue on the right
        let p = picture(128, 72, |x, _| if x < 64 { [220, 20, 20] } else { [20, 20, 220] });
        let g = glow_pixels(&p, 128, 72).unwrap();
        let left = px(&g, OX - 4, CANVAS_H / 2);
        let right = px(&g, OX + FRAME_W + 3, CANVAS_H / 2);
        assert!(left[0] > left[2] * 2, "{left:?}");
        assert!(right[2] > right[0] * 2, "{right:?}");
    }

    #[test]
    fn the_top_of_the_picture_lights_the_top() {
        // white sky over a black field
        let p = picture(128, 72, |_, y| if y < 36 { [240, 240, 240] } else { [0, 0, 0] });
        let g = glow_pixels(&p, 128, 72).unwrap();
        let above = px(&g, CANVAS_W / 2, OY - 3);
        let below = px(&g, CANVAS_W / 2, OY + FRAME_H + 2);
        assert!(above[0] > 150 && above[3] > 60, "{above:?}");
        assert!(below[0] < 40, "{below:?}");
    }

    #[test]
    fn a_big_picture_or_nothing() {
        let p = picture(1280, 720, |_, _| [90, 90, 90]);
        assert!(glow_pixels(&p, 1280, 720).is_some());
        assert!(glow_pixels(&[], 0, 0).is_none());
        assert!(glow_pixels(&[1, 2, 3], 4, 4).is_none());
    }
}

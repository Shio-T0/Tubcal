//! What's drawn over the board: arrows, and where a note about a move stands so
//! it doesn't cover what it's about. All of it in squares, from the board's upper
//! left corner.

use shakmaty::Square;

type At = (f32, f32);

/// The upper left corner of a square.
pub fn at(sq: Square, flipped: bool) -> At {
    let (f, r) = (sq.file() as i32 as f32, sq.rank() as i32 as f32);
    if flipped { (7.0 - f, r) } else { (f, 7.0 - r) }
}

/// Half the shaft, half the head, the head's length, and how far from the middle
/// of its square an arrow begins.
const SHAFT: f32 = 0.085;
const HEAD: f32 = 0.235;
const LONG: f32 = 0.36;
const BEGIN: f32 = 0.30;

/// An arrow's outline, as the commands of a path. A knight's goes round the corner.
pub fn arrow(from: Square, to: Square, flipped: bool) -> String {
    let mid = |s| {
        let (x, y) = at(s, flipped);
        (x + 0.5, y + 0.5)
    };
    let (a, b) = (mid(from), mid(to));
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let corner = match (dx.abs() as i32, dy.abs() as i32) {
        (2, 1) => Some((b.0, a.1)),
        (1, 2) => Some((a.0, b.1)),
        _ => None,
    };
    let way = |p: At, q: At| {
        let l = (q.0 - p.0).hypot(q.1 - p.1).max(0.001);
        ((q.0 - p.0) / l, (q.1 - p.1) / l)
    };
    let (d1, d2) = (way(a, corner.unwrap_or(b)), way(corner.unwrap_or(a), b));
    // the point beside another: so far along a direction, so far across it
    let by = |p: At, d: At, along: f32, across: f32| (p.0 + d.0 * along - d.1 * across, p.1 + d.1 * along + d.0 * across);
    let mut round = vec![by(a, d1, BEGIN, SHAFT)];
    let bend = |s: f32| corner.map(|c| by(by(c, d1, 0.0, s), d2, 0.0, s));
    round.extend(bend(SHAFT));
    round.extend([by(b, d2, -LONG, SHAFT), by(b, d2, -LONG, HEAD), b, by(b, d2, -LONG, -HEAD), by(b, d2, -LONG, -SHAFT)]);
    round.extend(bend(-SHAFT));
    round.push(by(a, d1, BEGIN, -SHAFT));
    let mut out = String::new();
    for (i, p) in round.iter().enumerate() {
        out += &format!("{} {:.3} {:.3} ", if i == 0 { "M" } else { "L" }, p.0, p.1);
    }
    // the end you began at is round
    out + &format!("A {SHAFT} {SHAFT} 0 0 0 {:.3} {:.3} Z", round[0].0, round[0].1)
}

/// The squares an arrow passes over, without its two ends.
pub fn way(from: Square, to: Square) -> Vec<Square> {
    let (f, r) = (from.file() as i32, from.rank() as i32);
    let (df, dr) = (to.file() as i32 - f, to.rank() as i32 - r);
    let on = |f: i32, r: i32| Square::from_coords(shakmaty::File::new(f as u32), shakmaty::Rank::new(r as u32));
    let n = df.abs().max(dr.abs());
    if df.abs().min(dr.abs()) == 1 && n == 2 {
        // round the corner, the longer leg first
        return if df.abs() == 2 { vec![on(f + df / 2, r), on(f + df, r)] } else { vec![on(f, r + dr / 2), on(f, r + dr)] };
    }
    (1..n).map(|i| on(f + (df * i) / n, r + (dr * i) / n)).collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Perch {
    pub x: f32,
    pub y: f32,
    /// Where it stands from its square: 0 above, 1 below, 2 left, 3 right.
    pub side: i32,
    /// How far along its edge it points at the square.
    pub tip: f32,
}

/// Between the note and its square. The sign on the square's corner needs as much.
const GAP: f32 = 0.30;

/// Where a note of this size stands best beside a square: over as little as can be
/// of the others, each with what it costs to cover it. It may go past the board by
/// `left` and `right`.
pub fn perch(size: At, about: Square, others: &[(Square, f32)], (left, right): At, flipped: bool) -> Perch {
    let (w, h) = size;
    let (cx, cy) = at(about, flipped);
    let over = |x: f32, y: f32, s: &Square| {
        let (a, b) = at(*s, flipped);
        ((x + w).min(a + 1.0) - x.max(a)).max(0.0) * ((y + h).min(b + 1.0) - y.max(b)).max(0.0)
    };
    let mut best: Option<(f32, Perch)> = None;
    let along = [0.5, 0.32, 0.68, 0.18, 0.82, 0.08, 0.92];
    for side in 0..4 {
        for (n, t) in along.iter().enumerate() {
            let (x, y) = match side {
                0 => (cx + 0.5 - w * t, cy - h - GAP),
                1 => (cx + 0.5 - w * t, cy + 1.0 + GAP),
                2 => (cx - w - GAP, cy + 0.5 - h * t),
                _ => (cx + 1.0 + GAP, cy + 0.5 - h * t),
            };
            // out of bounds: as far in as it has to be, but still beside its square
            let (x, y) = match side {
                0 | 1 => (x.clamp(-left, (8.0 + right - w).max(-left)), y),
                _ => (x, y.clamp(0.0, (8.0 - h).max(0.0))),
            };
            let out = (-left - x).max(0.0) + (x + w - 8.0 - right).max(0.0) + (-y).max(0.0) + (y + h - 8.0).max(0.0);
            let cost = out * 100.0
                + others.iter().map(|(s, dear)| over(x, y, s) * dear).sum::<f32>()
                + n as f32 * 0.05
                + side as f32 * 0.02;
            if best.as_ref().is_none_or(|b| cost < b.0) {
                let tip = if side < 2 { cx + 0.5 - x } else { cy + 0.5 - y };
                best = Some((cost, Perch { x, y, side, tip }));
            }
        }
    }
    let mut p = best.expect("there are always sides to try").1;
    // no side has room for it: on the board all the same
    p.x = p.x.clamp(-left, (8.0 + right - w).max(-left));
    p.y = p.y.clamp(0.0, (8.0 - h).max(0.0));
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(path: &str) -> Vec<At> {
        let n: Vec<f32> = path.split("A ").next().unwrap().split(' ').filter_map(|t| t.parse().ok()).collect();
        n.chunks(2).map(|c| (c[0], c[1])).collect()
    }

    #[test]
    fn an_arrow_points_at_the_middle() {
        let p = points(&arrow(Square::A1, Square::A8, false));
        assert_eq!((p.len(), p[3]), (7, (0.5, 0.5)));
        assert_eq!(points(&arrow(Square::A1, Square::A8, true))[3], (7.5, 7.5));
        // a knight's has a corner on each side of its shaft, on the longer leg's end
        let k = points(&arrow(Square::G1, Square::F3, false));
        assert_eq!((k.len(), k[4]), (9, (5.5, 5.5)));
        assert!([k[1], k[7]].iter().all(|c| (c.0 - 6.5).abs() < 0.1 && (c.1 - 5.5).abs() < 0.1), "{k:?}");
    }

    #[test]
    fn an_arrow_passes_over() {
        assert_eq!(way(Square::D1, Square::D4), [Square::D2, Square::D3]);
        assert_eq!(way(Square::H1, Square::E4), [Square::G2, Square::F3]);
        assert_eq!(way(Square::G1, Square::F3), [Square::G2, Square::G3]);
        assert_eq!(way(Square::E1, Square::E2), []);
    }

    #[test]
    fn a_note_covers_nothing_it_is_about() {
        let size = (3.6, 1.5);
        for about in Square::ALL {
            for (n, from) in Square::ALL.into_iter().enumerate().filter(|(n, s)| n % 5 == 0 && *s != about) {
                let other = Square::ALL[(n * 7 + 3) % 64];
                let p = perch(size, about, &[(from, 12.0), (other, 12.0)], (0.4, 0.4), n % 2 == 0);
                assert!(p.x >= -0.401 && p.x + size.0 <= 8.401 && p.y >= 0.0 && p.y + size.1 <= 8.0, "{about} {p:?}");
                let (cx, cy) = at(about, n % 2 == 0);
                let apart = p.x >= cx + 1.0 || p.x + size.0 <= cx || p.y >= cy + 1.0 || p.y + size.1 <= cy;
                assert!(apart, "{about} {p:?}");
                let edge = if p.side < 2 { size.0 } else { size.1 };
                assert!(p.tip > 0.0 && p.tip < edge, "{about} {p:?}");
            }
        }
    }
}

//! Where everybody is on the window. Only numbers, so that it can be tried without one.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

const GAP: f32 = 12.0;
/// A camera's picture is this much wider than high.
const WIDE: f32 = 16.0 / 9.0;

/// Everybody alike, as large as they go. The last row is in the middle.
pub fn grid(n: usize, area: Rect, wide: f32) -> Vec<Rect> {
    if n == 0 || area.w <= 0.0 || area.h <= 0.0 {
        return vec![];
    }
    let size = |cols: usize| {
        let rows = n.div_ceil(cols);
        let w = (area.w - GAP * (cols - 1) as f32) / cols as f32;
        let h = (area.h - GAP * (rows - 1) as f32) / rows as f32;
        // never so flat or so narrow that a face is cut off
        let (w, h) = (w.min(h * wide.max(1.0) * 1.15), h.min(w / (wide * 0.72)));
        (w.max(1.0), h.max(1.0), rows)
    };
    let cols = (1..=n).max_by(|a, b| area_of(size(*a)).total_cmp(&area_of(size(*b)))).unwrap_or(1);
    let (w, h, rows) = size(cols);
    let top = area.y + (area.h - (h * rows as f32 + GAP * (rows - 1) as f32)) / 2.0;
    (0..n)
        .map(|i| {
            let (row, col) = (i / cols, i % cols);
            let here = if row == rows - 1 { n - row * cols } else { cols };
            let left = area.x + (area.w - (w * here as f32 + GAP * (here - 1) as f32)) / 2.0;
            Rect { x: left + col as f32 * (w + GAP), y: top + row as f32 * (h + GAP), w, h }
        })
        .collect()
}

fn area_of((w, h, _): (f32, f32, usize)) -> f32 {
    w * h
}

/// One large and the others in a row beside it, or under it on a narrow window. Those
/// that don't fit any more are nowhere (nothing wide).
pub fn beside(others: usize, area: Rect) -> (Rect, Vec<Rect>) {
    if others == 0 {
        return (area, vec![]);
    }
    let across = area.w >= area.h * 1.25;
    let (w, h) = if across {
        let w = (area.w * 0.19).clamp(120.0, 236.0);
        (w, w / WIDE)
    } else {
        let h = (area.h * 0.17).clamp(72.0, 128.0);
        (h * WIDE, h)
    };
    let (step, room, large) = if across {
        (h + GAP, area.h, Rect { w: area.w - w - GAP, ..area })
    } else {
        (w + GAP, area.w, Rect { h: area.h - h - GAP, ..area })
    };
    let fits = (((room + GAP) / step).floor() as usize).max(1);
    let shown = others.min(fits);
    let from = (room - (step * shown as f32 - GAP)) / 2.0;
    let place = |i: usize| {
        let at = from + i as f32 * step;
        if across { Rect { x: area.x + area.w - w, y: area.y + at, w, h } } else { Rect { x: area.x + at, y: area.y + area.h - h, w, h } }
    };
    (large, (0..others).map(|i| if i < shown { place(i) } else { Rect::default() }).collect())
}

/// The two of you: the other one has the window, you're in the corner.
pub fn two(area: Rect) -> (Rect, Rect) {
    let w = (area.w * 0.2).clamp(132.0, 260.0).min(area.w * 0.4);
    let h = w / WIDE;
    (area, Rect { x: area.x + area.w - w - GAP, y: area.y + area.h - h - GAP, w, h })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect { x: 20.0, y: 60.0, w: 1200.0, h: 640.0 };

    fn inside(r: &Rect, a: &Rect) -> bool {
        r.x >= a.x - 0.5 && r.y >= a.y - 0.5 && r.x + r.w <= a.x + a.w + 0.5 && r.y + r.h <= a.y + a.h + 0.5
    }
    fn apart(a: &Rect, b: &Rect) -> bool {
        a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5 || a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5
    }

    #[test]
    fn nobody_is_cut_off_or_covered() {
        let tall = Rect { x: 0.0, y: 0.0, w: 380.0, h: 700.0 };
        for area in [WINDOW, tall] {
            for n in 1..=24 {
                let g = grid(n, area, WIDE);
                assert_eq!(g.len(), n);
                for (i, a) in g.iter().enumerate() {
                    assert!(inside(a, &area), "{n}: {a:?}");
                    assert!(g[..i].iter().all(|b| apart(a, b)), "{n}: {a:?}");
                }
                let (large, small) = beside(n, area);
                let seen: Vec<_> = small.iter().filter(|r| r.w > 0.0).chain([&large]).collect();
                assert!(seen.len() > 1);
                for (i, a) in seen.iter().enumerate() {
                    assert!(inside(a, &area) && a.w > 40.0 && a.h > 40.0, "{n}: {a:?}");
                    assert!(seen[..i].iter().all(|b| apart(a, b)), "{n}: {a:?}");
                }
            }
        }
    }

    #[test]
    fn a_wide_window_puts_two_side_by_side_and_a_tall_one_over_each_other() {
        let g = grid(2, WINDOW, WIDE);
        assert!(g[0].y == g[1].y && g[0].x < g[1].x);
        let g = grid(2, Rect { x: 0.0, y: 0.0, w: 380.0, h: 700.0 }, WIDE);
        assert!(g[0].x == g[1].x && g[0].y < g[1].y);
    }

    #[test]
    fn the_last_row_is_in_the_middle() {
        let g = grid(5, WINDOW, WIDE);
        let middle = |r: &[Rect]| (r[0].x + r[r.len() - 1].x + r[0].w) / 2.0;
        assert!((middle(&g[..3]) - middle(&g[3..])).abs() < 0.5);
    }

    #[test]
    fn a_shared_screen_has_most_of_the_window() {
        let (large, small) = beside(3, WINDOW);
        assert!(large.w * large.h > WINDOW.w * WINDOW.h * 0.75);
        assert_eq!(small.iter().filter(|r| r.w > 0.0).count(), 3);
        assert_eq!(beside(0, WINDOW), (WINDOW, vec![]));
        // more than fit: the rest aren't drawn, and aren't fetched
        assert!(beside(30, WINDOW).1.iter().filter(|r| r.w > 0.0).count() < 30);
    }

    #[test]
    fn you_are_in_the_corner() {
        let (other, me) = two(WINDOW);
        assert!(other == WINDOW && inside(&me, &WINDOW) && me.x > 900.0 && me.y > 400.0);
    }

    #[test]
    fn no_window_no_places() {
        assert!(grid(3, Rect::default(), WIDE).is_empty());
        assert!(grid(0, WINDOW, WIDE).is_empty());
    }
}

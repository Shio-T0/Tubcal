//! The pieces on the page. Each keeps its row for the whole game, so a move is
//! one piece gliding and a capture is one fading, forwards and backwards.

use crate::Man;
use shakmaty::{Chess, Color, Position, Role, Square};
use slint::{Model, ModelRc, VecModel};
use std::rc::Rc;

/// Beyond this many rows the list is made afresh.
const ROWS_MAX: usize = 72;

#[derive(Clone, Copy, PartialEq)]
struct Want {
    role: i32,
    white: bool,
    file: i32,
    rank: i32,
    fallen: bool,
}

fn wants(p: &Chess) -> Vec<Want> {
    let mated = p.is_checkmate().then(|| p.turn());
    p.board()
        .iter()
        .map(|(s, piece)| Want {
            role: piece.role as i32,
            white: piece.color == Color::White,
            file: s.file() as i32,
            rank: s.rank() as i32,
            fallen: piece.role == Role::King && mated == Some(piece.color),
        })
        .collect()
}

fn man(w: Want) -> Man {
    Man { role: w.role, white: w.white, file: w.file, rank: w.rank, gone: false, fallen: w.fallen }
}

pub fn role(n: i32) -> Option<Role> {
    [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen, Role::King].get(usize::try_from(n - 1).ok()?).copied()
}

pub fn square(file: i32, rank: i32) -> Option<Square> {
    let (f, r) = (u32::try_from(file).ok()?, u32::try_from(rank).ok()?);
    (f < 8 && r < 8).then(|| Square::from_coords(shakmaty::File::new(f), shakmaty::Rank::new(r)))
}

/// A position that doesn't move: a small board.
pub fn still(p: &Chess) -> ModelRc<Man> {
    ModelRc::new(VecModel::from(wants(p).into_iter().map(man).collect::<Vec<_>>()))
}

/// Brings the list to a position, by moving what's there.
pub fn arrange(m: &Rc<VecModel<Man>>, p: &Chess) {
    let mut rows: Vec<Man> = m.iter().collect();
    let mut left = wants(p);
    if rows.is_empty() || rows.len() + left.len() > ROWS_MAX + 32 {
        m.set_vec(left.into_iter().map(man).collect::<Vec<_>>());
        return;
    }
    let was = rows.clone();
    let mut free: Vec<usize> = (0..rows.len()).filter(|i| !rows[*i].gone).collect();
    // those that stand right
    free.retain(|i| match left.iter().position(|w| man(*w) == rows[*i]) {
        Some(at) => {
            left.swap_remove(at);
            false
        }
        None => true,
    });
    // those that moved: the nearest of its kind, then a pawn that became something
    // (or something that's a pawn again)
    let far = |r: &Man, w: &Want| (r.file - w.file).pow(2) + (r.rank - w.rank).pow(2);
    for changed in [false, true] {
        loop {
            let mut best: Option<(i32, usize, usize)> = None;
            for (a, i) in free.iter().enumerate() {
                for (b, w) in left.iter().enumerate() {
                    let r = &rows[*i];
                    let kin = r.white == w.white && if changed { (r.role == 1) != (w.role == 1) && (r.file - w.file).abs() <= 1 && (r.rank - w.rank).abs() == 1 } else { r.role == w.role };
                    let d = far(r, w);
                    if kin && best.is_none_or(|x| d < x.0) {
                        best = Some((d, a, b));
                    }
                }
            }
            let Some((_, a, b)) = best else { break };
            rows[free.swap_remove(a)] = man(left.swap_remove(b));
        }
    }
    for i in free {
        rows[i].gone = true;
    }
    // one that was taken and is back stands up where it fell
    for w in left {
        match rows.iter_mut().find(|r| r.gone && Man { gone: false, ..(*r).clone() } == man(w)) {
            Some(r) => r.gone = false,
            None => rows.push(man(w)),
        }
    }
    for (i, r) in rows.into_iter().enumerate() {
        match was.get(i) {
            Some(x) if *x == r => {}
            Some(_) => m.set_row_data(i, r),
            None => m.push(r),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::rules::{Line, from_fen};

    fn board(m: &Rc<VecModel<Man>>) -> Vec<(i32, bool, i32, i32)> {
        let mut v: Vec<_> = m.iter().filter(|r| !r.gone).map(|r| (r.role, r.white, r.file, r.rank)).collect();
        v.sort();
        v
    }

    fn check(m: &Rc<VecModel<Man>>, p: &Chess) {
        let mut v: Vec<_> = wants(p).iter().map(|w| (w.role, w.white, w.file, w.rank)).collect();
        v.sort();
        assert_eq!(board(m), v);
    }

    #[test]
    fn a_piece_keeps_its_row() {
        let m = Rc::new(VecModel::default());
        let l = Line::play(Chess::default(), "e2e4 d7d5 e4d5 g8f6 g1f3 f6d5 f1b5 c7c6 e1g1 c6b5".split(' '));
        arrange(&m, &l.at[0]);
        let king = m.iter().position(|r| r.role == 6 && r.white).unwrap();
        for p in &l.at {
            arrange(&m, p);
            check(&m, p);
        }
        assert_eq!(m.row_count(), 32, "nothing was added");
        assert_eq!(m.row_data(king).unwrap().file, 6, "the king went to g1 itself");
        // and all the way back
        for p in l.at.iter().rev() {
            arrange(&m, p);
            check(&m, p);
        }
        assert_eq!(m.row_count(), 32);
        assert!(m.iter().all(|r| !r.gone));
    }

    #[test]
    fn a_pawn_becomes_a_queen_and_a_pawn_again() {
        let m = Rc::new(VecModel::default());
        let l = Line::play(from_fen("3r3k/4P3/8/8/8/8/8/4K3 w - - 0 1").unwrap(), ["e7d8q"]);
        arrange(&m, &l.at[0]);
        let pawn = m.iter().position(|r| r.role == 1).unwrap();
        arrange(&m, &l.at[1]);
        check(&m, &l.at[1]);
        assert_eq!(m.row_data(pawn).unwrap().role, 5);
        arrange(&m, &l.at[0]);
        check(&m, &l.at[0]);
        assert_eq!((m.row_data(pawn).unwrap().role, m.row_count()), (1, 4));
    }
}

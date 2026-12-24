//! The computer's side of the board: a small alpha-beta search over shakmaty's
//! moves, with the PeSTO piece-square tables for judging a position. The lower
//! levels look less far and misjudge what they see, the way people do, rather
//! than playing well and then throwing a piece away.

use super::rules;
use shakmaty::{Chess, Color, EnPassantMode, Move, MoveList, Position, Role};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const LEVELS: u8 = 8;
/// More than any material: a mate, less the moves to it.
const MATE: i32 = 30_000;
const MATED: i32 = MATE - 256;
const DEEP: usize = 64;

/// What a position is worth, for White: a hundredth of a pawn, or a mate in so
/// many moves (below zero: Black's).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Worth {
    Pawns(i32),
    Mate(i32),
}

impl Worth {
    fn of(score: i32, turn: Color) -> Worth {
        let s = if turn == Color::White { score } else { -score };
        if s.abs() >= MATED {
            let n = (MATE - s.abs() + 1) / 2;
            Worth::Mate(if s > 0 { n.max(1) } else { -n.max(1) })
        } else {
            Worth::Pawns(s)
        }
    }

    /// White's share of the point, 0 to 1 (the curve Lichess fitted to its games).
    pub fn share(self) -> f32 {
        match self {
            Worth::Mate(n) => (n > 0) as u8 as f32,
            Worth::Pawns(c) => 1.0 / (1.0 + (-0.003_682_08 * c as f32).exp()),
        }
    }
}

pub struct Found {
    pub best: Move,
    pub worth: Worth,
}

// ── what a position is worth ─────────────────────────────────────────────────

const ROLES: [Role; 6] = [Role::Pawn, Role::Knight, Role::Bishop, Role::Rook, Role::Queen, Role::King];
const PHASE: [i32; 6] = [0, 1, 1, 2, 4, 0];
const WORTH_MID: [i32; 6] = [82, 337, 365, 477, 1025, 0];
const WORTH_END: [i32; 6] = [94, 281, 297, 512, 936, 0];

// Ronald Friederich's PeSTO tables, seen from White's side, a8 first.
#[rustfmt::skip]
const MID: [[i32; 64]; 6] = [
    [0,0,0,0,0,0,0,0, 98,134,61,95,68,126,34,-11, -6,7,26,31,65,56,25,-20, -14,13,6,21,23,12,17,-23,
     -27,-2,-5,12,17,6,10,-25, -26,-4,-4,-10,3,3,33,-12, -35,-1,-20,-23,-15,24,38,-22, 0,0,0,0,0,0,0,0],
    [-167,-89,-34,-49,61,-97,-15,-107, -73,-41,72,36,23,62,7,-17, -47,60,37,65,84,129,73,44, -9,17,19,53,37,69,18,22,
     -13,4,16,13,28,19,21,-8, -23,-9,12,10,19,17,25,-16, -29,-53,-12,-3,-1,18,-14,-19, -105,-21,-58,-33,-17,-28,-19,-23],
    [-29,4,-82,-37,-25,-42,7,-8, -26,16,-18,-13,30,59,18,-47, -16,37,43,40,35,50,37,-2, -4,5,19,50,37,37,7,-2,
     -6,13,13,26,34,12,10,4, 0,15,15,15,14,27,18,10, 4,15,16,0,7,21,33,1, -33,-3,-14,-21,-13,-12,-39,-21],
    [32,42,32,51,63,9,31,43, 27,32,58,62,80,67,26,44, -5,19,26,36,17,45,61,16, -24,-11,7,26,24,35,-8,-20,
     -36,-26,-12,-1,9,-7,6,-23, -45,-25,-16,-17,3,0,-5,-33, -44,-16,-20,-9,-1,11,-6,-71, -19,-13,1,17,16,7,-37,-26],
    [-28,0,29,12,59,44,43,45, -24,-39,-5,1,-16,57,28,54, -13,-17,7,8,29,56,47,57, -27,-27,-16,-16,-1,17,-2,1,
     -9,-26,-9,-10,-2,-4,3,-3, -14,2,-11,-2,-5,2,14,5, -35,-8,11,2,8,15,-3,1, -1,-18,-9,10,-15,-25,-31,-50],
    [-65,23,16,-15,-56,-34,2,13, 29,-1,-20,-7,-8,-4,-38,-29, -9,24,2,-16,-20,6,22,-22, -17,-20,-12,-27,-30,-25,-14,-36,
     -49,-1,-27,-39,-46,-44,-33,-51, -14,-14,-22,-46,-44,-30,-15,-27, 1,7,-8,-64,-43,-16,9,8, -15,36,12,-54,8,-28,24,14],
];
#[rustfmt::skip]
const LATE: [[i32; 64]; 6] = [
    [0,0,0,0,0,0,0,0, 178,173,158,134,147,132,165,187, 94,100,85,67,56,53,82,84, 32,24,13,5,-2,4,17,17,
     13,9,-3,-7,-7,-8,3,-1, 4,7,-6,1,0,-5,-1,-8, 13,8,8,10,13,0,2,-7, 0,0,0,0,0,0,0,0],
    [-58,-38,-13,-28,-31,-27,-63,-99, -25,-8,-25,-2,-9,-25,-24,-52, -24,-20,10,9,-1,-9,-19,-41, -17,3,22,22,22,11,8,-18,
     -18,-6,16,25,16,17,4,-18, -23,-3,-1,15,10,-3,-20,-22, -42,-20,-10,-5,-2,-20,-23,-44, -29,-51,-23,-15,-22,-18,-50,-64],
    [-14,-21,-11,-8,-7,-9,-17,-24, -8,-4,7,-12,-3,-13,-4,-14, 2,-8,0,-1,-2,6,0,4, -3,9,12,9,14,10,3,2,
     -6,3,13,19,7,10,-3,-9, -12,-3,8,10,13,3,-7,-15, -14,-18,-7,-1,4,-9,-15,-27, -23,-9,-23,-5,-9,-16,-5,-17],
    [13,10,18,15,12,12,8,5, 11,13,13,11,-3,3,8,3, 7,7,7,5,4,-3,-5,-3, 4,3,13,1,2,1,-1,2,
     3,5,8,4,-5,-6,-8,-11, -4,0,-5,-1,-7,-12,-8,-16, -6,-6,0,2,-9,-9,-11,-3, -9,2,3,-1,-5,-13,4,-20],
    [-9,22,22,27,27,19,10,20, -17,20,32,41,58,25,30,0, -20,6,9,49,47,35,19,9, 3,22,24,45,57,40,57,36,
     -18,28,19,47,31,34,39,23, -16,-27,15,6,9,17,10,5, -22,-23,-30,-16,-16,-23,-36,-32, -33,-28,-22,-43,-5,-32,-20,-41],
    [-74,-35,-18,-18,-11,15,4,-17, -12,17,14,17,17,38,23,11, 10,17,23,15,20,45,44,13, -8,22,24,27,26,33,26,3,
     -18,-4,21,24,27,23,9,-11, -19,-3,11,21,23,16,7,-9, -27,-11,4,13,14,4,-5,-17, -53,-34,-21,-11,-28,-14,-24,-43],
];

/// For whoever's turn it is.
fn judge(p: &Chess) -> i32 {
    let b = p.board();
    let (mut mid, mut end, mut phase) = (0, 0, 0);
    for (i, role) in ROLES.iter().enumerate() {
        for (color, sign, flip) in [(Color::White, 1, 56), (Color::Black, -1, 0)] {
            let of = b.by_role(*role) & b.by_color(color);
            for sq in of {
                let at = u32::from(sq) as usize ^ flip;
                mid += sign * (WORTH_MID[i] + MID[i][at]);
                end += sign * (WORTH_END[i] + LATE[i][at]);
                phase += PHASE[i];
            }
            // two bishops see every square between them
            if *role == Role::Bishop && of.count() >= 2 {
                mid += sign * 22;
                end += sign * 40;
            }
        }
    }
    let phase = phase.min(24);
    let s = (mid * phase + end * (24 - phase)) / 24 + if p.turn() == Color::White { 12 } else { -12 };
    if p.turn() == Color::White { s } else { -s }
}

// ── the search ───────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Default)]
struct Slot {
    key: u64,
    mv: Option<Move>,
    score: i16,
    depth: i8,
    /// 1 exact, 2 at least, 3 at most
    kind: u8,
}

const SLOTS: usize = 1 << 18;

struct Search<'a> {
    table: Vec<Slot>,
    killers: [[Option<Move>; 2]; DEEP],
    history: [[[i32; 64]; 6]; 2],
    /// The positions of the game so far, and of the line being looked at.
    path: Vec<u64>,
    /// A move that's left out where it begins.
    but: Option<Move>,
    until: Instant,
    stop: &'a AtomicBool,
    nodes: u64,
    out: bool,
}

fn role_at(r: Role) -> usize {
    r as usize - 1
}

impl Search<'_> {
    fn over(&mut self) -> bool {
        if self.nodes & 1023 == 0 && (self.stop.load(Ordering::Relaxed) || Instant::now() >= self.until) {
            self.out = true;
        }
        self.out
    }

    fn order(&self, moves: &mut MoveList, first: Option<Move>, ply: usize, turn: Color) {
        let kill = self.killers[ply.min(DEEP - 1)];
        let hist = &self.history[turn as usize];
        let score = |m: &Move| -> i32 {
            if Some(*m) == first {
                return 1 << 30;
            }
            if let Some(c) = m.capture() {
                return (1 << 24) + WORTH_MID[role_at(c)] * 16 - WORTH_MID[role_at(m.role())];
            }
            if m.promotion() == Some(Role::Queen) {
                return 1 << 24;
            }
            if kill[0] == Some(*m) {
                return 1 << 22;
            }
            if kill[1] == Some(*m) {
                return 1 << 21;
            }
            hist[role_at(m.role())][usize::from(m.to())]
        };
        moves.sort_by_cached_key(|m| -score(m));
    }

    /// Only what's taken, until it's quiet: nobody stops in the middle of an exchange.
    fn quiet(&mut self, p: &Chess, mut alpha: i32, beta: i32, ply: usize) -> i32 {
        self.nodes += 1;
        if self.over() {
            return 0;
        }
        let check = p.is_check();
        let mut moves = if check { p.legal_moves() } else { p.capture_moves() };
        if check && moves.is_empty() {
            return -MATE + ply as i32;
        }
        let stand = judge(p);
        if !check {
            if stand >= beta || ply >= DEEP - 1 {
                return stand;
            }
            alpha = alpha.max(stand);
        } else if ply >= DEEP - 1 {
            return stand;
        }
        self.order(&mut moves, None, ply, p.turn());
        let mut best = if check { -MATE + ply as i32 } else { stand };
        for m in moves {
            // what it could win isn't enough
            if !check && let Some(c) = m.capture() && !m.is_promotion() && stand + WORTH_END[role_at(c)] + 180 < alpha {
                continue;
            }
            let mut q = p.clone();
            q.play_unchecked(m);
            let s = -self.quiet(&q, -beta, -alpha, ply + 1);
            if self.out {
                return 0;
            }
            if s > best {
                best = s;
                alpha = alpha.max(s);
                if alpha >= beta {
                    break;
                }
            }
        }
        best
    }

    fn look(&mut self, p: &Chess, key: u64, mut depth: i32, mut alpha: i32, beta: i32, ply: usize, may_pass: bool) -> i32 {
        let check = p.is_check();
        if check {
            depth += 1;
        }
        if depth <= 0 || ply >= DEEP - 1 {
            return self.quiet(p, alpha, beta, ply);
        }
        self.nodes += 1;
        if self.over() {
            return 0;
        }
        if ply > 0 {
            // been here before: it'll be a draw
            let back = p.halfmoves() as usize;
            let n = self.path.len();
            if p.halfmoves() >= 100 || p.is_insufficient_material() || self.path[n.saturating_sub(back + 1)..n - 1].contains(&key) {
                return 0;
            }
        }
        let wide = beta - alpha > 1;
        let slot = self.table[key as usize & (SLOTS - 1)];
        let known = (slot.key == key && slot.kind > 0).then_some(slot);
        if let Some(s) = known.filter(|s| !wide && i32::from(s.depth) >= depth && ply > 0) {
            // a mate is so many moves from here, not from where it was found
            let v = match i32::from(s.score) {
                v if v >= MATED => v - ply as i32,
                v if v <= -MATED => v + ply as i32,
                v => v,
            };
            if s.kind == 1 || (s.kind == 2 && v >= beta) || (s.kind == 3 && v <= alpha) {
                return v;
            }
        }
        let here = judge(p);
        let pieces = (p.us() & !(p.our(Role::Pawn) | p.our(Role::King))).any();
        if !wide && !check && ply > 0 {
            // far ahead already, or fine even after passing
            if depth <= 5 && here - 90 * depth >= beta && beta.abs() < MATED {
                return here;
            }
            if may_pass && depth >= 3 && here >= beta && pieces && let Ok(q) = p.clone().swap_turn() {
                let k = rules::hash(&q);
                self.path.push(k);
                let s = -self.look(&q, k, depth - 3 - depth / 4, -beta, -beta + 1, ply + 1, false);
                self.path.pop();
                if self.out {
                    return 0;
                }
                if s >= beta {
                    return if s >= MATED { beta } else { s };
                }
            }
        }
        let mut moves = p.legal_moves();
        if moves.is_empty() {
            return if check { -MATE + ply as i32 } else { 0 };
        }
        if ply == 0 {
            moves.retain(|m| Some(*m) != self.but);
        }
        self.order(&mut moves, known.and_then(|s| s.mv), ply, p.turn());
        let (first_alpha, mut best, mut best_move) = (alpha, -MATE * 2, None);
        for (n, m) in moves.iter().copied().enumerate() {
            let calm = !m.is_capture() && !m.is_promotion();
            if calm && !wide && !check && depth <= 4 && best > -MATED && (n as i32 > 5 + depth * depth * 2 || here + 110 * depth + 60 < alpha) {
                continue;
            }
            let mut q = p.clone();
            q.play_unchecked(m);
            let k = q.update_key(p, key, m);
            self.path.push(k);
            let mut s;
            if n == 0 {
                s = -self.look(&q, k, depth - 1, -beta, -alpha, ply + 1, true);
            } else {
                // later moves are less likely: a shorter look first
                let less = if calm && depth >= 3 && n >= 3 && !check { 1 + (n as i32 / 10) + (depth / 7) } else { 0 };
                s = -self.look(&q, k, depth - 1 - less, -alpha - 1, -alpha, ply + 1, true);
                if s > alpha && less > 0 {
                    s = -self.look(&q, k, depth - 1, -alpha - 1, -alpha, ply + 1, true);
                }
                if s > alpha && s < beta {
                    s = -self.look(&q, k, depth - 1, -beta, -alpha, ply + 1, true);
                }
            }
            self.path.pop();
            if self.out {
                return 0;
            }
            if s > best {
                best = s;
                best_move = Some(m);
            }
            if s > alpha {
                alpha = s;
                if s >= beta {
                    if calm {
                        let k = &mut self.killers[ply];
                        if k[0] != Some(m) {
                            *k = [Some(m), k[0]];
                        }
                        let h = &mut self.history[p.turn() as usize][role_at(m.role())][usize::from(m.to())];
                        *h = (*h + depth * depth).min(1 << 20);
                    }
                    break;
                }
            }
        }
        let kind = if best >= beta { 2 } else if best > first_alpha { 1 } else { 3 };
        let kept = match best {
            v if v >= MATED => v + ply as i32,
            v if v <= -MATED => v - ply as i32,
            v => v,
        };
        self.table[key as usize & (SLOTS - 1)] = Slot { key, mv: best_move, score: kept as i16, depth: depth.min(120) as i8, kind };
        best
    }
}

/// shakmaty can bring a position's key up to date for most moves; the rest are
/// counted again.
trait UpdateKey {
    fn update_key(&self, before: &Chess, key: u64, m: Move) -> u64;
}

impl UpdateKey for Chess {
    fn update_key(&self, before: &Chess, key: u64, m: Move) -> u64 {
        let quick = before.update_zobrist_hash(shakmaty::zobrist::Zobrist64(key), m, EnPassantMode::Legal);
        quick.map(|k| k.0).unwrap_or_else(|| rules::hash(self))
    }
}

/// The positions the game went through, for telling a repetition.
fn path(line: &rules::Line) -> Vec<u64> {
    line.at.iter().map(rules::hash).collect()
}

fn searcher<'a>(line: &rules::Line, time: Duration, stop: &'a AtomicBool) -> Search<'a> {
    Search {
        table: vec![Slot::default(); SLOTS],
        killers: [[None; 2]; DEEP],
        history: [[[0; 64]; 6]; 2],
        path: path(line),
        but: None,
        until: Instant::now() + time,
        stop,
        nodes: 0,
        out: false,
    }
}

/// The best move it can find in the time, or by `depth`.
pub fn think(line: &rules::Line, depth: i32, time: Duration, stop: &AtomicBool) -> Option<Found> {
    think_but(line, None, depth, time, stop)
}

/// The same with one move left out: what there would be without it.
pub fn think_but(line: &rules::Line, but: Option<Move>, depth: i32, time: Duration, stop: &AtomicBool) -> Option<Found> {
    let p = line.now();
    let first = p.legal_moves().into_iter().find(|m| Some(*m) != but)?;
    let mut s = searcher(line, time, stop);
    s.but = but;
    let key = rules::hash(p);
    let mut found = Found { best: first, worth: Worth::of(judge(p), p.turn()) };
    let mut last = 0;
    for d in 1..=depth.clamp(1, DEEP as i32 - 2) {
        // close to what it was worth a step ago, or else anywhere
        let (lo, hi) = if d >= 5 { (last - 35, last + 35) } else { (-MATE * 2, MATE * 2) };
        let mut score = s.look(p, key, d, lo, hi, 0, false);
        if !s.out && (score <= lo || score >= hi) {
            score = s.look(p, key, d, -MATE * 2, MATE * 2, 0, false);
        }
        if s.out {
            break;
        }
        last = score;
        let slot = s.table[key as usize & (SLOTS - 1)];
        if let Some(m) = slot.mv.filter(|m| slot.key == key && p.is_legal(*m)) {
            found = Found { best: m, worth: Worth::of(score, p.turn()) };
        }
        // a mate doesn't get any better
        if score.abs() >= MATED && MATE - score.abs() <= d {
            break;
        }
    }
    Some(found)
}

/// How a level plays: how far it looks, how far off its judgement is (in
/// hundredths of a pawn), and how long it may take.
fn manner(level: u8) -> (i32, f32, u64) {
    match level {
        0 | 1 => (1, 210.0, 200),
        2 => (1, 120.0, 200),
        3 => (2, 80.0, 300),
        4 => (3, 52.0, 400),
        5 => (4, 28.0, 600),
        6 => (6, 12.0, 900),
        7 => (9, 0.0, 1400),
        _ => (40, 0.0, 2600),
    }
}

/// The computer's move at a level. `luck` gives numbers from 0 to 1.
pub fn answer(line: &rules::Line, level: u8, stop: &AtomicBool, mut luck: impl FnMut() -> f32) -> Option<Move> {
    let (depth, off, ms) = manner(level);
    let time = Duration::from_millis(ms);
    let p = line.now();
    let moves = p.legal_moves();
    // the first moves vary, or every game would begin the same
    if line.start == Chess::default() && line.moves.len() < 2 && level > 2 {
        let good: &[&str] = if line.moves.is_empty() { &["e2e4", "d2d4", "g1f3", "c2c4"] } else { &["e7e5", "c7c5", "e7e6", "c7c6", "d7d5", "g8f6"] };
        let m = good[(luck() * good.len() as f32) as usize % good.len()];
        if let Some(m) = rules::read(p, m) {
            return Some(m);
        }
    }
    if off == 0.0 {
        return think(line, depth, time, stop).map(|f| f.best);
    }
    // each move is judged by itself, a little wrong
    let mut s = searcher(line, time * 4, stop);
    let mut best: Option<(f32, Move)> = None;
    for m in moves {
        let mut q = p.clone();
        q.play_unchecked(m);
        let k = rules::hash(&q);
        s.path.push(k);
        let v = if q.is_checkmate() { MATE } else { -s.look(&q, k, depth - 1, -MATE * 2, MATE * 2, 1, false) };
        s.path.pop();
        if s.out && best.is_some() {
            break;
        }
        // two draws of luck make a bell: small slips are common, big ones rare
        let slip = (luck() + luck() + luck() - 1.5) * off * 1.6;
        let v = v.clamp(-2500, 2500) as f32 + slip;
        if best.is_none_or(|b| v > b.0) {
            best = Some((v, m));
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::rules::{Line, from_fen, uci};

    fn best(fen: &str, depth: i32) -> Found {
        think(&Line::new(from_fen(fen).unwrap()), depth, Duration::from_secs(20), &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn a_position_is_worth_the_same_from_both_sides() {
        assert_eq!(judge(&Chess::default()), 12);
        let w = from_fen("r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3").unwrap();
        let b = from_fen("rnbqkb1r/pppp1ppp/5n2/4p3/4P3/2N5/PPPP1PPP/R1BQKBNR b KQkq - 2 3").unwrap();
        assert_eq!(judge(&w), judge(&b));
    }

    #[test]
    fn it_finds_a_mate_and_says_how_far_it_is() {
        let f = best("6k1/5ppp/8/8/8/8/8/R3K3 w Q - 0 1", 4);
        assert_eq!((uci(f.best).as_str(), f.worth), ("a1a8", Worth::Mate(1)));
        // two rooks walk a king to the edge
        let f = best("7k/8/8/8/8/R7/1R6/K7 w - - 0 1", 8);
        assert!(matches!(f.worth, Worth::Mate(n) if (1..=3).contains(&n)), "{:?}", f.worth);
        // and for Black it's the other way round
        let f = best("r3k3/8/8/8/8/8/5PPP/6K1 b q - 0 1", 4);
        assert_eq!(f.worth, Worth::Mate(-1));
    }

    #[test]
    fn it_takes_what_is_loose_and_keeps_what_is_not() {
        assert_eq!(uci(best("4k3/8/8/3q4/4P3/8/8/4K3 w - - 0 1", 5).best), "e4d5");
        // the pawn is guarded: a queen isn't given for it
        let f = best("4k3/2p5/3p4/8/8/8/3Q4/4K3 w - - 0 1", 5);
        assert_ne!(uci(f.best), "d2d6");
    }

    #[test]
    fn every_level_makes_a_move_that_can_be_made() {
        let mut n = 7u32;
        let mut luck = || {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (n >> 16 & 0x7fff) as f32 / 32768.0
        };
        let line = Line::play(Chess::default(), ["e2e4", "e7e5", "g1f3", "b8c6"]);
        for level in 1..=6 {
            let m = answer(&line, level, &AtomicBool::new(false), &mut luck).unwrap();
            assert!(line.now().is_legal(m), "level {level}");
        }
        assert!(answer(&Line::new(from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap()), 3, &AtomicBool::new(false), luck).is_none());
    }

    #[test]
    fn it_stops_when_told() {
        let stop = AtomicBool::new(true);
        let t = Instant::now();
        assert!(think(&Line::new(Chess::default()), 40, Duration::from_secs(30), &stop).is_some());
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_share_of_the_point() {
        assert!((Worth::Pawns(0).share() - 0.5).abs() < 1e-6);
        assert!(Worth::Pawns(300).share() > 0.7 && Worth::Mate(-3).share() == 0.0 && Worth::Mate(2).share() == 1.0);
    }
}

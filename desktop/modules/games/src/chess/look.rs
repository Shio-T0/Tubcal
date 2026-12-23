//! Looking back at a finished game: the computer goes through every position.
//! What it makes of the moves is in `verdict`.

use super::engine::{self, Worth};
use super::rules::{self, End, Line};
use shakmaty::{Color, Position};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MATE: i16 = 10_000;

fn small(w: Worth) -> i16 {
    match w {
        Worth::Pawns(c) => c.clamp(-9000, 9000) as i16,
        Worth::Mate(n) => (MATE - n.unsigned_abs().min(200) as i16) * if n > 0 { 1 } else { -1 },
    }
}

/// White's share of the point, from what's kept.
pub fn share(w: i16) -> f32 {
    if w.abs() > 9000 { f32::from(u8::from(w > 0)) } else { Worth::Pawns(i32::from(w)).share() }
}

/// What was found, position by position.
#[derive(Default)]
pub struct Looked {
    pub worth: Vec<i16>,
    /// The best move there.
    pub better: Vec<String>,
    /// Where that move was played: what the next best was worth.
    pub next: Vec<Option<i16>>,
}

/// Goes through the game, a few positions at a time. `done` gets nothing when it
/// was stopped.
pub fn go(line: Line, stop: Arc<AtomicBool>, so_far: impl Fn(f32) + Send + Sync + 'static, done: impl FnOnce(Option<Looked>) + Send + 'static) {
    std::thread::spawn(move || {
        let n = line.at.len();
        let each = Duration::from_millis((26_000 / n as u64).clamp(90, 260));
        let hands = std::thread::available_parallelism().map(|n| n.get() / 2).unwrap_or(1).clamp(1, 3);
        let (next, made) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let out = Mutex::new(vec![(0i16, String::new(), None); n]);
        std::thread::scope(|s| {
            for _ in 0..hands {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n || stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let mut l = line.clone();
                        l.back_to(i);
                        let here = match (l.end(), engine::think(&l, 30, each, &stop)) {
                            (Some(End::Mate(c)), _) => (if c == Color::White { MATE } else { -MATE }, String::new(), None),
                            (Some(_), _) | (None, None) => (0, String::new(), None),
                            (None, Some(f)) => {
                                // the best was found: was it the only good one?
                                let found = line.moves.get(i) == Some(&f.best) && !l.now().is_check();
                                let next = found.then(|| engine::think_but(&l, Some(f.best), 30, each, &stop)).flatten();
                                (small(f.worth), rules::uci(f.best), next.map(|f| small(f.worth)))
                            }
                        };
                        if let Ok(mut o) = out.lock() {
                            o[i] = here;
                        }
                        so_far((made.fetch_add(1, Ordering::Relaxed) + 1) as f32 / n as f32);
                    }
                });
            }
        });
        let all = out.into_inner().unwrap_or_default();
        done((!stop.load(Ordering::Relaxed) && all.len() == n).then(|| {
            let mut l = Looked::default();
            for (worth, better, next) in all {
                l.worth.push(worth);
                l.better.push(better);
                l.next.push(next);
            }
            settle(&line, &mut l);
            l
        }));
    });
}

/// A position is worth at least what came of the move made there. Where the one
/// after it turned out better than the best that was found, that move was best.
fn settle(line: &Line, l: &mut Looked) {
    for i in (0..line.moves.len()).rev() {
        let gain = share(l.worth[i + 1]) - share(l.worth[i]);
        if (if i % 2 == 0 { gain } else { -gain }) > 0.01 {
            l.worth[i] = l.worth[i + 1];
            l.better[i] = rules::uci(line.moves[i]);
            l.next[i] = None;
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use shakmaty::Chess;

    pub fn looked(moves: &str) -> (Line, Looked) {
        let l = Line::play(Chess::default(), moves.split(' '));
        let (tx, rx) = std::sync::mpsc::channel();
        go(l.clone(), Arc::new(AtomicBool::new(false)), |_| {}, move |r| tx.send(r).unwrap());
        (l, rx.recv_timeout(Duration::from_secs(60)).unwrap().unwrap())
    }

    #[test]
    fn every_position_is_gone_through() {
        let (l, g) = looked("e2e4 e7e5 d1h5 b8c6 f1c4 g8f6 h5f7");
        assert_eq!((g.worth.len(), g.better.len(), g.next.len()), (l.at.len(), 8, 8));
        assert_eq!((g.worth[7], g.better[6].as_str()), (MATE, "h5f7"));
        // without the mate there, White has nothing like it
        assert!(g.next[6].is_some_and(|w| share(w) < 0.9), "{:?}", g.next);
    }

    #[test]
    fn what_came_of_a_move_counts() {
        let line = Line::play(Chess::default(), "e2e4 e7e5 g1f3".split(' '));
        let mut l = Looked { worth: vec![0, 10, 0, 300], better: ["d2d4", "c7c5", "b1c3", ""].map(String::from).to_vec(), next: vec![None; 4] };
        settle(&line, &mut l);
        // Nf3 came to more than Nc3 was thought to, so e5 gave that away
        assert_eq!((l.worth, l.better.join(" ")), (vec![0, 10, 300, 300], "d2d4 c7c5 g1f3 ".to_string()));
    }

    #[test]
    fn kept_worths_read_back() {
        assert_eq!((share(small(Worth::Mate(3))), share(small(Worth::Mate(-1)))), (1.0, 0.0));
        assert!((share(0) - 0.5).abs() < 1e-6 && share(small(Worth::Pawns(300))) > 0.7);
    }
}

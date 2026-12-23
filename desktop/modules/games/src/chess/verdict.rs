//! What the look back makes of each move: its sign (the ones chess.com made
//! familiar) and, where there's something to say, why.
//!
//! A move is judged by how much of the point it gives away, from what the
//! computer found in the position before it and the one after. The steps are the
//! ones chess.com publishes.

use super::look::{MATE, share};
use super::rules::{self, Line};
use super::{openings, words};
use shakmaty::{Chess, Move, Position, Role, Square, san::SanPlus};

/// The numbers are the ones the interface knows them by (`Verdicts` in signs.slint).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Brilliant = 1,
    Great = 2,
    Best = 3,
    Excellent = 4,
    Good = 5,
    Book = 6,
    Inaccuracy = 7,
    Mistake = 8,
    Miss = 9,
    Blunder = 10,
    Forced = 11,
}

impl Kind {
    /// Those worth finding in the list of moves.
    pub fn stands_out(self) -> bool {
        matches!(self, Kind::Brilliant | Kind::Great | Kind::Inaccuracy | Kind::Mistake | Kind::Miss | Kind::Blunder)
    }
}

#[derive(Debug)]
pub struct Verdict {
    pub kind: Kind,
    /// The best move there: from, to.
    pub best: Option<(Square, Square)>,
    /// What there is to say about it: all three empty when there's nothing.
    pub title: String,
    pub words: String,
    /// What it did to your game.
    pub note: String,
}

/// Up to these a move is excellent, good, an inaccuracy, a mistake; then a blunder.
const STEPS: [(f32, Kind); 4] = [(0.02, Kind::Excellent), (0.05, Kind::Good), (0.10, Kind::Inaccuracy), (0.20, Kind::Mistake)];
/// The best move is a great one when the next best gives away this much.
const ALONE: f32 = 0.20;

fn price(r: Role) -> i32 {
    match r {
        Role::Pawn => 100,
        Role::Knight | Role::Bishop => 300,
        Role::Rook => 500,
        Role::Queen => 900,
        Role::King => 10_000,
    }
}

fn a(r: Role) -> &'static str {
    match r {
        Role::Pawn => "a pawn",
        Role::Knight => "a knight",
        Role::Bishop => "a bishop",
        Role::Rook => "a rook",
        Role::Queen => "the queen",
        Role::King => "the king",
    }
}

fn after(p: &Chess, m: Move) -> Chess {
    let mut q = p.clone();
    q.play_unchecked(m);
    q
}

/// What the side to move wins by taking on a square, each side taking back with
/// the least it has for as long as it pays.
fn wins(p: &Chess, sq: Square) -> i32 {
    let m = p.capture_moves().into_iter().filter(|m| m.to() == sq).min_by_key(|m| price(m.role()));
    m.map_or(0, |m| gains(p, m).max(0))
}

/// What a move wins or gives up on the square it goes to.
fn gains(p: &Chess, m: Move) -> i32 {
    let grown = m.promotion().map_or(0, |r| price(r) - price(Role::Pawn));
    m.capture().map_or(0, price) + grown - wins(&after(p, m), rules::lands(m))
}

/// The piece a move lets be taken for less than it's worth, if that's what it does.
fn gives(p: &Chess, m: Move) -> Option<Role> {
    if p.is_check() || m.is_promotion() || m.is_castle() {
        return None;
    }
    let q = after(p, m);
    if q.is_game_over() {
        return None;
    }
    // what they threatened anyway isn't given
    let before = p.clone().swap_turn().ok()?;
    let lost = |sq: Square| wins(&before, sq) >= 200;
    let net = gains(p, m);
    if net <= -200 && m.from().is_some_and(lost) {
        return None;
    }
    let itself = (m.role() != Role::Pawn && m.role() != Role::King && net <= -200).then_some(m.role());
    let left = q
        .capture_moves()
        .into_iter()
        .filter(|r| r.to() != m.to() && r.capture().is_some_and(|c| c != Role::Pawn) && gains(&q, *r) - net.max(0) >= 200 && !lost(r.to()))
        .filter_map(|r| r.capture());
    left.chain(itself).max_by_key(|c| price(*c))
}

fn say(p: &Chess, m: Move) -> String {
    SanPlus::from_move(p.clone(), m).to_string()
}

/// How many moves to the mate, when it is one for this side.
fn mate(w: i16, white: bool) -> Option<i16> {
    let w = if white { w } else { -w };
    (w > 9000).then_some(MATE - w)
}

/// Every move of the game, judged. `white`: the side you had. Nothing when what's
/// kept doesn't belong to these moves.
pub fn all(line: &Line, worth: &[i16], better: &[String], next: &[Option<i16>], white: bool) -> Vec<Verdict> {
    if worth.len() != line.at.len() || better.len() != worth.len() {
        return vec![];
    }
    // what each move gave away, for the side that made it
    let side = |i: usize, w: i16| if i % 2 == 0 { share(w) } else { 1.0 - share(w) };
    let lost = |i: usize| match line.at[i + 1].is_checkmate() || rules::uci(line.moves[i]) == better[i] {
        true => 0.0,
        false => (side(i, worth[i]) - side(i, worth[i + 1])).max(0.0),
    };
    let mut in_book = true;
    let mut called = "";
    (0..line.moves.len())
        .map(|i| {
            let (p, q, m) = (&line.at[i], &line.at[i + 1], line.moves[i]);
            let best = rules::read(p, &better[i]);
            let (was, is, loss) = (side(i, worth[i]), side(i, worth[i + 1]), lost(i));
            let found = q.is_checkmate() || best == Some(m);
            let before = i.checked_sub(1);
            let retakes = before.is_some_and(|j| line.moves[j].is_capture() && line.moves[j].to() == m.to() && m.is_capture());
            let next = next.get(i).copied().flatten().map(|w| side(i, w));

            let mut kind = match found {
                true => Kind::Best,
                false => STEPS.iter().find(|s| loss <= s.0).map_or(Kind::Blunder, |s| s.1),
            };
            // they went wrong, and it was let go again
            if loss > 0.10
                && let Some(j) = before
                && lost(j) > 0.10
                && is >= 1.0 - side(j, worth[j]) - 0.05
            {
                kind = Kind::Miss;
            }
            let given = (loss <= 0.02 && is >= 0.45 && next.unwrap_or(was) < 0.95).then(|| gives(p, m)).flatten();
            if given.is_some() {
                kind = Kind::Brilliant;
            } else if found && !q.is_checkmate() && !retakes && is >= 0.35 && gains(p, m) < 100 && next.is_some_and(|n| was - n >= ALONE) {
                kind = Kind::Great;
            }
            if p.legal_moves().len() == 1 {
                kind = Kind::Forced;
            }
            let named = if in_book { openings::at(&line.words[..=i]) } else { None };
            in_book = named.is_some() && kind != Kind::Blunder;
            if in_book {
                kind = Kind::Book;
            }

            let whites = i % 2 == 0;
            let whom = if whites == white { "you" } else { "them" };
            let move_ = format!("{}{} {}", i / 2 + 1, if whites { "." } else { "…" }, line.words[i]);
            let yours = |w: i16| words::standing(if white { share(w) } else { 1.0 - share(w) });
            let (from, to) = (yours(worth[i]), yours(worth[i + 1]));
            let note = if from == to { format!("Still {to} for you.") } else { format!("From {from} to {to} for you.") };
            let (title, words, note) = match kind {
                Kind::Best | Kind::Excellent | Kind::Good | Kind::Forced => Default::default(),
                Kind::Book => match named.flatten().filter(|n| *n != called) {
                    Some(name) => {
                        called = name;
                        (name.replace('\'', "’"), "The name of the opening so far.".into(), String::new())
                    }
                    None => Default::default(),
                },
                Kind::Brilliant => (
                    format!("{move_} is brilliant"),
                    format!("{} can be taken, and it’s still {}.", the(given.unwrap_or(Role::Knight)), if found { "the best move" } else { "one of the best moves" }),
                    note,
                ),
                Kind::Great => (
                    format!("{move_} is a great move"),
                    format!("Nothing else came close. The next best move was {} for {whom}.", words::standing(next.unwrap_or(0.0))),
                    note,
                ),
                Kind::Inaccuracy | Kind::Mistake | Kind::Miss | Kind::Blunder => {
                    let what = match kind {
                        Kind::Inaccuracy => "is an inaccuracy",
                        Kind::Mistake => "is a mistake",
                        Kind::Miss => "misses a chance",
                        _ => "is a blunder",
                    };
                    (format!("{move_} {what}"), why(line, i, worth, better, best, whites == white), note)
                }
            };
            Verdict { kind, best: best.and_then(|b| Some((b.from()?, rules::lands(b)))), title, words, note }
        })
        .collect()
}

fn the(r: Role) -> &'static str {
    match r {
        Role::Pawn => "The pawn",
        Role::Knight => "The knight",
        Role::Bishop => "The bishop",
        Role::Rook => "The rook",
        Role::Queen => "The queen",
        Role::King => "The king",
    }
}

/// What was wrong with a move, as far as it can be read off the board.
fn why(line: &Line, i: usize, worth: &[i16], better: &[String], best: Option<Move>, yours: bool) -> String {
    let (p, q, m, whites) = (&line.at[i], &line.at[i + 1], line.moves[i], i % 2 == 0);
    let best_word = best.map(|b| say(p, b));
    let was_best = best_word.as_ref().map(|b| format!(" {b} was best.")).unwrap_or_default();
    let answer = rules::read(q, &better[i + 1]);
    if let (Some(n), Some(r)) = (mate(worth[i + 1], !whites), answer) {
        let (r, who) = (say(q, r), if yours { "them" } else { "you" });
        return match n {
            ..=1 => format!("It lets {who} mate at once with {r}.{was_best}"),
            n => format!("It lets {who} mate in {n}, starting with {r}.{was_best}"),
        };
    }
    if let (Some(n), Some(b)) = (mate(worth[i], whites), &best_word) {
        return match n {
            ..=1 => format!("{b} was mate."),
            n => format!("There was a mate in {n}, starting with {b}."),
        };
    }
    if let Some(r) = answer
        && let Some(taken) = r.capture()
    {
        // less what this move took itself
        if gains(q, r) - m.capture().map_or(0, price) >= 100 {
            let what = match m.capture() {
                _ if gains(q, r) + 50 < price(taken) => "material".to_string(),
                Some(c) => format!("{} for {}", a(taken), a(c)),
                None => a(taken).to_string(),
            };
            return format!("Now {} wins {what}.{was_best}", say(q, r));
        }
    }
    if let (Some(b), Some(word)) = (best, &best_word)
        && let Some(taken) = b.capture()
        && gains(p, b) >= 100
    {
        let what = if gains(p, b) + 50 >= price(taken) { a(taken) } else { "material" };
        return format!("{word} would have won {what}.");
    }
    was_best.trim_start().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::look::tests::looked;
    use crate::chess::rules::from_fen;

    fn judged(moves: &str, white: bool) -> Vec<Verdict> {
        let (l, g) = looked(moves);
        all(&l, &g.worth, &g.better, &g.next, white)
    }

    /// The same from made-up worths: what's asked is the arithmetic.
    fn made_up(moves: &str, worth: &[i16], better: &[&str]) -> Vec<Verdict> {
        let l = Line::play(Chess::default(), moves.split(' '));
        let better: Vec<String> = better.iter().map(|b| b.to_string()).collect();
        all(&l, worth, &better, &[], true)
    }

    #[test]
    fn the_move_that_lost_it_is_a_blunder() {
        let v = judged("e2e4 e7e5 d1h5 b8c6 f1c4 g8f6 h5f7", false);
        assert_eq!((v[5].kind, v[5].title.as_str()), (Kind::Blunder, "3… Nf6 is a blunder"));
        assert!(v[5].words.starts_with("It lets them mate at once with Qxf7#. ") && v[5].words.ends_with(" was best."), "{}", v[5].words);
        assert!(v[5].note.ends_with(" to lost for you."), "{}", v[5].note);
        // the mate itself is the best there was, and there's nothing to say about it
        assert_eq!((v[6].kind, v[6].best, v[6].title.as_str()), (Kind::Best, Some((Square::H5, Square::F7)), ""));
        // the opening is named when it gets its name, once
        assert_eq!((v[0].kind, v[0].title.as_str()), (Kind::Book, "King’s Pawn Game"));
        assert_eq!((v[1].kind, v[1].title.as_str()), (Kind::Book, ""));
    }

    #[test]
    fn a_move_is_judged_by_what_it_gives_away() {
        // out of the book at once: 1. a4 h5 2. h4 a5 and so on
        let moves = "a2a4 h7h5 h2h4 a7a5 g2g3 g7g6 b2b3 b7b6";
        let best = ["e2e4"; 9];
        let of = |cp: i16| {
            let v = made_up(moves, &[0, 0, 0, 0, 0, 0, 0, -cp, -cp], &best);
            v[6].kind
        };
        assert_eq!([of(10), of(40), of(90), of(200), of(400)], [Kind::Excellent, Kind::Good, Kind::Inaccuracy, Kind::Mistake, Kind::Blunder]);
        // they give a rook, and it's let go again
        let v = made_up(moves, &[0, 0, 0, 0, 0, 0, 500, 0, 0], &best);
        assert_eq!((v[5].kind, v[6].kind, v[7].kind), (Kind::Blunder, Kind::Miss, Kind::Excellent));
        assert_eq!((v[5].note.as_str(), v[6].note.as_str()), ("From even to much better for you.", "From much better to even for you."));
        assert!(made_up(moves, &[0; 3], &["", "", ""]).is_empty(), "kept for other moves");
    }

    #[test]
    fn what_a_piece_can_be_taken_for() {
        // a knight on e5 that a pawn guards and a pawn attacks
        let p = from_fen("4k3/8/3p4/4N3/3P4/8/8/4K3 b - - 0 1").unwrap();
        assert_eq!(wins(&p, Square::E5), 200);
        let p = from_fen("4k3/8/2n5/4N3/3P4/8/8/4K3 b - - 0 1").unwrap();
        assert_eq!(wins(&p, Square::E5), 0);
        let p = from_fen("4k3/8/2n5/4N3/8/8/8/4K3 b - - 0 1").unwrap();
        assert_eq!(gains(&p, rules::read(&p, "c6e5").unwrap()), 300);
    }

    #[test]
    fn a_piece_given_is_seen() {
        // Bxh7+: the king can take it
        let p = from_fen("rnbq1rk1/ppp2ppp/4p3/3pP3/1b1P4/2NB1N2/PPP2PPP/R1BQK2R w KQ - 0 1").unwrap();
        assert_eq!(gives(&p, rules::read(&p, "d3h7").unwrap()), Some(Role::Bishop));
        // castling gives nothing, though the pawn on c3's square may fall
        assert_eq!(gives(&p, rules::read(&p, "e1g1").unwrap()), None);
        // a knight that was lost anyway and takes a pawn on its way out
        let p = from_fen("4k3/5p2/3p4/4N3/8/8/8/4K3 w - - 0 1").unwrap();
        assert_eq!(gives(&p, rules::read(&p, "e5f7").unwrap()), None);
    }

    #[test]
    fn legals_queen_is_brilliant() {
        // 5. Nxe5 leaves the queen, and taking it is mate
        let v = judged("e2e4 e7e5 g1f3 d7d6 f1c4 c8g4 b1c3 g7g6 f3e5 g4d1 c4f7 e8e7 c3d5", true);
        assert_eq!(v[8].kind, Kind::Brilliant, "{:?}", v[8]);
        assert_eq!(v[8].words, "The queen can be taken, and it’s still the best move.");
        assert_eq!((v[9].kind, v[9].words.starts_with("It lets you mate in 2, starting with Bxf7+.")), (Kind::Blunder, true), "{:?}", v[9]);
        assert_eq!((v[11].kind, v[12].kind), (Kind::Forced, Kind::Best));
    }

    #[test]
    fn a_piece_left_is_named() {
        let v = judged("e2e4 e7e5 g1f3 b8c6 f1c4 d8g5 d2d3 g5g2", true);
        assert_eq!(v[5].kind, Kind::Blunder, "{:?}", v[5]);
        assert!(v[5].words.starts_with("Now Nxg5 wins the queen."), "{:?}", v[5]);
        assert_eq!(v[6].kind, Kind::Miss, "{:?}", v[6]);
    }
}

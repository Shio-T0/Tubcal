//! A game's position from its moves, and moves in words. The rules themselves
//! are shakmaty's.

use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::zobrist::Zobrist64;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, KnownOutcome, Move, Outcome, Piece, Position, Role, Square};

/// How a game ended by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    Mate(Color),
    Stalemate,
    Material,
    Repetition,
    Fifty,
}

/// A game, played through.
#[derive(Clone)]
pub struct Line {
    pub start: Chess,
    pub moves: Vec<Move>,
    /// Each move as it's written: "Nf3", "exd5+".
    pub words: Vec<String>,
    /// The position before the first move and after each.
    pub at: Vec<Chess>,
}

pub fn hash(p: &Chess) -> u64 {
    p.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0
}

pub fn from_fen(fen: &str) -> Option<Chess> {
    fen.parse::<Fen>().ok()?.into_position(CastlingMode::Standard).ok()
}

/// The move those letters stand for here, if it's one you can make: "e2e4", "e7e8q".
pub fn read(p: &Chess, uci: &str) -> Option<Move> {
    if !(4..=5).contains(&uci.len()) || !uci.is_ascii() {
        return None;
    }
    let m = uci.parse::<UciMove>().ok()?.to_move(p).ok()?;
    p.is_legal(m).then_some(m)
}

pub fn uci(m: Move) -> String {
    UciMove::from_standard(m).to_string()
}

/// Where a move's piece ends up: a castling king goes two squares.
pub fn lands(m: Move) -> Square {
    match m {
        Move::Castle { king, rook } => {
            let file = if rook > king { shakmaty::File::G } else { shakmaty::File::C };
            Square::from_coords(file, king.rank())
        }
        m => m.to(),
    }
}

impl Line {
    pub fn new(start: Chess) -> Line {
        Line { at: vec![start.clone()], start, moves: vec![], words: vec![] }
    }

    /// As far as the moves can be made.
    pub fn play<'a>(start: Chess, moves: impl IntoIterator<Item = &'a str>) -> Line {
        let mut l = Line::new(start);
        for m in moves {
            if !l.push(m) {
                break;
            }
        }
        l
    }

    pub fn now(&self) -> &Chess {
        self.at.last().expect("the start is always there")
    }

    pub fn push(&mut self, m: &str) -> bool {
        match read(self.now(), m) {
            Some(m) => {
                self.make(m);
                true
            }
            None => false,
        }
    }

    pub fn make(&mut self, m: Move) {
        let mut p = self.now().clone();
        self.words.push(SanPlus::from_move_and_play_unchecked(&mut p, m).to_string());
        self.moves.push(m);
        self.at.push(p);
    }

    pub fn back_to(&mut self, plies: usize) {
        self.moves.truncate(plies);
        self.words.truncate(plies);
        self.at.truncate(plies + 1);
    }

    /// Whether the game is over where it stands.
    pub fn end(&self) -> Option<End> {
        let p = self.now();
        match p.outcome() {
            Outcome::Known(KnownOutcome::Decisive { winner }) => return Some(End::Mate(winner)),
            Outcome::Known(KnownOutcome::Draw) => return Some(if p.is_stalemate() { End::Stalemate } else { End::Material }),
            Outcome::Unknown => {}
        }
        if p.halfmoves() >= 100 {
            return Some(End::Fifty);
        }
        // the same position for the third time
        let here = hash(p);
        let back = p.halfmoves() as usize;
        let same = self.at.iter().rev().take(back + 1).filter(|q| hash(q) == here).count();
        (same >= 3).then_some(End::Repetition)
    }

    /// What each side has taken after so many moves, the dearest first, and by how
    /// much White is ahead.
    pub fn taken(&self, plies: usize) -> ([Vec<Role>; 2], i32) {
        let count = |p: &Chess, c: Color, r: Role| (p.board().by_piece(Piece { color: c, role: r })).count() as i32;
        let p = &self.at[plies.min(self.at.len() - 1)];
        let mut out = [vec![], vec![]];
        let mut lead = 0;
        for (role, worth) in [(Role::Queen, 9), (Role::Rook, 5), (Role::Bishop, 3), (Role::Knight, 3), (Role::Pawn, 1)] {
            let (w, b) = (count(p, Color::White, role), count(p, Color::Black, role));
            lead += (w - b) * worth;
            let had = |c| count(&self.start, c, role);
            for _ in 0..(had(Color::Black) - b).max(0) {
                out[0].push(role);
            }
            for _ in 0..(had(Color::White) - w).max(0) {
                out[1].push(role);
            }
        }
        (out, lead)
    }

    /// The game as PGN, for any other chess program.
    pub fn pgn(&self, tags: &[(&str, String)], result: &str) -> String {
        let mut out = String::new();
        for (k, v) in tags {
            let v: String = v.chars().filter(|c| !c.is_control()).collect();
            out += &format!("[{k} \"{}\"]\n", v.replace('\\', "\\\\").replace('"', "\\\""));
        }
        out.push('\n');
        let mut line = String::new();
        let mut say = |word: String| {
            if line.len() + word.len() + 1 > 78 {
                out.push_str(line.trim_end());
                out.push('\n');
                line.clear();
            }
            line.push_str(&word);
            line.push(' ');
        };
        for (i, w) in self.words.iter().enumerate() {
            if i % 2 == 0 {
                say(format!("{}.", i / 2 + 1));
            }
            say(w.clone());
        }
        say(result.into());
        out.push_str(line.trim_end());
        out.push('\n');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(moves: &str) -> Line {
        let l = Line::play(Chess::default(), moves.split_whitespace());
        assert_eq!(l.moves.len(), moves.split_whitespace().count(), "every move could be made");
        l
    }

    #[test]
    fn a_game_reads_as_it_is_written() {
        let l = game("e2e4 e7e5 d1h5 b8c6 f1c4 g8f6 h5f7");
        assert_eq!(l.words, ["e4", "e5", "Qh5", "Nc6", "Bc4", "Nf6", "Qxf7#"]);
        assert_eq!(l.end(), Some(End::Mate(Color::White)));
        let (taken, lead) = l.taken(7);
        assert_eq!((taken[0].as_slice(), taken[1].len(), lead), (&[Role::Pawn][..], 0, 1));
        let pgn = l.pgn(&[("White", "A \"B\"\n".into())], "1-0");
        assert_eq!(pgn, "[White \"A \\\"B\\\"\"]\n\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n");
    }

    #[test]
    fn what_cannot_be_played_is_not() {
        let p = Chess::default();
        for m in ["e2e5", "e7e5", "", "e2", "0000", "e2e4q", "é2e4", "P@e4", "e2e4e2e4"] {
            assert!(read(&p, m).is_none(), "{m}");
        }
        assert_eq!(Line::play(p, ["e2e4", "e2e4", "e7e5"]).moves.len(), 1);
    }

    #[test]
    fn a_king_castles_two_squares() {
        let l = game("e2e4 e7e5 g1f3 b8c6 f1c4 f8c5");
        let m = read(l.now(), "e1g1").expect("castling, as it's usually written");
        assert_eq!((uci(m).as_str(), lands(m)), ("e1g1", Square::G1));
        let long = from_fen("r3k3/8/8/8/8/8/8/4K3 b q - 0 1").unwrap();
        assert_eq!(lands(read(&long, "e8c8").unwrap()), Square::C8);
    }

    #[test]
    fn a_draw_is_one() {
        let l = game("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1");
        assert_eq!(l.end(), None);
        let l = game("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8");
        assert_eq!(l.end(), Some(End::Repetition));
        assert_eq!(Line::new(from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap()).end(), Some(End::Stalemate));
        assert_eq!(Line::new(from_fen("7k/8/6K1/8/8/8/8/8 b - - 0 1").unwrap()).end(), Some(End::Material));
        assert_eq!(Line::new(from_fen("7k/8/6K1/8/8/8/8/R7 b - - 100 90").unwrap()).end(), Some(End::Fifty));
    }
}

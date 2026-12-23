//! The puzzles: positions from games on Lichess, from its public database (CC0),
//! picked for being short and clear. Each line is an id, the position, the moves
//! (the first is the other side's), how hard it is, and what it's about.

use super::rules::{self, Line};

static ALL: &str = include_str!("puzzles.txt");

#[derive(Clone, Debug, PartialEq)]
pub struct Puzzle {
    pub id: &'static str,
    pub fen: String,
    pub moves: Vec<&'static str>,
    pub hard: u32,
    pub about: &'static str,
}

fn read(line: &'static str) -> Option<Puzzle> {
    let mut f = line.split('|');
    let (id, board, moves, hard, about) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
    Some(Puzzle { id, fen: format!("{board} 0 1"), moves: moves.split(' ').collect(), hard: hard.parse().ok()?, about })
}

/// Which of the three shelves it's on.
fn level(hard: u32) -> &'static str {
    match hard {
        0..=1152 => "easy",
        1153..=1617 => "medium",
        _ => "hard",
    }
}

fn of(which: &str) -> impl Iterator<Item = Puzzle> + '_ {
    ALL.lines().filter_map(read).filter(move |p| level(p.hard) == which)
}

#[cfg(any(test, debug_assertions))]
pub fn by_id(id: &str) -> Option<Puzzle> {
    ALL.lines().filter_map(read).find(|p| p.id == id)
}

pub fn count() -> usize {
    ALL.lines().count()
}

/// One you haven't solved. When you've solved them all they begin again.
pub fn next(which: &str, solved: &[String], but: &str, luck: f32) -> Option<Puzzle> {
    let pick = |mut v: Vec<Puzzle>| (!v.is_empty()).then(|| v.swap_remove(((luck * v.len() as f32) as usize).min(v.len() - 1)));
    let fresh = of(which).filter(|p| p.id != but && !solved.iter().any(|s| s == p.id)).collect();
    pick(fresh).or_else(|| pick(of(which).filter(|p| p.id != but).collect()))
}

/// What to look for, without saying where.
pub fn about(theme: &str) -> &'static str {
    match theme {
        "mate1" => "There’s a mate in one move.",
        "mate2" => "There’s a mate in two moves.",
        "mate3" => "There’s a mate in three moves.",
        "discovered" => "A piece that steps aside lets another one attack.",
        "fork" => "One piece can attack two at once.",
        "skewer" => "Two of their pieces stand in one line, the dearer one in front.",
        "pin" => "One of their pieces can’t move without giving up what’s behind it.",
        "loose" => "Something of theirs stands unguarded.",
        "pawn" => "A pawn does the work here.",
        "promotion" => "A pawn is close to becoming a queen.",
        "deflection" => "One of their pieces guards something. Draw it away.",
        "defence" => "You’re under attack. Find the move that holds everything.",
        "quiet" => "The strongest move here is a quiet one: no check, nothing taken.",
        "attraction" => "Draw one of their pieces onto a worse square.",
        "interference" => "Put something between two of their pieces that guard each other.",
        "trapped" => "One of their pieces has nowhere left to go.",
        "sacrifice" => "Give something up, and get more back.",
        _ => "Look at the checks first, then at what can be taken.",
    }
}

/// Whether a move is the one looked for: any mate will do where a mate is asked.
pub fn right(p: &Puzzle, line: &Line, mv: &str) -> bool {
    let at = line.moves.len();
    if p.moves.get(at) == Some(&mv) {
        return true;
    }
    let mut l = line.clone();
    p.about.starts_with("mate") && l.push(mv) && matches!(l.end(), Some(rules::End::Mate(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_puzzle_can_be_played() {
        let mut ids = HashSet::new();
        for l in ALL.lines() {
            let p = read(l).unwrap_or_else(|| panic!("{l}"));
            assert!(ids.insert(p.id), "{} is there twice", p.id);
            let start = rules::from_fen(&p.fen).unwrap_or_else(|| panic!("{l}"));
            let line = Line::play(start, p.moves.iter().copied());
            assert_eq!(line.moves.len(), p.moves.len(), "{l}");
            assert!(p.moves.len() % 2 == 0, "yours is the last move: {l}");
            assert!(!p.about.starts_with("mate") || matches!(line.end(), Some(rules::End::Mate(_))), "{l}");
        }
        for w in ["easy", "medium", "hard"] {
            assert!(of(w).count() > 500, "{w}: {}", of(w).count());
        }
    }

    #[test]
    fn a_solved_one_waits_its_turn() {
        let all: Vec<String> = of("easy").map(|p| p.id.to_string()).collect();
        let but_one = &all[1..];
        assert_eq!(next("easy", but_one, "", 0.99).unwrap().id, all[0]);
        assert!(next("easy", &all, "", 0.5).is_some(), "they begin again");
        assert_ne!(next("easy", but_one, &all[0], 0.3).unwrap().id, all[0], "not the one you're looking at");
    }

    #[test]
    fn another_mate_is_right_too() {
        let p = Puzzle { id: "x", fen: "6k1/R7/1R6/8/8/8/2Q5/K7 b - - 0 1".into(), moves: vec!["g8f8", "b6b8"], hard: 600, about: "mate1" };
        let l = Line::play(rules::from_fen(&p.fen).unwrap(), ["g8f8"]);
        assert!(right(&p, &l, "b6b8"));
        assert!(right(&p, &l, "c2c8"), "the queen mates as well");
        assert!(!right(&p, &l, "a7b7"));
    }
}

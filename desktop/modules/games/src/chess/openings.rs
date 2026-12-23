//! The openings by name: https://github.com/lichess-org/chess-openings (CC0), a
//! line each, `name|moves`, in the order of the moves.

use std::sync::LazyLock;

/// The moves and the name, for looking them up by the moves.
static LINES: LazyLock<Vec<(&str, &str)>> =
    LazyLock::new(|| include_str!("openings.txt").lines().filter_map(|l| l.split_once('|')).map(|(name, moves)| (moves, name)).collect());

/// Whether a game that began this way is still in the book, and what the opening
/// is called if it has a name just there.
pub fn at(words: &[String]) -> Option<Option<&'static str>> {
    let moves = words.join(" ");
    if moves.is_empty() {
        return None;
    }
    let from = LINES.partition_point(|l| l.0 < moves.as_str());
    let (first, name) = LINES.get(from)?;
    let rest = first.strip_prefix(&moves)?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.is_empty().then_some(*name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::rules::Line;
    use shakmaty::{Chess, san::SanPlus};

    fn game(t: &str) -> Vec<String> {
        t.split(' ').map(String::from).collect()
    }

    #[test]
    fn an_opening_is_known_by_its_moves() {
        assert_eq!(at(&game("e4 c5")), Some(Some("Sicilian Defense")));
        assert_eq!(at(&game("e4 e5 Nf3 Nc6 Bb5")), Some(Some("Ruy Lopez")));
        // on the way to one, and out of the book
        assert_eq!(at(&game("e4 e5 Nf3 Nc6 Bb5 a6 Ba4 Nf6 O-O Be7 Re1")).map(|n| n.is_some()), Some(false));
        assert_eq!(at(&game("e4 e5 Ke2 Ke7 Ke1")), None);
        assert_eq!(at(&[]), None);
    }

    #[test]
    fn the_book_is_in_order_and_can_be_played() {
        assert!(LINES.len() > 3800 && LINES.windows(2).all(|w| w[0].0 < w[1].0));
        for (moves, name) in LINES.iter().step_by(7) {
            let mut l = Line::new(Chess::default());
            for w in moves.split(' ') {
                let m = w.parse::<SanPlus>().unwrap().san.to_move(l.now()).unwrap_or_else(|_| panic!("{name}: {w}"));
                l.make(m);
            }
            assert_eq!(l.words.join(" "), *moves, "{name}");
        }
    }
}

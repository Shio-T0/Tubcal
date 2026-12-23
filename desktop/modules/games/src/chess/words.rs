//! What a game is called and what happened in it, in plain words.

use super::game::{Foe, Game, How, Over};
use tubcal_core::fmt;

pub fn level(n: u8) -> &'static str {
    ["Very gentle", "Gentle", "Easy-going", "Casual", "Steady", "Good", "Strong", "Its best"][usize::from(n.clamp(1, 8)) - 1]
}

/// The other side, at the start of a sentence.
pub fn they(g: &Game) -> String {
    match &g.foe {
        Foe::Computer { .. } => "The computer".into(),
        _ if g.name.is_empty() => "Your friend".into(),
        _ => g.name.clone(),
    }
}

/// How you got to this table.
pub fn way(g: &Game) -> String {
    match &g.foe {
        Foe::Computer { level: n } => format!("The computer · {}", level(*n)),
        Foe::Code { .. } => "With a code".into(),
        Foe::Chat { .. } => "Through Chat".into(),
        Foe::Lichess { .. } => "On Lichess".into(),
    }
}

pub fn kind(g: &Game) -> &'static str {
    match &g.foe {
        Foe::Computer { .. } => "computer",
        Foe::Code { .. } => "code",
        Foe::Chat { .. } => "chat",
        Foe::Lichess { .. } => "lichess",
    }
}

/// "white" or "black": the pieces that are yours.
pub fn yours(g: &Game) -> &'static str {
    if g.white { "white" } else { "black" }
}

fn moves(g: &Game) -> String {
    fmt::plural_of(g.moves.len().div_ceil(2), "move", "moves")
}

/// How it ended: who won, and by what.
pub fn ended(g: &Game) -> (String, String) {
    let Some(Over { how, won }) = g.over else { return Default::default() };
    let they = they(g);
    let title = match (how, won) {
        (How::Declined, _) => "No game this time".into(),
        (_, Some(true)) => "You won".into(),
        (_, Some(false)) => format!("{they} won"),
        (_, None) => "A draw".into(),
    };
    let who = |yours: bool| if yours { "You".to_string() } else { they.clone() };
    let lost = won.map(|w| !w).unwrap_or(false);
    let line = match how {
        How::Mate => format!("Checkmate, after {}.", moves(g)),
        How::Stalemate => format!("Stalemate, after {}: no move left, and no check.", moves(g)),
        How::Material => "There’s too little left on the board to win with.".into(),
        How::Repetition => "The same position came three times.".into(),
        How::Fifty => "Fifty moves went by with nothing taken and no pawn moved.".into(),
        How::Resigned => format!("{} gave up after {}.", who(lost), moves(g)),
        How::Agreed => format!("Agreed after {}.", moves(g)),
        How::Declined => "The invitation was turned down, or taken back.".into(),
        How::Time if won.is_none() => "Time ran out, with too little left to win with.".into(),
        How::Time => format!("{} ran out of time after {}.", who(lost), moves(g)),
        How::Left => format!("{} left after {}.", who(lost), moves(g)),
    };
    (title, line)
}

/// One line about a game in a list.
pub fn line(g: &Game, last: Option<&str>) -> String {
    if let Some(o) = g.over {
        let by = match o.how {
            How::Mate => "checkmate",
            How::Stalemate => "stalemate",
            How::Material => "too little left",
            How::Repetition => "repetition",
            How::Fifty => "fifty quiet moves",
            How::Resigned => match o.won {
                Some(true) => "they gave up",
                _ => "you gave up",
            },
            How::Agreed => "agreed",
            How::Declined => return "It didn’t come to a game".into(),
            How::Time => "time ran out",
            How::Left => match o.won {
                Some(true) => "they left",
                _ => "you left",
            },
        };
        let what = match o.won {
            Some(true) => "You won",
            Some(false) => "You lost",
            None => "Drawn",
        };
        return format!("{what}, {by}, {}", moves(g));
    }
    if g.asked {
        return format!("Asks you to a game. You’d have the {} pieces.", yours(g));
    }
    if g.waiting() {
        return match &g.foe {
            Foe::Code { code, .. } if !code.is_empty() => "Waiting for your friend to type the code".into(),
            _ => "Invited, and no answer yet".into(),
        };
    }
    let after = last.map(|w| format!(", after {w}")).unwrap_or_default();
    match (g.your_turn(), g.computer()) {
        (true, _) => format!("Your move{after}"),
        (false, true) => "The computer is thinking".into(),
        (false, false) => format!("Their move{after}"),
    }
}

/// The name on a card: the computer has its level there.
pub fn name(g: &Game) -> String {
    match &g.foe {
        Foe::Computer { level: n } => format!("The computer, {}", level(*n).to_lowercase()),
        Foe::Code { peer, .. } if peer.is_empty() && g.name.is_empty() => "A friend, with a code".into(),
        _ => they(g),
    }
}

/// White's share of the point, seen from one side, in words.
pub fn standing(share: f32) -> &'static str {
    match share {
        s if s >= 0.94 => "won",
        s if s >= 0.76 => "much better",
        s if s >= 0.58 => "a little better",
        s if s > 0.42 => "even",
        s if s > 0.24 => "a little worse",
        s if s > 0.06 => "much worse",
        _ => "lost",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_it_ended_names_the_right_side() {
        let mut g = Game::new("a".repeat(32), Foe::Chat { talk: "t".into(), who: "w".into() }, "Anna".into(), false, 1);
        g.moves = vec!["e2e4".into(), "e7e5".into(), "g1f3".into()];
        g.tie.joined = true;
        assert_eq!(line(&g, Some("Nf3")), "Your move, after Nf3");
        g.over = Some(Over { how: How::Resigned, won: Some(false) });
        assert_eq!(ended(&g), ("Anna won".into(), "You gave up after 2 moves.".into()));
        g.over = Some(Over { how: How::Time, won: Some(true) });
        assert_eq!(ended(&g), ("You won".into(), "Anna ran out of time after 2 moves.".into()));
        g.over = Some(Over { how: How::Agreed, won: None });
        assert_eq!(line(&g, None), "Drawn, agreed, 2 moves");
    }
}

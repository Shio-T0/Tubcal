//! What two friends' Tubcals say to each other about a game. Every letter has
//! the whole game in it as its writer sees it, so the last one is always enough:
//! one that's lost, late or comes twice does no harm. Nothing in a letter is
//! believed until the rules allow it: the other side can only make its own moves.

use super::game::{Ask, Foe, Game, How, Over, Tie, is_id};
use super::rules;
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
/// The longest a game may get here. The longest ever played had 538 moves.
const MOVES_MAX: usize = 1200;
pub const LETTER_MAX: usize = 16 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Letter {
    pub v: u32,
    /// Which of the minigames.
    pub game: String,
    pub id: String,
    /// The writer's letters are numbered.
    pub n: u32,
    /// The writer has the white pieces.
    pub white: bool,
    /// The moves so far: "e2e4 e7e5 g1f3".
    pub moves: String,
    pub backs: u32,
    pub ask: Ask,
    /// How the writer ended it: "", "resigned", "agreed", "declined".
    pub over: String,
    /// The writer's name, as they'd like to be called here.
    pub name: String,
    /// The last letter of yours they've read.
    pub read: u32,
}

/// What a letter brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Joined,
    Moved,
    /// They gave your moves back, or you're asked to give theirs.
    Backed,
    AsksBack,
    AsksDraw,
    /// They'd rather not: your question is gone.
    Refused,
    Over,
    /// They haven't had your last letter.
    Behind,
}

/// Names come from others: a short line of plain words.
pub fn plain(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect()
}

/// The next letter about a game.
pub fn write(g: &mut Game, name: &str) -> Letter {
    g.tie.sent += 1;
    again(g, name)
}

/// The last one once more.
pub fn again(g: &Game, name: &str) -> Letter {
    Letter {
        v: VERSION,
        game: "chess".into(),
        id: g.id.clone(),
        n: g.tie.sent,
        white: g.white,
        moves: g.moves.join(" "),
        backs: g.tie.backs,
        ask: g.tie.mine,
        over: match g.over {
            // yours to tell; a mate they can see for themselves
            Some(Over { how: How::Resigned, won: Some(false) }) => "resigned",
            Some(Over { how: How::Agreed, .. }) => "agreed",
            Some(Over { how: How::Declined, .. }) => "declined",
            _ => "",
        }
        .into(),
        name: plain(name),
        read: g.tie.read,
    }
}

pub fn sound(l: &Letter) -> bool {
    l.v == VERSION && l.game == "chess" && is_id(&l.id) && l.moves.len() <= MOVES_MAX * 6
}

/// A game somebody asks you to, from their first letter.
pub fn invited(l: &Letter, foe: Foe, name: String, now: i64) -> Option<Game> {
    // one who has read a letter of yours is answering, not asking
    if !sound(l) || !l.over.is_empty() || !l.moves.is_empty() || l.read != 0 {
        return None;
    }
    let mut g = Game::new(l.id.clone(), foe, name, !l.white, now);
    g.asked = true;
    g.tie = Tie { read: l.n, ..Default::default() };
    Some(g)
}

/// Takes in what the other side wrote.
pub fn receive(g: &mut Game, l: &Letter, now: i64) -> Vec<News> {
    if !sound(l) || l.id != g.id || l.white == g.white {
        return vec![];
    }
    g.tie.reached = g.tie.reached.max(l.read.min(g.tie.sent));
    let behind = l.read < g.tie.sent;
    if l.n <= g.tie.read {
        return if behind { vec![News::Behind] } else { vec![] };
    }
    g.tie.read = l.n;
    let mut news = vec![];
    if g.over.is_some() {
        return if behind { vec![News::Behind] } else { news };
    }
    if !g.tie.joined && l.over != "declined" {
        g.tie.joined = true;
        news.push(News::Joined);
    }
    let theirs: Vec<&str> = l.moves.split_whitespace().take(MOVES_MAX).collect();
    let same = |a: &[String], b: &[&str]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a == b);

    // they gave back what you asked for
    if l.backs == g.tie.backs + 1
        && let Ask::Back(to) = g.tie.mine
        && to < g.moves.len()
        && same(&g.moves[..to], &theirs)
    {
        g.moves.truncate(to);
        g.seen = g.seen.min(to);
        g.tie.backs = l.backs;
        g.tie.mine = Ask::Nothing;
        news.push(News::Backed);
    } else if l.backs == g.tie.backs && theirs.len() == g.moves.len() + 1 && same(&g.moves, &theirs[..g.moves.len()]) {
        // one move more, and it was theirs to make
        let their_turn = !(g.moves.len() % 2 == 0) == g.white;
        let mut line = g.line();
        if their_turn && line.push(theirs[g.moves.len()]) {
            g.moves.push(rules::uci(*line.moves.last().expect("just made")));
            news.push(News::Moved);
            // moving on is an answer too
            g.tie.mine = Ask::Nothing;
            g.settle(&line);
        }
    }
    // a question of yours they put away without a word
    let asked = g.tie.mine;
    let level = l.backs == g.tie.backs && same(&g.moves, &theirs);

    match l.over.as_str() {
        "resigned" if g.over.is_none() => g.over = Some(Over { how: How::Resigned, won: Some(true) }),
        "declined" if g.moves.is_empty() => g.over = Some(Over { how: How::Declined, won: None }),
        // only when you asked, and nothing was played since
        "agreed" if g.over.is_none() && level && matches!(asked, Ask::Draw(at) if at == g.moves.len()) => {
            g.over = Some(Over { how: How::Agreed, won: None });
        }
        _ => {}
    }

    let ask = match l.ask {
        Ask::Draw(at) if at == g.moves.len() && level => l.ask,
        // back to a turn of theirs, and only a move or two
        Ask::Back(to) if level && to < g.moves.len() && g.moves.len() - to <= 2 && (to % 2 == 0) != g.white => l.ask,
        _ => Ask::Nothing,
    };
    if ask != g.tie.theirs {
        g.tie.theirs = ask;
        match ask {
            Ask::Draw(_) => news.push(News::AsksDraw),
            Ask::Back(_) => news.push(News::AsksBack),
            Ask::Nothing => {}
        }
    }
    if g.over.is_some() {
        g.tie.mine = Ask::Nothing;
        g.tie.theirs = Ask::Nothing;
        news.push(News::Over);
    } else if asked != Ask::Nothing && l.read >= g.tie.sent && level && !news.contains(&News::Backed) {
        // they read the question and wrote something else
        g.tie.mine = Ask::Nothing;
        news.push(News::Refused);
    }
    if !news.is_empty() {
        g.at = now;
    }
    if behind {
        news.push(News::Behind);
    }
    news
}

/// Yes to what they ask. False: there's nothing to say yes to any more.
pub fn agree(g: &mut Game) -> bool {
    match std::mem::take(&mut g.tie.theirs) {
        Ask::Draw(at) if at == g.moves.len() && g.over.is_none() => {
            g.over = Some(Over { how: How::Agreed, won: None });
            g.tie.mine = Ask::Nothing;
            true
        }
        Ask::Back(to) if to < g.moves.len() && g.over.is_none() => {
            g.moves.truncate(to);
            g.seen = g.seen.min(to);
            g.tie.backs += 1;
            g.tie.mine = Ask::Nothing;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sides of one game, and the post between them.
    struct Pair {
        a: Game,
        b: Game,
    }

    fn pair() -> Pair {
        let mut a = Game::new(super::super::game::new_id(), Foe::Chat { talk: "t".into(), who: "w".into() }, "Bo".into(), true, 1);
        let l = write(&mut a, "Anna");
        let mut b = invited(&l, Foe::Chat { talk: "t".into(), who: "w".into() }, plain(&l.name), 1).expect("an invitation");
        assert!(a.waiting() && b.waiting() && !b.white && b.name == "Anna");
        b.tie.joined = true;
        let l = write(&mut b, "Bo");
        assert_eq!(receive(&mut a, &l, 2), [News::Joined]);
        assert!(a.your_turn() && !b.your_turn());
        Pair { a, b }
    }

    fn step(g: &mut Game, m: &str) -> Letter {
        let mut line = g.line();
        assert!(line.push(m), "{m}");
        g.moves.push(m.into());
        g.tie.theirs = Ask::Nothing;
        g.tie.mine = Ask::Nothing;
        g.settle(&line);
        write(g, "x")
    }

    #[test]
    fn a_game_goes_back_and_forth() {
        let Pair { mut a, mut b } = pair();
        for (n, m) in ["f2f3", "e7e5", "g2g4", "d8h4"].into_iter().enumerate() {
            let (from, to) = if n % 2 == 0 { (&mut a, &mut b) } else { (&mut b, &mut a) };
            let l = step(from, m);
            assert_eq!(receive(to, &l, 3)[0], News::Moved);
        }
        assert_eq!(a.over, Some(Over { how: How::Mate, won: Some(false) }));
        assert_eq!(b.over, Some(Over { how: How::Mate, won: Some(true) }));
        assert_eq!((a.result(), b.result()), ("0-1", "0-1"));
    }

    #[test]
    fn a_letter_that_is_late_or_comes_twice_does_no_harm() {
        let Pair { mut a, mut b } = pair();
        let one = step(&mut a, "e2e4");
        assert_eq!(receive(&mut b, &one, 3), [News::Moved]);
        assert_eq!(receive(&mut b, &one, 3), []);
        let two = step(&mut b, "e7e5");
        let _lost = two;
        // the next one has it all
        let again = again(&b, "x");
        assert_eq!(receive(&mut a, &again, 4), [News::Moved]);
        assert_eq!(a.moves, b.moves);
        assert_eq!(receive(&mut b, &one, 4), [News::Behind], "an old letter shows they hadn't read yours then");
        assert_eq!(b.moves.len(), 2);
    }

    #[test]
    fn nobody_moves_for_the_other_or_against_the_rules() {
        let Pair { a, mut b } = pair();
        let fake = |moves: &str, n: u32| Letter { n, moves: moves.into(), ..again(&a, "x") };
        // two at once, an illegal one, one in Black's name, a changed past
        for (i, m) in ["e2e4 e7e5", "e2e5", "", "zzzz", "e2e4 e7e5 g1f3"].into_iter().enumerate() {
            let news = receive(&mut b, &fake(m, 10 + i as u32), 3);
            assert!(!news.contains(&News::Moved) && b.moves.is_empty(), "{m}");
        }
        assert_eq!(receive(&mut b, &fake("e2e4", 20), 3)[0], News::Moved);
        step(&mut b, "e7e5");
        assert!(!receive(&mut b, &fake("d2d4 e7e5 g1f3", 21), 3).contains(&News::Moved));
        assert_eq!(b.moves, ["e2e4", "e7e5"]);
        // the wrong game, the wrong side
        assert_eq!(receive(&mut b, &Letter { id: "0".repeat(32), ..fake("", 22) }, 3), []);
        assert_eq!(receive(&mut b, &Letter { white: false, ..fake("", 23) }, 3), []);
    }

    #[test]
    fn a_move_is_given_back_only_when_both_want_it() {
        let Pair { mut a, mut b } = pair();
        let l = step(&mut a, "e2e4");
        receive(&mut b, &l, 3);
        // nobody asked: a shorter game isn't believed
        let cheat = Letter { n: 50, backs: 1, moves: String::new(), ..again(&a, "x") };
        let mut c = b.clone();
        receive(&mut c, &cheat, 3);
        assert_eq!(c.moves.len(), 1);

        a.tie.mine = Ask::Back(0);
        let l = write(&mut a, "x");
        assert_eq!(receive(&mut b, &l, 4), [News::AsksBack]);
        assert!(agree(&mut b) && b.moves.is_empty());
        let l = write(&mut b, "x");
        assert_eq!(receive(&mut a, &l, 5), [News::Backed]);
        assert!(a.moves.is_empty() && a.your_turn() && a.tie.mine == Ask::Nothing);
        // and it goes on
        let l = step(&mut a, "d2d4");
        assert_eq!(receive(&mut b, &l, 6), [News::Moved]);
    }

    #[test]
    fn a_draw_takes_two() {
        let Pair { mut a, mut b } = pair();
        // agreed to what nobody offered
        let cheat = Letter { n: 50, over: "agreed".into(), ..again(&b, "x") };
        let mut c = a.clone();
        receive(&mut c, &cheat, 3);
        assert_eq!(c.over, None);

        a.tie.mine = Ask::Draw(0);
        let l = write(&mut a, "x");
        assert_eq!(receive(&mut b, &l, 3), [News::AsksDraw]);
        // no
        b.tie.theirs = Ask::Nothing;
        let l = write(&mut b, "x");
        assert_eq!(receive(&mut a, &l, 4), [News::Refused]);
        // yes
        a.tie.mine = Ask::Draw(0);
        let l = write(&mut a, "x");
        receive(&mut b, &l, 5);
        assert!(agree(&mut b));
        let l = write(&mut b, "x");
        assert_eq!(receive(&mut a, &l, 6), [News::Over]);
        assert_eq!((a.over, b.over), (Some(Over { how: How::Agreed, won: None }), Some(Over { how: How::Agreed, won: None })));
    }

    #[test]
    fn giving_up_and_saying_no() {
        let Pair { mut a, mut b } = pair();
        a.over = Some(Over { how: How::Resigned, won: Some(false) });
        let l = write(&mut a, "x");
        assert_eq!(receive(&mut b, &l, 3), [News::Over]);
        assert_eq!(b.over, Some(Over { how: How::Resigned, won: Some(true) }));

        let mut a = Game::new(super::super::game::new_id(), Foe::Chat { talk: "t".into(), who: "w".into() }, "Bo".into(), true, 1);
        let l = write(&mut a, "Anna");
        let mut b = invited(&l, Foe::Chat { talk: "t".into(), who: "w".into() }, "Anna".into(), 1).unwrap();
        b.over = Some(Over { how: How::Declined, won: None });
        let l = write(&mut b, "Bo");
        assert_eq!(receive(&mut a, &l, 2), [News::Over]);
        assert!(!a.tie.joined);
    }

    #[test]
    fn a_name_is_a_short_line() {
        assert_eq!(plain("  An\u{202e}na\n Berg\u{7} "), "Anna Berg");
        assert_eq!(plain(&"x".repeat(99)).len(), 40);
    }
}

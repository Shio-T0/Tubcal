//! What's kept between starts: the games, the puzzles you've solved, and how
//! the board is set. One private file, `state/games/chess.json`: it names the
//! people you play with, so it never goes anywhere else.

use super::game::Game;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::PathBuf;
use tubcal_core::local;

/// Finished games beyond this many go, the oldest first.
const FINISHED_MAX: usize = 400;
const GONE_MAX: usize = 600;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub games: Vec<Game>,
    /// Friends' games you turned down or deleted, and when: an old letter about
    /// one doesn't bring it back.
    pub gone: Vec<(String, i64)>,
    /// Ids of the puzzles you've solved.
    pub solved: Vec<String>,
    /// easy | medium | hard
    pub puzzles: String,
    /// What friends see when you play by code.
    pub name: String,
    /// The last level, side and way you began with.
    pub level: u8,
    pub side: String,
}

impl Default for Kept {
    fn default() -> Self {
        Kept { games: vec![], gone: vec![], solved: vec![], puzzles: "easy".into(), name: String::new(), level: 3, side: "either".into() }
    }
}

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
}

pub fn folder() -> PathBuf {
    local::state_dir().join("games")
}

fn path() -> PathBuf {
    folder().join("chess.json")
}

fn load() -> Kept {
    let Ok(text) = std::fs::read(path()) else { return Kept::default() };
    match serde_json::from_slice(&text) {
        Ok(k) => k,
        Err(e) => {
            // never write over games that couldn't be read
            eprintln!("tubcal: games: chess.json can't be read ({e}); it's put aside");
            let _ = std::fs::rename(path(), folder().join("chess.unreadable.json"));
            Kept::default()
        }
    }
}

pub fn with<T>(f: impl FnOnce(&Kept) -> T) -> T {
    KEPT.with(|k| {
        if k.borrow().is_none() {
            let kept = load();
            *k.borrow_mut() = Some(kept);
        }
        f(k.borrow().as_ref().expect("loaded just now"))
    })
}

/// Changes something and writes it down.
pub fn change<T>(f: impl FnOnce(&mut Kept) -> T) -> T {
    KEPT.with(|k| {
        let mut k = k.borrow_mut();
        let k = k.get_or_insert_with(load);
        let out = f(k);
        tidy(k);
        // a private session leaves nothing about what you did by yourself
        let bytes = if local::private() {
            let mut k = k.clone();
            k.games.retain(|g| !g.computer());
            serde_json::to_vec(&k)
        } else {
            serde_json::to_vec(k)
        };
        if let Ok(b) = bytes
            && let Err(e) = local::write_private(&path(), &b, false)
        {
            eprintln!("tubcal: games: not kept: {e}");
        }
        out
    })
}

fn tidy(k: &mut Kept) {
    let done = k.games.iter().filter(|g| g.over.is_some()).count();
    if done > FINISHED_MAX {
        let mut old: Vec<(i64, String)> = k.games.iter().filter(|g| g.over.is_some()).map(|g| (g.at, g.id.clone())).collect();
        old.sort();
        for (_, id) in old.into_iter().take(done - FINISHED_MAX) {
            take_away(k, |g| g.id == id);
        }
    }
    if k.gone.len() > GONE_MAX {
        let n = k.gone.len() - GONE_MAX;
        k.gone.drain(..n);
    }
}

fn take_away(k: &mut Kept, which: impl Fn(&Game) -> bool) {
    let now = tubcal_core::fmt::now();
    k.gone.extend(k.games.iter().filter(|g| which(g) && !g.computer()).map(|g| (g.id.clone(), now)));
    k.games.retain(|g| !which(g));
}

pub fn game(id: &str) -> Option<Game> {
    with(|k| k.games.iter().find(|g| g.id == id).cloned())
}

/// Puts a game in place of its old self, or beside the others.
pub fn put(g: Game) {
    change(|k| match k.games.iter_mut().find(|x| x.id == g.id) {
        Some(x) => *x = g,
        None => k.games.push(g),
    });
}

/// Changes one game, if it's still there.
pub fn edit<T>(id: &str, f: impl FnOnce(&mut Game) -> T) -> Option<T> {
    if !with(|k| k.games.iter().any(|g| g.id == id)) {
        return None;
    }
    change(|k| k.games.iter_mut().find(|g| g.id == id).map(f))
}

pub fn drop_game(id: &str) {
    change(|k| take_away(k, |g| g.id == id));
}

pub fn drop_finished() {
    change(|k| take_away(k, |g| g.over.is_some()));
}

/// A game of yours once, that you no longer want to hear of.
pub fn is_gone(id: &str) -> bool {
    with(|k| k.gone.iter().any(|(x, _)| x == id))
}

#[cfg(test)]
mod tests {
    use super::super::game::{Foe, How, Over};
    use super::*;

    #[test]
    fn the_oldest_finished_games_go_first_and_stay_away() {
        let mut k = Kept::default();
        for i in 0..FINISHED_MAX + 3 {
            let mut g = Game::new(format!("{i:032x}"), Foe::Chat { talk: "t".into(), who: "w".into() }, "Anna".into(), true, i as i64);
            g.over = (i != 1).then_some(Over { how: How::Agreed, won: None });
            k.games.push(g);
        }
        tidy(&mut k);
        assert_eq!(k.games.iter().filter(|g| g.over.is_some()).count(), FINISHED_MAX);
        assert!(k.games.iter().any(|g| g.at == 1), "one that goes on stays, however old");
        assert_eq!(k.gone.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), [format!("{:032x}", 0), format!("{:032x}", 2)]);
    }

    #[test]
    fn a_file_from_before_still_reads() {
        let k: Kept = serde_json::from_str(r#"{"games":[{"id":"a","foe":{"by":"computer","level":3},"white":true,"began":1,"at":2}],"level":5}"#).unwrap();
        assert_eq!((k.games.len(), k.level, k.puzzles.as_str(), k.games[0].asked), (1, 5, "easy", false));
    }
}

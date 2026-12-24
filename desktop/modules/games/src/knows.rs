//! What Minigames can tell somebody who asks: your games, and whose move it is.

use crate::chess::verdict::{self, Kind};
use crate::chess::{game::Game, keep, words};
use tubcal_core::ask::{Ask, Done, Found, Page, Source, Whole, fit, ranked};
use tubcal_core::{fmt, nav};

pub struct Knows;

fn found(g: &Game, ask: &[String]) -> Found {
    let last = g.line().words.last().cloned();
    let title = format!("Chess with {}", words::name(g));
    let line = words::line(g, last.as_deref());
    Found {
        id: g.id.clone(),
        from: format!("you have the {} pieces", words::yours(g)),
        at: g.at,
        note: if g.over.is_none() && (g.asked || (!g.computer() && g.your_turn())) { "waiting for you".into() } else { String::new() },
        // "a game", "a match" and "chess" are all any of them
        score: fit(ask, &title, "chess game match played", &line),
        title,
        words: line,
    }
}

/// What the look back made of your moves: the ones that stood out, good and bad. Nobody
/// is to make one up for a game that wasn't looked at.
fn judged(g: &Game) -> String {
    let line = g.line();
    let all = verdict::all(&line, &g.worth, &g.better, &g.next, g.white);
    if all.is_empty() {
        return "This game hasn't been looked back at, so nobody knows which moves were good or bad. The look back starts from the game's page once it's over.".into();
    }
    let yours: Vec<&verdict::Verdict> = all.iter().enumerate().filter(|(i, _)| (i % 2 == 0) == g.white).map(|x| x.1).collect();
    let told = |kinds: &[Kind]| -> Vec<String> {
        kinds.iter().flat_map(|k| yours.iter().filter(move |v| v.kind == *k)).take(4).map(|v| format!("- {}. {} {}", v.title, v.words, v.note).trim_end().to_string()).collect()
    };
    let (good, bad) = (told(&[Kind::Brilliant, Kind::Great]), told(&[Kind::Blunder, Kind::Mistake, Kind::Miss]));
    let best = yours.iter().filter(|v| matches!(v.kind, Kind::Best | Kind::Brilliant | Kind::Great)).count();
    format!(
        "The look back at your moves ({best} of {} were the best there was).\nYour best moves:\n{}\nYour worst moves:\n{}",
        yours.len(),
        if good.is_empty() { "- none stood out from the rest".to_string() } else { good.join("\n") },
        if bad.is_empty() { "- no mistakes".to_string() } else { bad.join("\n") }
    )
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their chess games, and whose move it is"
    }
    fn also(&self) -> &'static str {
        "chess, game, minigame, puzzle"
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        let all = keep::with(|k| k.games.iter().map(|g| found(g, &ask.words)).collect());
        done(Ok(ranked(all, &ask)));
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // yours to move first, then the ones still going
        let mut all: Vec<(bool, Found)> = keep::with(|k| k.games.iter().filter(|g| g.over.is_none() || g.at >= ask.since.max(1)).map(|g| (g.over.is_some(), found(g, &[]))).collect());
        all.sort_by_key(|(over, f)| (f.note.is_empty(), *over, std::cmp::Reverse(f.at)));
        done(Ok(all.into_iter().take(ask.most).map(|(_, f)| f).collect()));
    }
    fn at_once(&self) -> bool {
        true
    }
    fn latest_whole(&self) -> bool {
        true
    }
    fn read(&self, id: &str, _about: &str, done: Done<Whole>) {
        let told = keep::with(|k| {
            k.games.iter().find(|g| g.id == id).map(|g| {
                let line = g.line();
                let (title, how) = words::ended(g);
                let moves = line.words.chunks(2).enumerate().map(|(i, m)| format!("{}. {}", i + 1, m.join(" "))).collect::<Vec<_>>().join(" ");
                format!(
                    "Chess with {}. You have the {} pieces. Begun {}.\n{}\n{}\nMoves: {}",
                    words::name(g),
                    words::yours(g),
                    fmt::date(g.began),
                    if g.over.is_some() { format!("{title}. {how}") } else { words::line(g, line.words.last().map(String::as_str)) },
                    judged(g),
                    if moves.is_empty() { "none yet".into() } else { moves }
                )
            })
        });
        done(told.map(Whole::from).ok_or_else(|| "That game isn't here any more.".into()));
    }
    fn pages(&self) -> Vec<Page> {
        vec![
            Page::at("Minigames", "games, home, start", "games"),
            Page::at("Chess", "chess games, new game, play chess", "chess"),
            Page::at("Chess puzzles", "puzzles, puzzle", "chess-puzzles"),
        ]
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        if !keep::with(|k| k.games.iter().any(|g| g.id == id)) {
            return Err("That game isn't here any more.".into());
        }
        nav::go(&format!("chess:{id}"));
        Ok(())
    }
}

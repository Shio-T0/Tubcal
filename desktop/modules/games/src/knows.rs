//! What Minigames can tell somebody who asks: your games, and whose move it is.

use crate::chess::{game::Game, keep, words};
use tubcal_core::ask::{Ask, Done, Found, Source, fit, ranked};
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

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their chess games, and whose move it is"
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
    fn read(&self, id: &str, done: Done<String>) {
        let told = keep::with(|k| {
            k.games.iter().find(|g| g.id == id).map(|g| {
                let line = g.line();
                let (title, how) = words::ended(g);
                let moves = line.words.chunks(2).enumerate().map(|(i, m)| format!("{}. {}", i + 1, m.join(" "))).collect::<Vec<_>>().join(" ");
                format!(
                    "Chess with {}. You have the {} pieces. Begun {}.\n{}\nMoves: {}",
                    words::name(g),
                    words::yours(g),
                    fmt::date(g.began),
                    if g.over.is_some() { format!("{title}. {how}") } else { words::line(g, line.words.last().map(String::as_str)) },
                    if moves.is_empty() { "none yet".into() } else { moves }
                )
            })
        });
        done(told.ok_or_else(|| "That game isn't here any more.".into()));
    }
    fn open(&self, id: &str) -> Result<(), String> {
        if !keep::with(|k| k.games.iter().any(|g| g.id == id)) {
            return Err("That game isn't here any more.".into());
        }
        nav::go(&format!("chess:{id}"));
        Ok(())
    }
}

//! The ways to a friend's board. Two of them carry letters between two Tubcals
//! (`code`, straight to the other computer, and `chat`, through a conversation in
//! the Chat module); on Lichess the server keeps the game (`lichess`).

mod chat;
mod code;
pub mod invite;
mod lichess;
mod net;

use crate::chess::game::{Ask, Foe, Game, How, Over};
use crate::chess::letter::{self, Letter, News};
use crate::chess::{keep, table, words};
use crate::{GameSet, room, ui};
use slint::ComponentHandle;
use tubcal_core::{desk, fmt, nav, toast};

pub fn init() {
    chat::init();
    lichess::init();
    invite::init();
}

pub fn start() {
    code::settle();
    lichess::start();
    chat::start();
}

pub fn minute() {
    code::settle();
    chat::minute();
}

pub fn shutdown() {
    net::shutdown();
}

/// The phone goes to sleep, and is awake again: lines cost it its battery.
#[cfg(phone)]
pub fn rest() {
    code::rest();
    lichess::rest();
}
#[cfg(phone)]
pub fn wake() {
    code::settle();
    lichess::start();
}

/// The module is taken off this computer, with what it kept.
pub fn forget() {
    lichess::unlink(true);
}

/// A game's table was opened: see whether something came.
pub fn opened(id: &str) {
    match keep::game(id).map(|g| g.foe) {
        Some(Foe::Chat { talk, .. }) => {
            chat::look(&talk);
            chat::once_more(id);
        }
        Some(Foe::Code { .. }) => code::settle(),
        _ => {}
    }
}

// ── to them ──────────────────────────────────────────────────────────────────

/// What a friend sees you as.
fn my_name(foe: &Foe) -> String {
    match foe {
        // a conversation has your name already
        Foe::Chat { .. } => String::new(),
        _ => keep::with(|k| k.name.clone()),
    }
}

/// Writes them where the game stands.
fn send(id: &str, words: Option<&str>) {
    // looked up first: nothing may read what's kept while it's being changed
    let Some(foe) = keep::game(id).map(|g| g.foe) else { return };
    let name = my_name(&foe);
    let Some(l) = keep::edit(id, |g| letter::write(g, &name)) else { return };
    match foe {
        Foe::Chat { talk, .. } => chat::send(&talk, &l, words),
        Foe::Code { .. } => code::push(id),
        _ => {}
    }
}

pub fn moved(id: &str, uci: &str) {
    match keep::game(id).map(|g| g.foe) {
        Some(Foe::Lichess { game }) => lichess::play(&game, uci),
        Some(Foe::Computer { .. }) | None => {}
        _ => send(id, None),
    }
}

/// You asked for a draw, or for a move back.
pub fn asked(id: &str) {
    match keep::game(id).map(|g| (g.foe, g.tie.mine)) {
        Some((Foe::Lichess { game }, Ask::Draw(_))) => lichess::say(&game, "draw/yes"),
        Some((Foe::Lichess { game }, Ask::Back(_))) => lichess::say(&game, "takeback/yes"),
        Some((Foe::Computer { .. }, _)) | None => {}
        _ => send(id, None),
    }
}

/// Yes or no to what they asked.
pub fn answer(id: &str, yes: bool) {
    let Some(g) = keep::game(id) else { return };
    if let Foe::Lichess { game } = &g.foe {
        let what = if matches!(g.tie.theirs, Ask::Back(_)) { "takeback" } else { "draw" };
        lichess::say(game, &format!("{what}/{}", if yes { "yes" } else { "no" }));
        keep::edit(id, |g| g.tie.theirs = Ask::Nothing);
        table::changed(id, false);
        return;
    }
    let did = keep::edit(id, |g| {
        if yes {
            letter::agree(g)
        } else {
            g.tie.theirs = Ask::Nothing;
            true
        }
    });
    if did == Some(true) {
        send(id, None);
    }
    table::changed(id, false);
}

pub fn gave_up(id: &str) {
    match keep::game(id).map(|g| (g.foe, g.moves.len())) {
        Some((Foe::Lichess { game }, n)) => lichess::say(&game, if n < 2 { "abort" } else { "resign" }),
        Some((Foe::Computer { .. }, _)) | None => {}
        _ => send(id, None),
    }
}

/// Your invitation, taken back before they sat down.
pub fn withdraw(g: &Game) {
    match &g.foe {
        Foe::Lichess { game } => lichess::cancel(game),
        Foe::Code { code, .. } if !code.is_empty() => code::settle_soon(),
        _ => last_word(g),
    }
}

/// "Not this time", about a game that isn't kept.
fn last_word(g: &Game) {
    let mut g = g.clone();
    g.over = Some(Over { how: How::Declined, won: None });
    let name = my_name(&g.foe);
    let l = letter::write(&mut g, &name);
    match &g.foe {
        Foe::Chat { talk, .. } => chat::send(talk, &l, None),
        Foe::Code { peer, .. } => code::post(peer, l),
        _ => {}
    }
}

pub fn accept(id: &str) {
    let Some(g) = keep::game(id).filter(|g| g.asked) else { return };
    if let Foe::Lichess { game } = &g.foe {
        lichess::accept(game);
        return;
    }
    keep::edit(id, |g| {
        g.asked = false;
        g.tie.joined = true;
        g.at = fmt::now();
    });
    send(id, None);
    sit_down(id);
}

pub fn decline(id: &str) {
    let Some(g) = keep::game(id).filter(|g| g.asked) else { return };
    match &g.foe {
        Foe::Lichess { game } => lichess::decline(game),
        _ => last_word(&g),
    }
    keep::drop_game(id);
    room::relist();
}

/// Another game with the same friend. The colours change hands.
pub fn again(g: &Game) {
    match &g.foe {
        Foe::Chat { talk, who } => {
            let id = chat::invite(talk, who, &g.name, !g.white);
            nav::replace(&format!("chess:{id}"));
        }
        Foe::Code { peer, .. } if !peer.is_empty() && fmt::now() - g.at < code::REMEMBERED => {
            let mut n = Game::new(crate::chess::game::new_id(), Foe::Code { peer: peer.clone(), code: String::new() }, g.name.clone(), !g.white, fmt::now());
            letter::write(&mut n, "");
            let id = n.id.clone();
            keep::put(n);
            code::push(&id);
            nav::replace(&format!("chess:{id}"));
        }
        Foe::Lichess { .. } => invite::again_on_lichess(&g.name, !g.white),
        _ => invite::open("code"),
    }
}

/// Opens a game's table, in place of another one.
fn sit_down(id: &str) {
    let route = format!("chess:{id}");
    if table::shown().as_deref() == Some(id) {
        table::changed(id, false);
    } else if table::shown().is_some() {
        nav::replace(&route);
    } else {
        nav::go(&route);
    }
    room::relist();
}

// ── from them ────────────────────────────────────────────────────────────────

/// A letter about a game that's kept. Who wrote it was looked at already.
fn came(id: &str, l: &Letter) -> Vec<News> {
    let was_asked = keep::game(id).is_some_and(|g| g.asked);
    let Some(news) = keep::edit(id, |g| {
        let news = letter::receive(g, l, fmt::now());
        if matches!(g.foe, Foe::Code { .. }) && !letter::plain(&l.name).is_empty() {
            g.name = letter::plain(&l.name);
        }
        if g.asked && g.over.is_none() {
            // they ask: nobody sat down yet
            g.tie.joined = false;
        }
        news
    }) else {
        return vec![];
    };
    let Some(g) = keep::game(id) else { return news };
    if was_asked && g.over.is_some() {
        // they took it back
        keep::drop_game(id);
        if table::shown().as_deref() == Some(id) {
            nav::go("chess");
        }
        room::relist();
        return news;
    }
    let real: Vec<News> = news.iter().copied().filter(|n| *n != News::Behind).collect();
    if real.is_empty() || was_asked {
        return news;
    }
    table::changed(id, real.contains(&News::Moved));
    let they = words::they(&g);
    let last = g.line().words.last().cloned().unwrap_or_default();
    let said = if real.contains(&News::Over) {
        let (title, line) = words::ended(&g);
        match g.over.map(|o| o.how) {
            Some(How::Declined) => Some((format!("{they} can’t play now"), String::new())),
            _ => Some((title, format!("{they}: {line}"))),
        }
    } else if real.contains(&News::AsksDraw) {
        Some((format!("{they} offers a draw"), String::new()))
    } else if real.contains(&News::AsksBack) {
        Some((format!("{they} would like a move back"), String::new()))
    } else if real.contains(&News::Moved) {
        Some((format!("{they} played {last}"), "It’s your move.".into()))
    } else if real.contains(&News::Joined) {
        Some((format!("{they} sat down at the board"), if g.your_turn() { "It’s your move.".into() } else { String::new() }))
    } else {
        None
    };
    if let Some((title, body)) = said {
        tell(id, &title, &body);
    }
    if real.contains(&News::Refused) && table::shown().as_deref() == Some(id) {
        toast::say(&format!("{they} would rather play on."));
    }
    news
}

/// As many invitations as one person can have waiting here.
const ASKED_MAX: usize = 5;

/// Whether there's room for one more from them.
fn room_for(games: &[Game], g: &Game) -> bool {
    let theirs = |x: &&Game| {
        x.asked
            && x.over.is_none()
            && match (&x.foe, &g.foe) {
                (Foe::Code { peer: a, .. }, Foe::Code { peer: b, .. }) => a == b,
                (Foe::Chat { who: a, .. }, Foe::Chat { who: b, .. }) => a == b,
                _ => false,
            }
    };
    games.iter().filter(theirs).count() < ASKED_MAX
}

/// Somebody asks you to a game.
fn invited(g: Game) {
    if !keep::with(|k| room_for(&k.games, &g)) {
        return;
    }
    let (id, they) = (g.id.clone(), words::they(&g));
    keep::put(g);
    room::relist();
    tell(&id, &format!("{they} asks you to a game of chess"), "It’s waiting in Minigames.");
}

/// Says something about a game, unless you're looking at it.
fn tell(id: &str, title: &str, body: &str) {
    if room::watched() && table::shown().as_deref() == Some(id) {
        return;
    }
    if desk::in_front() {
        let id = id.to_string();
        toast::offer(title, "Open", move || nav::go(&format!("chess:{id}")));
    } else if ui().global::<GameSet>().get_notices() {
        #[cfg(not(phone))]
        desk::notice("applications-games", title, body);
        #[cfg(phone)]
        desk::notice_at(&format!("chess:{id}"), title, body);
    }
}

// ── at the table ─────────────────────────────────────────────────────────────

/// 0 it isn't known, 1 they're there, 2 they aren't.
pub fn here(g: &Game) -> i32 {
    match &g.foe {
        Foe::Code { peer, .. } if g.over.is_none() && !peer.is_empty() => {
            if code::is_here(peer) {
                1
            } else {
                2
            }
        }
        Foe::Lichess { game } if g.over.is_none() => lichess::here(game),
        _ => 0,
    }
}

pub fn note(g: &Game) -> String {
    match (&g.foe, here(g)) {
        (Foe::Code { .. }, 1) => "at the board".into(),
        (Foe::Code { .. }, 2) => "away. The game waits".into(),
        (Foe::Lichess { .. }, _) if g.over.is_none() && lichess::me().is_none() => "link Lichess again to go on".into(),
        (Foe::Lichess { game }, h) => {
            if h == 2 {
                "away".into()
            } else {
                lichess::pace(game)
            }
        }
        (Foe::Chat { .. }, _) if g.tie.lost => "hasn’t got your last move yet".into(),
        _ => String::new(),
    }
}

pub fn clocked(g: &Game) -> bool {
    matches!(&g.foe, Foe::Lichess { game } if lichess::clocked(game))
}

pub fn clock(g: &Game, white: bool) -> (String, bool) {
    match &g.foe {
        Foe::Lichess { game } => lichess::clock(game, white, g),
        _ => Default::default(),
    }
}

/// Something about it hasn't reached them yet.
pub fn unheard(id: &str) -> bool {
    keep::game(id).is_some_and(|g| matches!(g.foe, Foe::Code { ref peer, .. } if !peer.is_empty()) && g.tie.reached < g.tie.sent && fmt::now() - g.at < code::REMEMBERED)
}

/// For the scripts that try the room.
#[cfg(debug_assertions)]
pub fn drive(what: &str, rest: &str) -> bool {
    match what {
        "lichess" => lichess::drive(rest),
        "code" => code::drive(rest),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_can_pile_up_invitations() {
        let from = |n: usize, who: &str| {
            let mut g = Game::new(format!("{n:032x}"), Foe::Chat { talk: "!a".into(), who: who.into() }, "Anna".into(), true, 0);
            g.asked = true;
            g
        };
        let mut games: Vec<Game> = (0..ASKED_MAX - 1).map(|n| from(n, "@anna:tubcal.test")).collect();
        assert!(room_for(&games, &from(9, "@anna:tubcal.test")));
        games.push(from(9, "@anna:tubcal.test"));
        assert!(!room_for(&games, &from(10, "@anna:tubcal.test")));
        assert!(room_for(&games, &from(10, "@bob:tubcal.test")), "somebody else still can");
        // one you've sat down to doesn't count
        games[0].asked = false;
        assert!(room_for(&games, &from(10, "@anna:tubcal.test")));
    }
}

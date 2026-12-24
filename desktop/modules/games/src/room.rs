//! The room itself: its front page, chess's own page, the sidebar, the settings
//! and the keys.
//!
//! Routes: `games` (the front), `chess` (new games, the ones that go on and the
//! finished ones), `chess:<id>` (a table) and `chess-puzzles`.

use crate::chess::game::{Foe, Game, How};
use crate::chess::{engine, keep, men, puzzles, table, words};
use crate::{GameCard, GameSet, Invite, Lobby, Man, Pastime, friends, garden, ui};
use serde_json::{Value, json};
use slint::platform::Key;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use tubcal_core::keys::is;
use tubcal_core::store::ss;
use tubcal_core::{fmt, local, nav, toast};

/// How many finished games are listed at first, and how many more at a press.
const FINISHED: usize = 6;
const MORE: usize = 20;

thread_local! {
    static GOING: Rc<VecModel<GameCard>> = Rc::default();
    static DONE: Rc<VecModel<GameCard>> = Rc::default();
    static LISTED: Cell<usize> = const { Cell::new(FINISHED) };
    /// The small boards that are on a page, by game: how many moves, and the pieces.
    static BOARDS: RefCell<HashMap<String, (usize, ModelRc<Man>, String)>> = RefCell::default();
    static HERE: Cell<bool> = const { Cell::new(false) };
    static G: Cell<bool> = const { Cell::new(false) };
}

fn lobby() -> Lobby<'static> {
    ui().global::<Lobby>()
}

pub fn init() {
    table::init();
    friends::init();
    let l = lobby();
    l.set_going(GOING.with(|m| m.clone()).into());
    l.set_finished(DONE.with(|m| m.clone()).into());
    l.on_open(|id| nav::go(&format!("chess:{id}")));
    l.on_accept(|id| friends::accept(&id));
    l.on_decline(|id| friends::decline(&id));
    l.on_more_finished(|| {
        LISTED.with(|n| n.set(n.get() + MORE));
        relist();
    });
    l.on_pick_computer_level(|n| {
        keep::change(|k| k.level = n.clamp(1, i32::from(engine::LEVELS)) as u8);
        level();
    });
    l.on_pick_side(|s| {
        keep::change(|k| k.side = s.to_string());
        level();
    });
    l.on_begin(|| {
        let (level, side) = keep::with(|k| (k.level, k.side.clone()));
        table::begin(level, white(&side));
    });
    l.on_puzzles(|| nav::go("chess-puzzles"));
    l.on_with_friend(|way| friends::invite::open(&way));
    level();
    settings();
    relist();
}

pub fn start() {
    friends::start();
}

pub fn minute() {
    relist();
    friends::minute();
}

pub fn shutdown() {
    table::shutdown();
    friends::shutdown();
}

/// "white", "black" or either: then it's left to luck.
pub fn white(side: &str) -> bool {
    match side {
        "white" => true,
        "black" => false,
        _ => table::luck() < 0.5,
    }
}

fn level() {
    let l = lobby();
    keep::with(|k| {
        l.set_level(i32::from(k.level));
        l.set_level_name(ss(words::level(k.level)));
        l.set_side(ss(&k.side));
    });
}

// ── the pages ────────────────────────────────────────────────────────────────

pub fn show(route: &str, _again: bool) {
    HERE.with(|h| h.set(true));
    garden::show();
    match route.split_once(':') {
        Some(("chess", id)) => table::open(id),
        _ if route == "chess-puzzles" => {
            if table::shown().is_some() {
                table::leave();
            }
            table::puzzles();
        }
        _ => table::leave(),
    }
    relist();
}

pub fn left() {
    HERE.with(|h| h.set(false));
    table::leave();
    garden::hide();
    relist();
}

pub fn back() -> bool {
    if !ui().global::<Invite>().get_view().is_empty() {
        friends::invite::close();
        return true;
    }
    false
}

// ── the lists ────────────────────────────────────────────────────────────────

fn card(g: &Game) -> GameCard {
    let (men, last) = BOARDS.with(|b| {
        let mut b = b.borrow_mut();
        if let Some((n, men, last)) = b.get(&g.id)
            && *n == g.moves.len()
        {
            return (men.clone(), last.clone());
        }
        let line = g.line();
        let (men, last) = (men::still(line.now()), line.words.last().cloned().unwrap_or_default());
        b.insert(g.id.clone(), (g.moves.len(), men.clone(), last.clone()));
        (men, last)
    });
    let when = if g.over.is_some() {
        fmt::ago(g.at)
    } else if let Foe::Computer { level } = g.foe {
        format!("{} · {}", words::level(level), fmt::ago(g.at))
    } else if let (true, Foe::Lichess { .. }) = (g.asked, &g.foe) {
        // how long they'd give you matters before you sit down
        format!("{} · {}", words::way(g), friends::note(g))
    } else {
        format!("{} · {}", words::way(g), fmt::ago(g.at))
    };
    GameCard {
        id: ss(&g.id),
        name: ss(if g.over.is_none() && g.computer() { "The computer".into() } else { words::name(g) }),
        how: words::kind(g).into(),
        line: ss(words::line(g, (!last.is_empty()).then_some(last.as_str()))),
        when: ss(when),
        men,
        flipped: !g.white,
        yours: g.asked || (!g.computer() && g.your_turn()),
        asked: g.asked,
        ended: match g.over.map(|o| o.won) {
            None => 0,
            Some(Some(true)) => 1,
            Some(Some(false)) => 2,
            Some(None) => 3,
        },
    }
}

fn fill(m: &Rc<VecModel<GameCard>>, new: Vec<GameCard>) {
    while m.row_count() > new.len() {
        m.remove(m.row_count() - 1);
    }
    for (i, r) in new.into_iter().enumerate() {
        match m.row_data(i) {
            Some(x) if x == r => {}
            Some(_) => m.set_row_data(i, r),
            None => m.push(r),
        }
    }
}

/// The lists again: only what changed is drawn anew.
pub fn relist() {
    let l = lobby();
    let shown = table::shown();
    // an invitation that came to nothing is no game: it goes once you've read that
    let never: Vec<String> = keep::with(|k| k.games.iter().filter(|g| g.over.is_some_and(|o| o.how == How::Declined) && shown.as_deref() != Some(&g.id)).map(|g| g.id.clone()).collect());
    for id in never.iter().filter(|id| !friends::unheard(id)) {
        keep::drop_game(id);
    }
    let listed = LISTED.with(|n| n.get());
    let (going, done, more, solved) = keep::with(|k| {
        let (mut going, mut done): (Vec<&Game>, Vec<&Game>) = k.games.iter().filter(|g| !g.over.is_some_and(|o| o.how == How::Declined)).partition(|g| g.over.is_none());
        // who asks first, then where it's your move, then the latest
        let yours = |g: &Game| g.asked || (!g.computer() && g.your_turn());
        going.sort_by_key(|g| (!g.asked, !yours(g), std::cmp::Reverse(g.at)));
        done.sort_by_key(|g| std::cmp::Reverse(g.at));
        let more = done.len().saturating_sub(listed);
        done.truncate(listed);
        (going.into_iter().map(card).collect::<Vec<_>>(), done.into_iter().map(card).collect::<Vec<_>>(), more, k.solved.len())
    });
    BOARDS.with(|b| b.borrow_mut().retain(|id, _| going.iter().chain(&done).any(|c| c.id == id.as_str())));
    let waiting: Vec<&GameCard> = going.iter().filter(|c| c.yours).collect();
    l.set_waiting(waiting.len() as i32);
    l.set_headline(ss(match waiting.as_slice() {
        [] => "No game is waiting for you.".to_string(),
        [c] if c.asked => format!("{} asks you to a game.", c.name),
        [c] => format!("It’s your move in the game with {}.", c.name),
        v => format!("{} games wait for you.", v.len()),
    }));
    let count = going.len();
    let games = match count {
        0 => String::new(),
        1 => "One game going on".into(),
        n => format!("{n} games going on"),
    };
    let done_puzzles = match solved {
        0 => String::new(),
        n => fmt::plural_of(n, "puzzle solved", "puzzles solved"),
    };
    let line = [games.clone(), done_puzzles].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let art = l.get_chess_art();
    let pastimes = vec![Pastime {
        id: "chess".into(),
        name: "Chess".into(),
        words: "With a friend, against the computer, or a puzzle by yourself.".into(),
        route: "chess".into(),
        picture: art,
        line: ss(line),
    }];
    if l.get_pastimes().iter().ne(pastimes.iter().cloned()) {
        l.set_pastimes(ModelRc::new(VecModel::from(pastimes)));
    }
    l.set_finished_more(more as i32);
    l.set_puzzles_line(ss(match solved {
        0 => format!("{} of them, from easy to hard", fmt::grouped(puzzles::count() as i64)),
        n => format!("{} solved of {}", fmt::grouped(n as i64), fmt::grouped(puzzles::count() as i64)),
    }));
    l.set_side_now(ss(shown.unwrap_or_default()));
    GOING.with(|m| fill(m, going));
    DONE.with(|m| fill(m, done));
    let s = ui().global::<GameSet>();
    s.set_summary(ss(if count == 0 { "Chess".to_string() } else { games }));
    s.set_finished(keep::with(|k| k.games.iter().filter(|g| g.over.is_some()).count()) as i32);
    s.set_solved(solved as i32);
}

/// "2026.12.22", the way PGN writes a day.
pub fn pgn_date(at: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(at, 0).single().map(|d| d.format("%Y.%m.%d").to_string()).unwrap_or_else(|| "????.??.??".into())
}

/// Whether you're looking at the room, in a window that's in front.
pub fn watched() -> bool {
    HERE.with(|h| h.get()) && tubcal_core::desk::in_front()
}

// ── settings ─────────────────────────────────────────────────────────────────

fn settings() {
    let kept = local::get("games");
    let on = |k: &str| kept.get(k).and_then(Value::as_bool).unwrap_or(true);
    let s = ui().global::<GameSet>();
    s.set_coords(on("coords"));
    s.set_dots(on("dots"));
    s.set_sounds(on("sounds"));
    s.set_garden(on("garden"));
    s.set_notices(on("notices"));
    ui().global::<crate::Table>().set_coords(on("coords"));
    ui().global::<crate::Garden>().set_shown(on("garden"));
    s.on_put(|k, v| {
        let mut kept = local::get("games");
        if !kept.is_object() {
            kept = json!({});
        }
        kept[k.as_str()] = json!(v);
        local::set("games", kept);
        let s = ui().global::<GameSet>();
        match k.as_str() {
            "coords" => {
                s.set_coords(v);
                ui().global::<crate::Table>().set_coords(v);
            }
            "dots" => s.set_dots(v),
            "sounds" => {
                s.set_sounds(v);
                if v {
                    crate::sound::tap(0.35);
                }
            }
            "garden" => {
                s.set_garden(v);
                ui().global::<crate::Garden>().set_shown(v);
            }
            "notices" => s.set_notices(v),
            _ => {}
        }
    });
    s.on_save_name(|| {
        let s = ui().global::<GameSet>();
        let name = crate::chess::letter::plain(&s.get_new_name());
        keep::change(|k| k.name = name.clone());
        s.set_name(ss(&name));
        s.set_new_name(ss(&name));
    });
    s.on_clear_finished(|| {
        ui().global::<GameSet>().set_clearing(false);
        keep::drop_finished();
        relist();
        toast::say("The finished games are deleted.");
    });
    s.on_forget_puzzles(|| {
        keep::change(|k| k.solved.clear());
        relist();
    });
}

pub fn settings_shown() {
    let s = ui().global::<GameSet>();
    let name = keep::with(|k| k.name.clone());
    s.set_name(ss(&name));
    s.set_new_name(ss(&name));
    s.set_clearing(false);
    s.set_unlinking(false);
    relist();
}

// ── keys ─────────────────────────────────────────────────────────────────────

pub fn grab(text: &str, ctrl: bool) -> Option<bool> {
    if !ui().global::<Invite>().get_view().is_empty() {
        if is(text, Key::Escape) {
            friends::invite::close();
            return Some(true);
        }
        // the sheet's own fields have the rest
        return Some(false);
    }
    // Settings and the like have their keys while the room isn't on screen
    if !HERE.with(|h| h.get()) || ctrl {
        return None;
    }
    let g = G.with(|g| g.replace(false));
    if table::choosing() {
        table::choose(text);
        return Some(true);
    }
    let mut c = text.chars();
    let one = c.next().filter(|_| c.next().is_none());
    if table::typing() {
        if is(text, Key::Escape) || is(text, Key::Backspace) {
            table::untype();
            return Some(true);
        }
        // Shift and the like come as keys too: they say nothing
        if one.is_some_and(|c| c.is_ascii_graphic()) && !one.is_some_and(table::typed) {
            table::untype();
        }
        return Some(true);
    }
    // "g" may begin a move or a jump to another room: a number settles it
    if g && one.is_some_and(|c| ('1'..='8').contains(&c)) && table::typed('g') {
        one.map(table::typed);
        return Some(true);
    }
    None
}

pub fn key(text: &str) -> bool {
    let puzzle = ui().global::<crate::Table>().get_view() == "puzzle";
    let table_open = table::shown().is_some() || puzzle;
    if !table_open {
        return false;
    }
    match text {
        "g" => {
            G.with(|g| g.set(true));
            false
        }
        "z" if !puzzle => {
            table::take_back();
            true
        }
        "x" => {
            table::turn_round();
            true
        }
        "?" if puzzle => {
            table::hint();
            true
        }
        "n" if puzzle => {
            table::next_puzzle();
            true
        }
        t if is(t, Key::LeftArrow) => {
            table::step(-1);
            true
        }
        t if is(t, Key::RightArrow) => {
            table::step(1);
            true
        }
        t if is(t, Key::Home) => {
            table::to(0);
            true
        }
        t if is(t, Key::End) => {
            table::to(usize::MAX);
            true
        }
        t => {
            let mut c = t.chars();
            c.next().filter(|_| c.next().is_none()).is_some_and(table::typed)
        }
    }
}

/// For the scripts that try the room: `games level 3`, `games play e2e4` …
#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
    match what {
        "begin" => {
            let (l, s) = rest.split_once(' ').unwrap_or((rest, "white"));
            table::begin(l.parse().unwrap_or(1), white(s));
        }
        "play" => rest.chars().for_each(|c| {
            table::typed(c);
        }),
        "puzzle" => {
            if let Some(p) = puzzles::by_id(rest) {
                table::set_puzzle(p);
            }
        }
        // a game as it might be kept: `keep <file with one game as JSON>`
        "keep" => {
            if let Some(g) = std::fs::read(rest).ok().and_then(|b| serde_json::from_slice::<Game>(&b).ok()) {
                keep::put(g);
                relist();
            }
        }
        "last" => {
            if let Some(id) = keep::with(|k| k.games.iter().max_by_key(|g| (g.at, g.began)).map(|g| g.id.clone())) {
                nav::go(&format!("chess:{id}"));
            }
        }
        "invite" => friends::invite::open(rest),
        "type" => ui().global::<Invite>().set_typed(rest.into()),
        "name" => ui().global::<Invite>().set_name(rest.into()),
        "side" => ui().global::<Invite>().set_side(rest.into()),
        "pace" => ui().global::<Invite>().set_pace(rest.into()),
        "choose" => {
            let i = ui().global::<Invite>();
            if let Some(f) = i.get_friends().iter().find(|f| f.name == rest || rest.is_empty()) {
                i.set_chosen(f.id);
            }
        }
        "press" => {
            let (i, t) = (ui().global::<Invite>(), ui().global::<crate::Table>());
            match rest {
                "code" => i.invoke_make_code(),
                "join" => i.invoke_use_code(),
                "send" => i.invoke_send(),
                "fix" => i.invoke_fix(),
                "yes" => t.invoke_answer(true),
                "no" => t.invoke_answer(false),
                "draw" => t.invoke_draw(),
                "back" => t.invoke_take_back(),
                "resign" => t.invoke_resign(),
                "again" => t.invoke_again(),
                "look" => t.invoke_look(),
                "hint" => t.invoke_hint(),
                "show" => t.invoke_show_me(),
                _ => {}
            }
        }
        "say" => {
            let t = ui().global::<crate::Table>();
            println!("games: {} | {} | {} | {} | asks {} | here {} | {}", t.get_view(), t.get_kicker(), t.get_title(), t.get_line(), t.get_asks(), t.get_top().here, keep::with(|k| k.games.len()));
        }
        "sand" => garden::redraw(),
        w => {
            if !friends::drive(w, rest) {
                eprintln!("games: {arg}?");
            }
        }
    }
}

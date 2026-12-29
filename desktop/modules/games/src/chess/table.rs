//! The table you sit at: a game with somebody, a finished one you look back at,
//! or a puzzle. What's kept is in `keep`; this is what's on the screen and what
//! your hands do.

use super::game::{Ask, Foe, Game, How, Over};
use super::puzzles::{self, Puzzle};
use super::rules::{self, Line};
use super::verdict::{self, Verdict};
use super::{engine, keep, look, men, scribble, words};
use crate::{Arrow, GameSet, Garden, Man, Mark, Perch, Remark, Said, Seat, Table, Theme, friends, garden, room, sound, ui};
use shakmaty::{Chess, Color, Move, Position, Role, Square};
use slint::{ComponentHandle, Model, ModelRc, Timer, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tubcal_core::store::ss;
use tubcal_core::{actions, fmt, nav};

/// How long a piece glides. The board's own `glide` is the same.
const GLIDE: Duration = Duration::from_millis(340);
/// The computer never answers faster than this: a moment to look at the board.
const PAUSE: Duration = Duration::from_millis(750);

enum What {
    Game(String),
    Puzzle(Quiz),
}

struct Quiz {
    p: Puzzle,
    /// 0 yours to find, 1 not that one, 2 found
    state: i32,
    /// How many hints you've had.
    hints: u8,
    /// It was played for you.
    shown: bool,
}

struct Sit {
    what: What,
    line: Line,
    white: bool,
    ply: usize,
    flipped: bool,
    picked: Option<Square>,
    /// It was in your hand already when you pressed: letting go puts it down.
    again: bool,
    choosing: Option<(Square, Square)>,
    hint: Vec<Square>,
    typed: String,
    pen: Pen,
    /// What's said about the move shown was put away.
    hushed: bool,
}

/// What you drew on the board with the right button.
#[derive(Default)]
struct Pen {
    arrows: Vec<(Square, Square)>,
    spots: Vec<Square>,
    /// The button is down: from where, to where so far.
    drag: Option<(Square, Option<Square>)>,
    /// The position it was drawn on.
    ply: usize,
}

impl Sit {
    fn new(what: What, line: Line, white: bool) -> Sit {
        Sit { what, ply: line.moves.len(), line, white, flipped: !white, picked: None, again: false, choosing: None, hint: vec![], typed: String::new(), pen: Pen::default(), hushed: false }
    }
    fn id(&self) -> Option<&str> {
        match &self.what {
            What::Game(id) => Some(id),
            What::Puzzle(_) => None,
        }
    }
    fn now(&self) -> bool {
        self.ply == self.line.moves.len()
    }
}

thread_local! {
    static SIT: RefCell<Option<Sit>> = const { RefCell::new(None) };
    static MEN: Rc<VecModel<Man>> = Rc::default();
    static SAID: Rc<VecModel<Said>> = Rc::default();
    static ARROWS: Rc<VecModel<Arrow>> = Rc::default();
    static THINKING: RefCell<HashMap<String, Arc<AtomicBool>>> = RefCell::default();
    static LOOKING: RefCell<Option<(String, Arc<AtomicBool>, f32)>> = const { RefCell::new(None) };
    static TICK: Timer = Timer::default();
    /// The finished game's moves, judged, and which game and what was kept of it then.
    static JUDGED: RefCell<Option<(String, usize, Rc<Vec<Verdict>>)>> = const { RefCell::new(None) };
    /// The remark on the screen: its game, its move, and whether the piece has landed.
    static REMARK: RefCell<Option<(String, usize, bool)>> = const { RefCell::new(None) };
    /// What a remark is about, and what it had better not stand on.
    static ROUND: RefCell<Option<(Square, Vec<(Square, f32)>, bool)>> = const { RefCell::new(None) };
}

fn table() -> Table<'static> {
    ui().global::<Table>()
}

fn sit<T>(f: impl FnOnce(&mut Sit) -> T) -> Option<T> {
    SIT.with(|s| s.borrow_mut().as_mut().map(f))
}

pub fn luck() -> f32 {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    u32::from_le_bytes(b) as f32 / u32::MAX as f32
}

pub fn init() {
    let t = table();
    t.set_men(MEN.with(|m| m.clone()).into());
    t.set_said(SAID.with(|m| m.clone()).into());
    t.set_arrows(ARROWS.with(|m| m.clone()).into());
    t.on_press(press);
    t.on_let_go(let_go);
    t.on_promote(promote);
    t.on_to(|n| to(n.max(0) as usize));
    t.on_turn_round(turn_round);
    t.on_take_back(take_back);
    t.on_draw(offer_draw);
    t.on_resign(resign);
    t.on_answer(answer);
    t.on_again(again);
    t.on_copy_game(copy_game);
    t.on_forget(forget);
    t.on_look(look_back);
    t.on_scribble(scribble);
    t.on_hush(hush_remark);
    t.on_perch(perch);
    t.on_hint(hint);
    t.on_next(next_puzzle);
    t.on_show_me(show_me);
    t.on_pick_level(|l| {
        keep::change(|k| k.puzzles = l.to_string());
        next_puzzle();
    });
    t.on_copy_code(|| {
        actions::copy(&table().get_code());
        table().set_copied(true);
        Timer::single_shot(Duration::from_secs(3), || table().set_copied(false));
    });
}

// ── sitting down ─────────────────────────────────────────────────────────────

/// The game on the screen, if one is.
pub fn shown() -> Option<String> {
    SIT.with(|s| s.borrow().as_ref().and_then(|s| s.id().map(str::to_string)))
}

pub fn open(id: &str) {
    let Some(g) = keep::game(id) else {
        nav::replace("chess");
        return;
    };
    if shown().as_deref() != Some(id) {
        let mut s = Sit::new(What::Game(id.into()), g.line(), g.white);
        // moves that came while you were away are played out in front of you
        let seen = g.seen.min(s.line.moves.len());
        let late = g.over.is_none() && s.line.moves.len() - seen == 1;
        if late {
            s.ply = seen;
        }
        sat(s);
        if late {
            let id = id.to_string();
            Timer::single_shot(Duration::from_millis(650), move || {
                if shown().as_deref() == Some(&id) {
                    to(usize::MAX);
                }
            });
        }
    }
    if g.seen != g.moves.len() {
        keep::edit(id, |g| g.seen = g.moves.len());
    }
    draw();
    room::relist();
    think(id);
    friends::opened(id);
}

fn sat(s: Sit) {
    // another board: its pieces stand there at once
    MEN.with(|m| m.set_vec(Vec::new()));
    SIT.with(|x| *x.borrow_mut() = Some(s));
    let t = table();
    t.set_resigning(false);
    t.set_forgetting(false);
    t.set_copied(false);
    t.set_holds(-1);
}

pub fn leave() {
    SIT.with(|s| s.borrow_mut().take());
    stop_looking();
    no_remark();
    JUDGED.with(|j| j.borrow_mut().take());
    TICK.with(|t| t.stop());
    let t = table();
    t.set_view("".into());
    t.set_holds(-1);
    t.set_picking(0);
}

/// Something happened in a game: from the computer, a friend, or a server.
/// `moved`: a piece of theirs was put down.
pub fn changed(id: &str, moved: bool) {
    if shown().as_deref() != Some(id) {
        room::relist();
        return;
    }
    let Some(g) = keep::game(id) else {
        nav::go("chess");
        return;
    };
    let landed = sit(|s| {
        let at_end = s.now();
        let taken = s.line.clone();
        s.line = g.line();
        // you may be looking at an earlier move: you stay there
        s.ply = if at_end { s.line.moves.len() } else { s.ply.min(s.line.moves.len()) };
        s.picked = None;
        s.choosing = None;
        s.hint.clear();
        s.typed.clear();
        s.line.moves.last().filter(|_| moved && at_end).map(|m| (rules::lands(*m), m.is_capture(), taken.moves.len() != s.line.moves.len()))
    })
    .flatten();
    table().set_holds(-1);
    keep::edit(id, |g| g.seen = g.moves.len());
    draw();
    room::relist();
    if let Some((sq, taken, true)) = landed {
        land(sq, taken, true);
    }
}

/// A piece meets the board: the tap, and the wave in the sand.
fn land(sq: Square, taken: bool, glides: bool) {
    let after = if glides && !ui().global::<Theme>().get_still() { GLIDE } else { Duration::ZERO };
    Timer::single_shot(after, move || {
        if SIT.with(|s| s.borrow().is_none()) {
            return;
        }
        if ui().global::<GameSet>().get_sounds() {
            sound::tap(if taken { 1.0 } else { 0.35 });
        }
        let g = ui().global::<Garden>();
        let edge = if table().get_coords() { 24.0 } else { 13.0 };
        let cell = (g.get_board_w() - 2.0 * edge) / 8.0;
        if cell > 1.0 {
            let (mut x, mut y) = (sq.file() as i32 as f32, 7.0 - sq.rank() as i32 as f32);
            if table().get_flipped() {
                (x, y) = (7.0 - x, 7.0 - y);
            }
            garden::wave(g.get_board_x() + edge + (x + 0.5) * cell, g.get_board_y() + edge + (y + 0.5) * cell, if taken { 1.0 } else { 0.72 });
        }
    });
}

// ── your hands ───────────────────────────────────────────────────────────────

fn live(s: &Sit, g: Option<&Game>) -> bool {
    s.now()
        && s.choosing.is_none()
        && match &s.what {
            What::Game(_) => g.is_some_and(|g| g.your_turn() && !g.asked),
            What::Puzzle(q) => q.state != 2 && !q.shown && s.line.moves.len() % 2 == 1,
        }
}

fn game_of(s: &Sit) -> Option<Game> {
    s.id().and_then(keep::game)
}

fn can_go(p: &Chess, from: Square) -> Vec<Move> {
    p.legal_moves().into_iter().filter(|m| m.from() == Some(from)).collect()
}

fn press(file: i32, rank: i32) {
    let Some(sq) = men::square(file, rank) else { return };
    let made = sit(|s| {
        s.pen = Pen { ply: s.ply, ..Pen::default() };
        s.hushed = true;
        if !live(s, game_of(s).as_ref()) {
            return None;
        }
        s.typed.clear();
        let p = s.line.now().clone();
        if let Some(from) = s.picked
            && let Some(m) = pick_move(s, &p, from, sq)
        {
            return m;
        }
        let own = p.board().piece_at(sq).is_some_and(|x| x.color == p.turn());
        s.again = own && s.picked == Some(sq);
        s.picked = own.then_some(sq);
        if own {
            let at = MEN.with(|m| m.iter().position(|r| !r.gone && r.file == file && r.rank == rank));
            table().set_holds(at.map(|i| i as i32).unwrap_or(-1));
        }
        None
    })
    .flatten();
    match made {
        Some(m) => play(m, true),
        None => draw(),
    }
}

/// The right button: 0 it went down on a square, 1 it's held over another, 2 it
/// was let go there, 3 off the board. On one square that marks it, from one to
/// another it draws an arrow; the same again takes it off.
fn scribble(what: i32, file: i32, rank: i32) {
    let at = men::square(file, rank);
    let new = sit(|s| {
        let p = &mut s.pen;
        match (what, p.drag) {
            (0, _) if table().get_holds() < 0 => p.drag = at.map(|a| (a, None)),
            (1, Some((from, was))) => {
                let to = at.filter(|to| *to != from);
                if to == was {
                    return false;
                }
                p.drag = Some((from, to));
            }
            (2, Some((from, _))) => {
                p.drag = None;
                fn turn<T: PartialEq>(all: &mut Vec<T>, x: T) {
                    match all.iter().position(|y| *y == x) {
                        Some(i) => drop(all.remove(i)),
                        None => all.push(x),
                    }
                }
                match at {
                    Some(to) if to == from => turn(&mut p.spots, from),
                    Some(to) => turn(&mut p.arrows, (from, to)),
                    None => {}
                }
            }
            (3, Some(_)) => p.drag = None,
            _ => return false,
        }
        true
    });
    if new == Some(true) {
        draw();
    }
}

/// The move from one square to another. `Some(None)`: a pawn arrives, and it's
/// for you to say what it becomes.
fn pick_move(s: &mut Sit, p: &Chess, from: Square, to: Square) -> Option<Option<Move>> {
    let ms: Vec<Move> = can_go(p, from).into_iter().filter(|m| rules::lands(*m) == to || (m.is_castle() && m.to() == to)).collect();
    match ms.len() {
        0 => None,
        1 => Some(Some(ms[0])),
        _ => {
            s.choosing = Some((from, to));
            Some(None)
        }
    }
}

fn let_go(file: i32, rank: i32) {
    if table().get_holds() < 0 {
        return;
    }
    let made = sit(|s| {
        let from = s.picked?;
        let to = men::square(file, rank);
        if to == Some(from) {
            if s.again {
                s.picked = None;
            }
            return None;
        }
        let p = s.line.now().clone();
        match to.and_then(|to| pick_move(s, &p, from, to)) {
            Some(m) => m,
            None => {
                s.picked = None;
                None
            }
        }
    })
    .flatten();
    match made {
        Some(m) => play(m, false),
        None => draw(),
    }
    // after the piece has its new square, so it glides there from your hand
    table().set_holds(-1);
}

fn promote(n: i32) {
    let made = sit(|s| {
        let (from, to) = s.choosing.take()?;
        s.picked = None;
        let role = men::role(n)?;
        can_go(s.line.now(), from).into_iter().find(|m| m.to() == to && m.promotion() == Some(role))
    })
    .flatten();
    match made {
        Some(m) => play(m, true),
        None => draw(),
    }
}

/// Your move.
fn play(m: Move, glides: bool) {
    let uci = rules::uci(m);
    enum Next {
        Game(String),
        Right,
        Wrong,
    }
    let Some(next) = sit(|s| {
        s.picked = None;
        s.choosing = None;
        s.hint.clear();
        s.typed.clear();
        match &mut s.what {
            What::Game(id) => Next::Game(id.clone()),
            What::Puzzle(q) => {
                let ok = puzzles::right(&q.p, &s.line, &uci);
                q.state = i32::from(!ok);
                if !ok {
                    return Next::Wrong;
                }
                s.line.push(&uci);
                s.ply = s.line.moves.len();
                if s.line.moves.len() >= q.p.moves.len() || s.line.end().is_some() {
                    q.state = 2;
                }
                Next::Right
            }
        }
    }) else {
        return;
    };
    match next {
        Next::Game(id) => {
            let line = sit(|s| {
                s.line.make(m);
                s.ply = s.line.moves.len();
                s.line.clone()
            });
            let Some(line) = line else { return };
            keep::edit(&id, |g| {
                g.moves.push(uci.clone());
                g.seen = g.moves.len();
                // moving on puts every question away
                g.tie.mine = Ask::Nothing;
                g.tie.theirs = Ask::Nothing;
                g.at = fmt::now();
                g.settle(&line);
            });
            draw();
            room::relist();
            land(rules::lands(m), m.is_capture(), glides);
            think(&id);
            friends::moved(&id, &uci);
        }
        Next::Right => {
            draw();
            land(rules::lands(m), m.is_capture(), glides);
            if puzzle_state() == 2 {
                solved();
            } else {
                reply();
            }
        }
        Next::Wrong => {
            // it goes there, stands a moment, and comes back
            sit(|s| {
                let mut p = s.line.now().clone();
                p.play_unchecked(m);
                MEN.with(|x| men::arrange(x, &p));
            });
            land(rules::lands(m), m.is_capture(), glides);
            table().set_live(false);
            table().set_marks(ModelRc::default());
            table().set_puzzle_state(1);
            title_of_puzzle();
            let id = puzzle_id();
            Timer::single_shot(Duration::from_millis(700), move || {
                if puzzle_id() == id {
                    draw();
                }
            });
        }
    }
}

// ── the computer's turn ──────────────────────────────────────────────────────

fn hush(id: &str) {
    if let Some(s) = THINKING.with(|t| t.borrow_mut().remove(id)) {
        s.store(true, Ordering::Relaxed);
    }
}

/// Lets the computer think, if it's its turn. It goes on when you leave the
/// table: the answer is there when you're back.
pub fn think(id: &str) {
    let Some(g) = keep::game(id) else { return };
    let Foe::Computer { level } = g.foe else { return };
    if g.over.is_some() || g.your_turn() || THINKING.with(|t| t.borrow().contains_key(id)) {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    THINKING.with(|t| t.borrow_mut().insert(id.into(), stop.clone()));
    let (id, line, plies) = (id.to_string(), g.line(), g.moves.len());
    std::thread::spawn(move || {
        let began = Instant::now();
        let m = engine::answer(&line, level, &stop, luck);
        let wait = (PAUSE + Duration::from_millis((luck() * 550.0) as u64)).saturating_sub(began.elapsed());
        std::thread::sleep(wait);
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || {
            // it may have been called off while this was on its way
            if stop.load(Ordering::Relaxed) {
                return;
            }
            hush(&id);
            let Some(m) = m else { return };
            let made = keep::edit(&id, |g| {
                if g.over.is_some() || g.moves.len() != plies {
                    return false;
                }
                let mut line = line;
                line.make(m);
                g.moves.push(rules::uci(m));
                g.at = fmt::now();
                g.settle(&line);
                true
            });
            if made == Some(true) {
                changed(&id, true);
            }
        });
    });
}

pub fn shutdown() {
    THINKING.with(|t| {
        for (_, s) in t.borrow_mut().drain() {
            s.store(true, Ordering::Relaxed);
        }
    });
    stop_looking();
}

// ── the slip's buttons ───────────────────────────────────────────────────────

pub fn to(ply: usize) {
    let moved = sit(|s| {
        let ply = ply.min(s.line.moves.len());
        // chosen again: what there is to say about it is said again
        s.hushed = false;
        if ply == s.ply {
            return None;
        }
        let one_on = ply == s.ply + 1;
        s.ply = ply;
        s.picked = None;
        s.choosing = None;
        s.typed.clear();
        s.line.moves.get(ply.wrapping_sub(1)).filter(|_| one_on).map(|m| (rules::lands(*m), m.is_capture()))
    });
    if moved.is_none() {
        return;
    }
    table().set_holds(-1);
    draw();
    if let Some(Some((sq, taken))) = moved {
        land(sq, taken, true);
    }
}

pub fn step(by: i64) {
    if let Some(p) = sit(|s| s.ply as i64 + by) {
        to(p.max(0) as usize);
    }
}

pub fn turn_round() {
    sit(|s| s.flipped = !s.flipped);
    draw();
}

/// Whether there's a move of yours to take back, and to where.
fn back_to(g: &Game) -> Option<usize> {
    let n = g.moves.len();
    let to = if g.your_turn() { n.checked_sub(2)? } else { n.checked_sub(1)? };
    (g.over.is_none() && !g.waiting()).then_some(to)
}

pub fn take_back() {
    let Some(g) = shown().and_then(|id| keep::game(&id)) else { return };
    let Some(to) = back_to(&g) else { return };
    if g.computer() {
        hush(&g.id);
        keep::edit(&g.id, |g| {
            g.moves.truncate(to);
            g.seen = to;
        });
        changed(&g.id, false);
    } else if g.tie.mine == Ask::Nothing {
        keep::edit(&g.id, |g| g.tie.mine = Ask::Back(to));
        friends::asked(&g.id);
        draw();
    }
}

fn offer_draw() {
    let Some(g) = shown().and_then(|id| keep::game(&id)) else { return };
    if g.over.is_none() && !g.computer() && g.tie.mine == Ask::Nothing {
        keep::edit(&g.id, |g| g.tie.mine = Ask::Draw(g.moves.len()));
        friends::asked(&g.id);
        draw();
    }
}

fn resign() {
    table().set_resigning(false);
    let Some(g) = shown().and_then(|id| keep::game(&id)) else { return };
    if g.over.is_some() {
        return;
    }
    hush(&g.id);
    if g.waiting() {
        friends::withdraw(&g);
        keep::drop_game(&g.id);
        nav::go("chess");
        room::relist();
        return;
    }
    if g.moves.len() < 2 && g.computer() {
        // nothing happened yet: there's nothing to keep
        keep::drop_game(&g.id);
        nav::go("chess");
        room::relist();
        return;
    }
    if let Foe::Lichess { .. } = g.foe {
        // the server says how it ended
        friends::gave_up(&g.id);
        return;
    }
    keep::edit(&g.id, |g| {
        g.over = Some(Over { how: How::Resigned, won: Some(false) });
        g.tie.mine = Ask::Nothing;
        g.tie.theirs = Ask::Nothing;
        g.at = fmt::now();
    });
    friends::gave_up(&g.id);
    changed(&g.id, false);
}

/// Yes or no to what they ask.
fn answer(yes: bool) {
    let Some(g) = shown().and_then(|id| keep::game(&id)) else { return };
    if g.asked {
        if yes {
            friends::accept(&g.id);
        } else {
            friends::decline(&g.id);
            nav::go("chess");
        }
        return;
    }
    friends::answer(&g.id, yes);
}

fn again() {
    let Some(g) = shown().and_then(|id| keep::game(&id)) else { return };
    match g.foe {
        // the colours change hands
        Foe::Computer { level } => begin(level, !g.white),
        _ => friends::again(&g),
    }
}

/// A new game with the computer.
pub fn begin(level: u8, white: bool) {
    let g = Game::new(super::game::new_id(), Foe::Computer { level }, String::new(), white, fmt::now());
    let id = g.id.clone();
    keep::put(g);
    if shown().is_some() {
        nav::replace(&format!("chess:{id}"));
    } else {
        nav::go(&format!("chess:{id}"));
    }
}

fn copy_game() {
    let Some(g) = shown().and_then(|id| keep::game(&id)) else { return };
    let you = "You".to_string();
    let they = match &g.foe {
        Foe::Computer { level } => format!("Tubcal, level {level}"),
        _ => words::they(&g),
    };
    let (white, black) = if g.white { (you, they) } else { (they, you) };
    let tags = [("Event", "A game in Tubcal".to_string()), ("Site", "?".into()), ("Date", room::pgn_date(g.began)), ("Round", "-".into()), ("White", white), ("Black", black), ("Result", g.result().into())];
    actions::copy(&g.line().pgn(&tags, g.result()));
    // Android says that something was copied by itself
    #[cfg(not(phone))]
    tubcal_core::toast::say("Copied. Any chess program can read it.");
}

fn forget() {
    table().set_forgetting(false);
    if let Some(id) = shown() {
        keep::drop_game(&id);
        nav::go("chess");
        room::relist();
    }
}

// ── looking back ─────────────────────────────────────────────────────────────

fn stop_looking() {
    if let Some((_, stop, _)) = LOOKING.with(|l| l.borrow_mut().take()) {
        stop.store(true, Ordering::Relaxed);
    }
}

fn look_back() {
    let Some(g) = shown().and_then(|id| keep::game(&id)) else { return };
    if g.over.is_none() || g.moves.is_empty() || LOOKING.with(|l| l.borrow().as_ref().is_some_and(|l| l.0 == g.id)) {
        return;
    }
    stop_looking();
    let stop = Arc::new(AtomicBool::new(false));
    LOOKING.with(|l| *l.borrow_mut() = Some((g.id.clone(), stop.clone(), 0.0)));
    draw();
    let id = g.id.clone();
    look::go(
        g.line(),
        stop,
        |f| {
            let _ = slint::invoke_from_event_loop(move || {
                LOOKING.with(|l| {
                    if let Some(l) = l.borrow_mut().as_mut() {
                        l.2 = l.2.max(f);
                        table().set_looking(l.2);
                    }
                });
            });
        },
        move |found| {
            let _ = slint::invoke_from_event_loop(move || {
                let Some(found) = found else { return };
                LOOKING.with(|l| l.borrow_mut().take());
                keep::edit(&id, |g| {
                    g.worth = found.worth;
                    g.better = found.better;
                    g.next = found.next;
                });
                sit(|s| s.hushed = false);
                if shown().as_deref() == Some(&id) {
                    draw();
                }
            });
        },
    );
}

// ── puzzles ──────────────────────────────────────────────────────────────────

fn puzzle_id() -> &'static str {
    SIT.with(|s| match s.borrow().as_ref().map(|s| &s.what) {
        Some(What::Puzzle(q)) => q.p.id,
        _ => "",
    })
}

fn puzzle_state() -> i32 {
    SIT.with(|s| match s.borrow().as_ref().map(|s| &s.what) {
        Some(What::Puzzle(q)) => q.state,
        _ => 0,
    })
}

/// The puzzles' page: one is always on the table.
pub fn puzzles() {
    if puzzle_id().is_empty() {
        next_puzzle();
    }
}

pub fn next_puzzle() {
    let now = puzzle_id();
    if let Some(p) = keep::with(|k| puzzles::next(&k.puzzles, &k.solved, now, luck())) {
        set_puzzle(p);
    }
}

pub fn set_puzzle(p: Puzzle) {
    let Some(start) = rules::from_fen(&p.fen) else { return };
    let white = start.turn() == Color::Black;
    let id = p.id;
    sat(Sit::new(What::Puzzle(Quiz { p, state: 0, hints: 0, shown: false }), Line::new(start), white));
    draw();
    // the move that brought it about
    Timer::single_shot(Duration::from_millis(900), move || {
        if puzzle_id() == id {
            theirs();
        }
    });
}

/// The next move of the puzzle itself.
fn theirs() {
    let m = sit(|s| {
        let What::Puzzle(q) = &s.what else { return None };
        let mv = *q.p.moves.get(s.line.moves.len())?;
        s.line.push(mv).then_some(())?;
        s.ply = s.line.moves.len();
        s.picked = None;
        s.hint.clear();
        s.line.moves.last().copied()
    })
    .flatten();
    draw();
    if let Some(m) = m {
        land(rules::lands(m), m.is_capture(), true);
    }
}

fn reply() {
    let id = puzzle_id();
    Timer::single_shot(Duration::from_millis(750), move || {
        if puzzle_id() == id {
            theirs();
        }
    });
}

fn solved() {
    let id = puzzle_id();
    let shown = sit(|s| matches!(&s.what, What::Puzzle(q) if q.shown)).unwrap_or(true);
    if !shown {
        keep::change(|k| {
            if !k.solved.iter().any(|s| s == id) {
                k.solved.push(id.into());
            }
        });
        room::relist();
    }
    draw();
}

/// First what to look for, then which piece, then where to.
pub fn hint() {
    sit(|s| {
        let turn = s.line.moves.len();
        let What::Puzzle(q) = &mut s.what else { return };
        if q.state == 2 || turn % 2 == 0 {
            return;
        }
        q.hints = (q.hints + 1).min(3);
        q.state = 0;
        if let Some(m) = q.p.moves.get(turn).and_then(|m| rules::read(s.line.now(), m)) {
            s.hint = match q.hints {
                1 => vec![],
                2 => m.from().into_iter().collect(),
                _ => m.from().into_iter().chain([rules::lands(m)]).collect(),
            };
        }
    });
    draw();
}

fn show_me() {
    let on = sit(|s| match &mut s.what {
        What::Puzzle(q) if q.state != 2 && s.line.moves.len() % 2 == 1 => {
            q.shown = true;
            q.state = 0;
            true
        }
        _ => false,
    });
    if on == Some(true) {
        play_on(puzzle_id());
    }
}

fn play_on(id: &'static str) {
    if puzzle_id() != id {
        return;
    }
    theirs();
    let done = sit(|s| match &mut s.what {
        What::Puzzle(q) if s.line.moves.len() >= q.p.moves.len() => {
            q.state = 2;
            true
        }
        _ => false,
    });
    if done == Some(true) {
        draw();
    } else {
        Timer::single_shot(Duration::from_millis(1100), move || play_on(id));
    }
}

fn title_of_puzzle() {
    let t = table();
    let done = SIT.with(|s| {
        let s = s.borrow();
        let Some(Sit { what: What::Puzzle(q), line, white, .. }) = s.as_ref() else { return None };
        let side = if *white { "White" } else { "Black" };
        Some(match (t.get_puzzle_state(), q.shown) {
            (2, true) => ("This was the way".to_string(), "It comes back another day.".to_string()),
            (2, false) => ("That’s it".into(), format!("{} {}", line.words.last().map(String::as_str).unwrap_or(""), "was the move.")),
            (1, _) => ("Not that one".into(), "There’s something better. Take your time.".into()),
            _ if line.moves.len() < 2 => (format!("Your move, as {side}"), "Find the strongest one.".into()),
            _ => ("Yes. And now?".into(), "There’s one more to find.".into()),
        })
    });
    if let Some((title, line)) = done {
        t.set_title(ss(title));
        t.set_line(ss(line));
    }
}

// ── keys ─────────────────────────────────────────────────────────────────────

/// Whether a move is being typed: then the keys are the board's.
pub fn typing() -> bool {
    sit(|s| !s.typed.is_empty()).unwrap_or(false)
}

pub fn choosing() -> bool {
    sit(|s| s.choosing.is_some()).unwrap_or(false)
}

pub fn untype() {
    sit(|s| {
        s.typed.clear();
        s.picked = None;
    });
    draw();
}

/// A letter or a number of a move: "e", "2", "e", "4". True: it was one.
pub fn typed(c: char) -> bool {
    enum Did {
        No,
        More,
        Made(Option<Move>),
    }
    let did = sit(|s| {
        if !live(s, game_of(s).as_ref()) {
            return Did::No;
        }
        let good = if s.typed.len() % 2 == 0 { ('a'..='h').contains(&c) } else { ('1'..='8').contains(&c) };
        if !good {
            return Did::No;
        }
        s.typed.push(c);
        let sq = |t: &str| t.parse::<Square>().ok();
        let p = s.line.now().clone();
        match s.typed.len() {
            2 => {
                let from = sq(&s.typed).filter(|f| !can_go(&p, *f).is_empty());
                s.picked = from;
                if from.is_none() {
                    s.typed.clear();
                }
                Did::More
            }
            4 => {
                let (from, to) = (sq(&s.typed[..2]), sq(&s.typed[2..]));
                s.typed.clear();
                match from.zip(to).and_then(|(a, b)| pick_move(s, &p, a, b)) {
                    Some(m) => Did::Made(m),
                    None => {
                        s.picked = None;
                        Did::More
                    }
                }
            }
            _ => Did::More,
        }
    });
    match did {
        None | Some(Did::No) => false,
        Some(Did::Made(Some(m))) => {
            play(m, true);
            true
        }
        Some(_) => {
            draw();
            true
        }
    }
}

/// q, r, b or n, while a pawn waits for it.
pub fn choose(text: &str) {
    match text {
        "q" => promote(5),
        "r" => promote(4),
        "b" => promote(3),
        "n" => promote(2),
        t if tubcal_core::keys::is(t, slint::platform::Key::Escape) => promote(0),
        _ => {}
    }
}

// ── drawing it ───────────────────────────────────────────────────────────────

fn mark(kind: i32, s: Square) -> Mark {
    Mark { kind, file: s.file() as i32, rank: s.rank() as i32 }
}

fn marks(s: &Sit, live: bool) -> Vec<Mark> {
    let mut out = vec![];
    if let Some(m) = s.ply.checked_sub(1).and_then(|i| s.line.moves.get(i)) {
        out.extend(m.from().map(|f| mark(1, f)));
        out.push(mark(1, rules::lands(*m)));
    }
    out.extend(s.pen.spots.iter().map(|q| mark(7, *q)));
    let p = &s.line.at[s.ply];
    if p.is_check()
        && let Some(k) = p.board().king_of(p.turn())
    {
        out.push(mark(5, k));
    }
    out.extend(s.hint.iter().map(|q| mark(6, *q)));
    if let Some(from) = s.picked.filter(|_| live) {
        out.push(mark(2, from));
        if ui().global::<GameSet>().get_dots() {
            let mut seen = vec![];
            for m in can_go(p, from) {
                let to = rules::lands(m);
                if !seen.contains(&to) {
                    seen.push(to);
                    out.push(mark(if m.is_capture() { 4 } else { 3 }, to));
                }
            }
        }
    }
    out
}

/// The position for a screen reader.
fn spoken(p: &Chess) -> String {
    let side = |c: Color| {
        let mut v: Vec<(Role, Square)> = p.board().iter().filter(|(_, x)| x.color == c).map(|(s, x)| (x.role, s)).collect();
        v.sort_by_key(|(r, s)| (std::cmp::Reverse(*r as u8), *s as u8));
        let name = |r: Role| match r {
            Role::Pawn => "pawn",
            Role::Knight => "knight",
            Role::Bishop => "bishop",
            Role::Rook => "rook",
            Role::Queen => "queen",
            Role::King => "king",
        };
        v.iter().map(|(r, s)| format!("{} {s}", name(*r))).collect::<Vec<_>>().join(", ")
    };
    format!("White: {}. Black: {}.", side(Color::White), side(Color::Black))
}

fn same<T: Clone + PartialEq + 'static>(m: &Rc<VecModel<T>>, new: Vec<T>) {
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

fn said(line: &Line, signs: &[i32]) -> Vec<Said> {
    let first = usize::from(line.start.turn() == Color::Black);
    let at = |ply: usize| -> (slint::SharedString, i32, i32) {
        match ply.checked_sub(1).and_then(|i| line.words.get(i)) {
            Some(w) => (ss(w), ply as i32, signs.get(ply).copied().unwrap_or(0)),
            None => ("".into(), -1, 0),
        }
    };
    (0..(line.words.len() + first).div_ceil(2))
        .map(|i| {
            let (a, b) = ((2 * i + 1).wrapping_sub(first), 2 * i + 2 - first);
            let (white, white_ply, white_mark) = at(a);
            let (black, black_ply, black_mark) = at(b);
            Said { number: ss(format!("{}.", i + 1)), white, black, white_ply, black_ply, white_mark, black_mark }
        })
        .collect()
}

fn seat(s: &Sit, g: &Game, white: bool) -> Seat {
    let (taken, lead) = s.line.taken(s.ply);
    let lead = if white { lead } else { -lead };
    let yours = white == g.white;
    let (name, note) = match (yours, &g.foe) {
        (true, _) => ("You".to_string(), String::new()),
        (false, Foe::Computer { level }) => ("The computer".into(), words::level(*level).into()),
        (false, _) => (words::they(g), friends::note(g)),
    };
    let turn = g.over.is_none() && !g.waiting() && (g.moves.len() % 2 == 0) == white;
    let (clock, low) = friends::clock(g, white);
    Seat {
        name: ss(name),
        note: ss(note),
        white,
        taken: ModelRc::new(VecModel::from(taken[usize::from(!white)].iter().map(|r| *r as i32).collect::<Vec<_>>())),
        lead: if lead > 0 { ss(format!("+{lead}")) } else { "".into() },
        turn,
        here: if yours { 0 } else { friends::here(g) },
        clock: ss(clock),
        low,
    }
}

/// The seats alone: a clock runs, or somebody came in.
pub fn reseat() {
    SIT.with(|s| {
        let s = s.borrow();
        let Some(s) = s.as_ref() else { return };
        let Some(g) = game_of(s) else { return };
        let t = table();
        t.set_top(seat(s, &g, s.flipped));
        t.set_bottom(seat(s, &g, !s.flipped));
    });
}

/// The arrows: yours, and the best move where there is one to show.
fn arrows(s: &Sit, best: Option<(Square, Square)>) {
    let one = |(from, to): (Square, Square), best: bool| Arrow { path: ss(scribble::arrow(from, to, s.flipped)), best };
    let held = s.pen.drag.and_then(|(from, to)| Some((from, to?))).filter(|a| !s.pen.arrows.contains(a));
    let all: Vec<Arrow> = best.map(|b| one(b, true)).into_iter().chain(s.pen.arrows.iter().copied().chain(held).map(|a| one(a, false))).collect();
    ARROWS.with(|m| same(m, all));
}

// ── what there is to say about a move ────────────────────────────────────────

fn no_remark() {
    REMARK.with(|r| r.borrow_mut().take());
    table().set_remark(Remark::default());
}

fn hush_remark() {
    sit(|s| s.hushed = true);
    draw();
}

/// The finished game's moves, judged. Nothing until it was gone through.
fn judged(s: &Sit, g: &Game) -> Rc<Vec<Verdict>> {
    if g.over.is_none() || g.worth.is_empty() {
        return Rc::default();
    }
    JUDGED.with(|j| {
        let mut j = j.borrow_mut();
        let kept = g.worth.len() + g.next.len();
        match j.as_ref() {
            Some((id, n, v)) if *id == g.id && *n == kept => v.clone(),
            _ => {
                let v = Rc::new(verdict::all(&s.line, &g.worth, &g.better, &g.next, g.white));
                *j = Some((g.id.clone(), kept, v.clone()));
                v
            }
        }
    })
}

/// Puts the sign on the move shown and says what there is to say about it, once
/// the piece has landed. Gives the best move, for its arrow.
fn remark(s: &Sit, g: &Game, all: &[Verdict]) -> Option<(Square, Square)> {
    let t = table();
    let Some((v, m)) = s.ply.checked_sub(1).and_then(|i| all.get(i).zip(s.line.moves.get(i))) else {
        no_remark();
        return None;
    };
    let here = REMARK.with(|r| r.borrow().as_ref().filter(|r| r.0 == g.id && r.1 == s.ply).map(|r| r.2));
    if here != Some(true) {
        t.set_remark(Remark::default());
        if here.is_none() {
            let new = (g.id.clone(), s.ply, false);
            REMARK.with(|r| *r.borrow_mut() = Some(new.clone()));
            let after = if ui().global::<Theme>().get_still() { Duration::ZERO } else { GLIDE + Duration::from_millis(60) };
            Timer::single_shot(after, move || {
                // unless another move is shown by now
                let still = REMARK.with(|r| {
                    let mut r = r.borrow_mut();
                    let still = r.as_ref() == Some(&new);
                    if still {
                        *r = Some((new.0.clone(), new.1, true));
                    }
                    still
                });
                if still {
                    draw();
                }
            });
        }
        return None;
    }
    let (from, to) = (m.from(), rules::lands(*m));
    // the squares it's about are the dearest, then the arrow, then any piece
    let mut others: Vec<(Square, f32)> = s.line.at[s.ply].board().occupied().into_iter().map(|q| (q, 0.6)).collect();
    others.extend(from.map(|f| (f, 12.0)));
    if let Some((a, b)) = v.best {
        others.extend([(a, 12.0), (b, 12.0)]);
        others.extend(scribble::way(a, b).into_iter().map(|q| (q, 3.0)));
    }
    ROUND.with(|r| *r.borrow_mut() = Some((to, others, s.flipped)));
    let says = !s.hushed && !v.title.is_empty();
    t.set_remark(Remark {
        sign: v.kind as i32,
        file: to.file() as i32,
        rank: to.rank() as i32,
        ply: s.ply as i32,
        title: ss(if says { &v.title } else { "" }),
        words: ss(if says { &v.words } else { "" }),
        note: ss(if says { &v.note } else { "" }),
    });
    v.best.filter(|_| !s.hushed)
}

/// Where the remark stands, for its size and the room beside the board, all in
/// squares. It's asked while the window is drawn: it only looks.
fn perch(w: f32, h: f32, left: f32, right: f32, _ply: i32, _flipped: bool) -> Perch {
    ROUND.with(|r| {
        let r = r.borrow();
        let Some((about, others, flipped)) = r.as_ref() else { return Perch::default() };
        let p = scribble::perch((w, h), *about, others, (left, right), *flipped);
        Perch { x: p.x, y: p.y, side: p.side, tip: p.tip }
    })
}

pub fn draw() {
    let t = table();
    // what you drew was about the position it was drawn on
    sit(|s| {
        if s.pen.ply != s.ply {
            s.pen = Pen { ply: s.ply, ..Pen::default() };
        }
    });
    let puzzle = SIT.with(|s| {
        let s = s.borrow();
        let s = s.as_ref()?;
        let g = game_of(s);
        let live = live(s, g.as_ref());
        t.set_flipped(s.flipped);
        t.set_live(live);
        MEN.with(|m| men::arrange(m, &s.line.at[s.ply]));
        t.set_marks(ModelRc::new(VecModel::from(marks(s, live))));
        t.set_spoken(ss(spoken(&s.line.at[s.ply])));
        t.set_ply(s.ply as i32);
        t.set_plies(s.line.moves.len() as i32);
        t.set_typed(ss(&s.typed));
        t.set_picking(match s.choosing {
            Some(_) if s.white => 1,
            Some(_) => 2,
            None => 0,
        });
        if let Some((_, to)) = s.choosing {
            t.set_picking_file(to.file() as i32);
        }
        match (&s.what, g) {
            (What::Game(_), Some(g)) => {
                let all = judged(s, &g);
                draw_game(s, &g, &all);
                arrows(s, remark(s, &g, &all));
                Some(false)
            }
            (What::Puzzle(q), _) => {
                no_remark();
                arrows(s, None);
                t.set_view("puzzle".into());
                t.set_back("Chess".into());
                t.set_kicker("A puzzle".into());
                t.set_code("".into());
                t.set_asks("".into());
                t.set_over(false);
                t.set_puzzle_state(q.state);
                let hint = match q.hints {
                    0 => String::new(),
                    1 => puzzles::about(q.p.about).to_string(),
                    2 => format!("{} It starts with the piece that’s marked.", puzzles::about(q.p.about)),
                    _ => format!("{} The piece goes to the other marked square.", puzzles::about(q.p.about)),
                };
                t.set_puzzle_hint(ss(if q.state == 2 { "" } else { &hint }));
                keep::with(|k| {
                    t.set_puzzle_level(ss(&k.puzzles));
                    t.set_puzzle_solved(ss(match k.solved.len() {
                        0 => String::new(),
                        n => format!("{} solved so far", fmt::grouped(n as i64)),
                    }));
                });
                Some(true)
            }
            _ => None,
        }
    });
    if puzzle == Some(true) {
        title_of_puzzle();
    }
}

fn draw_game(s: &Sit, g: &Game, all: &[Verdict]) {
    let t = table();
    let over = g.over.is_some();
    let they = words::they(g);
    t.set_back("Chess".into());
    t.set_kicker(ss(words::way(g)));
    t.set_over(over);
    let waiting = g.waiting() && !g.asked;
    t.set_code(ss(match &g.foe {
        Foe::Code { code, .. } if waiting => code.as_str(),
        _ => "",
    }));

    let last = s.line.words.last().cloned().unwrap_or_default();
    let theirs = !s.line.words.is_empty() && g.your_turn();
    let (title, line) = if over {
        words::ended(g)
    } else if g.asked {
        (they.clone(), format!("You’d have the {} pieces.", words::yours(g)))
    } else if waiting {
        match &g.foe {
            Foe::Code { code, .. } if !code.is_empty() => ("Waiting for your friend".into(), "They choose Chess, A friend, With a code, and type this. It works until they sit down.".into()),
            Foe::Chat { .. } => (format!("Waiting for {they}"), "The invitation is in your conversation. You can leave: the game comes back when they answer.".into()),
            Foe::Code { .. } => (format!("Waiting for {they}"), "They’ve been asked. You can leave: the game comes back when they answer.".into()),
            _ => (format!("Waiting for {they}"), "The challenge is on Lichess. You can leave: the game comes back when they answer.".into()),
        }
    } else if g.your_turn() {
        let check = s.line.now().is_check();
        let line = match (check, theirs) {
            (true, _) => format!("{last} puts your king in check."),
            (false, true) => format!("{they} played {last}."),
            (false, false) => "You have the white pieces, so you begin.".into(),
        };
        ("Your move".into(), line)
    } else {
        let line = if s.line.words.is_empty() { "They have the white pieces, so they begin.".into() } else { format!("You played {last}.") };
        (if g.computer() { "It’s thinking".into() } else { "Their move".into() }, line)
    };
    t.set_title(ss(title));
    t.set_line(ss(if s.now() || over { line } else { "You’re looking at an earlier move.".into() }));
    t.set_thinking(!over && g.computer() && !g.your_turn());

    let (asks, yes) = match (g.asked, g.tie.theirs) {
        _ if over => (String::new(), ""),
        (true, _) => (format!("{they} asks you to a game of chess."), "Sit down"),
        (_, Ask::Draw(_)) => (format!("{they} offers a draw."), "Agree"),
        (_, Ask::Back(to)) => (format!("{they} would like to take {} back.", if g.moves.len() - to > 1 { "the last two moves" } else { "their move" }), "Let them"),
        _ => (String::new(), ""),
    };
    t.set_asks(ss(asks));
    t.set_asks_yes(yes.into());
    if !over && matches!(g.tie.mine, Ask::Draw(_)) {
        t.set_line(ss(format!("You offered a draw. {they} can say yes, or play on.")));
    } else if !over && matches!(g.tie.mine, Ask::Back(_)) {
        t.set_line(ss(format!("You asked {they} for your move back.")));
    }

    let playing = !over && !g.waiting() && !g.asked;
    t.set_back_text(if playing { "Take back" } else { "" }.into());
    t.set_back_off(back_to(g).is_none() || g.tie.mine != Ask::Nothing);
    t.set_can_draw(playing && !g.computer());
    t.set_draw_off(g.tie.mine != Ask::Nothing || g.moves.len() < 2);
    t.set_can_resign(!over && !g.asked);
    t.set_resign_text(if waiting { "Take it back" } else { "Give up" }.into());

    // looking back
    let looked = !all.is_empty();
    t.set_looked(looked);
    t.set_looking(LOOKING.with(|l| l.borrow().as_ref().filter(|l| l.0 == g.id).map(|l| l.2).unwrap_or(-1.0)));
    if looked {
        t.set_worths(ModelRc::new(VecModel::from(g.worth.iter().map(|w| look::share(*w)).collect::<Vec<_>>())));
    }
    // the signs of the moves that stand out; the first is the start's, which has none
    let signs: Vec<i32> = std::iter::once(0).chain(all.iter().map(|v| if v.kind.stands_out() { v.kind as i32 } else { 0 })).collect();
    t.set_again_text(match (&g.foe, g.over.map(|o| o.how)) {
        (Foe::Computer { .. }, _) => "Play again".into(),
        (_, Some(How::Declined)) => "".into(),
        _ => "Ask for another".into(),
    });
    SAID.with(|m| same(m, said(&s.line, &signs)));
    t.set_signs(ModelRc::new(VecModel::from(signs)));
    t.set_top(seat(s, g, s.flipped));
    t.set_bottom(seat(s, g, !s.flipped));
    t.set_view(if over { "look" } else { "play" }.into());

    // a clock that runs is looked at now and then
    TICK.with(|k| {
        if friends::clocked(g) && !over {
            if !k.running() {
                k.start(slint::TimerMode::Repeated, Duration::from_millis(250), reseat);
            }
        } else {
            k.stop();
        }
    });
}

//! Minigames on the phone: the desktop room's own work (desktop/modules/games) — the
//! rules, the computer's play, the look back, the puzzles, the three ways to a
//! friend — on one thread of its own, as on the desktop's window. What it puts into
//! its properties (`build.rs`) is what Kotlin draws, and a press there is one of its
//! callbacks here. The board, the sand and the tap of a piece are Kotlin's.
//!
//! What's said without being asked: `{"what": "face", "Table": {…}, "Lobby": {…}}`
//! with whatever changed, and the window's own things (native/core/src/stands.rs).
#![allow(dead_code)]
#![recursion_limit = "256"]

use tubcal_core::*;

#[allow(unused, unreachable_code)]
mod data {
    include!(concat!(env!("OUT_DIR"), "/data.rs"));
}
pub use data::*;

#[path = "../../../../desktop/modules/games/src/chess/mod.rs"]
mod chess;
#[path = "../../../../desktop/modules/games/src/friends/mod.rs"]
mod friends;
#[path = "../../../../desktop/modules/games/src/room.rs"]
mod room;

use bridge::{Answer, n, s, tell, yes};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

const HERE: &str = "phone";

/// The sand: Kotlin paints it (the desktop's garden.frag) and sends the wave.
mod garden {
    use super::*;

    pub fn show() {}
    pub fn hide() {}
    pub fn redraw() {}
    pub fn wave(x: f32, y: f32, strength: f32) {
        tell(json!({ "what": "wave", "x": x, "y": y, "strength": strength }));
    }
}

mod sound {
    use super::*;

    pub fn tap(strength: f32) {
        tell(json!({ "what": "tap", "strength": strength }));
    }
}

/// The window, as far as the room asks for it.
pub struct Ui;

impl slint::ComponentHandle for Ui {}

pub fn ui() -> &'static Ui {
    &Ui
}

thread_local! {
    static STILL: Cell<bool> = const { Cell::new(false) };
}

pub struct Theme;

impl slint::Global<'static> for Theme {
    fn here() -> Self {
        Theme
    }
}
impl Theme {
    /// Nothing moves: Settings, or Android's own.
    pub fn get_still(&self) -> bool {
        STILL.with(|s| s.get())
    }
}

// ── letters, through the Chat module ─────────────────────────────────────────

/// Chat is another library: Kotlin carries letters between the two. It says who can
/// be reached before anybody asks.
struct Carrier;

#[derive(Default)]
struct Mail {
    trouble: Option<String>,
    people: Vec<post::Person>,
    /// Letters on their way.
    sent: Vec<(i64, post::Done)>,
    count: i64,
}

thread_local! {
    static MAIL: RefCell<Mail> = RefCell::default();
}

impl post::Carrier for Carrier {
    fn trouble(&self) -> Option<String> {
        MAIL.with(|m| m.borrow().trouble.clone())
    }
    fn people(&self) -> Vec<post::Person> {
        MAIL.with(|m| m.borrow().people.clone())
    }
    fn send(&self, talk: &str, body: Value, words: Option<String>, done: post::Done) {
        let n = MAIL.with(|m| {
            let mut m = m.borrow_mut();
            m.count += 1;
            let n = m.count;
            m.sent.push((n, done));
            n
        });
        tell(json!({ "what": "letter", "n": n, "talk": talk, "body": body, "words": words }));
    }
    fn look(&self, talk: &str) {
        tell(json!({ "what": "letters", "talk": talk }));
    }
    fn open(&self, talk: &str) {
        nav::go(&format!("chat-talk:{talk}"));
    }
}

/// Chat's phone side only hands over those of encrypted conversations of two.
fn letter(v: &Value) -> post::Letter {
    post::Letter { talk: s(v, "talk").into(), who: s(v, "who").into(), name: s(v, "name").into(), mine: yes(v, "mine"), at: n(v, "at"), body: v["body"].clone(), sealed: true, two: true, ..Default::default() }
}

// ── from Kotlin ──────────────────────────────────────────────────────────────

phone!("tubcal/games/Lib", open, call);

/// The tests' own server, kept from one start to the next: a debug build that was given one never
/// shows its made-up account to the real one.
#[cfg(debug_assertions)]
fn stand_in() {
    if let Ok(at) = std::fs::read_to_string(local::state_dir().join("lichess-at")) {
        // SAFETY: nothing here has asked for it yet
        unsafe { std::env::set_var("TUBCAL_LICHESS_AT", at) };
    }
}

fn open() -> Result<(), String> {
    #[cfg(debug_assertions)]
    stand_in();
    // iroh asks Android which name servers the network has
    #[cfg(target_os = "android")]
    if let (Some(vm), Some(context)) = (bridge::vm(), bridge::context()) {
        // SAFETY: both are kept in statics for as long as the app runs
        unsafe { iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), context.as_obj().as_raw().cast()) };
    }
    slint::run("tubcal-games", room::init, || {
        let m = faces(false);
        if !m.is_empty() {
            told(m);
        }
    })
    .map_err(|e| format!("Minigames can't start: {e}"))
}

fn told(mut m: serde_json::Map<String, Value>) {
    m.insert("what".into(), "face".into());
    tell(m.into());
}

fn call(what: &str, a: Value) -> Answer {
    let what = what.to_string();
    slint::ask(move || here(&what, a)).unwrap_or_else(|| Err("Something went wrong inside Minigames.".into()))
}

/// On the room's own thread.
fn here(what: &str, a: Value) -> Answer {
    let nothing = Ok(Value::Null);
    match what {
        // everything there is to see
        "all" => {
            told(faces(true));
            nothing
        }
        // a callback of the room's, by its name
        "do" => {
            let args = a["args"].as_array().cloned().unwrap_or_default();
            if pressed(s(&a, "of"), s(&a, "name"), &args) { nothing } else { Err(format!("Minigames doesn't know “{}”.", s(&a, "name"))) }
        }
        "put" => {
            if given(s(&a, "of"), s(&a, "name"), &a["value"]) { nothing } else { Err(format!("Minigames doesn't know “{}”.", s(&a, "name"))) }
        }

        // ── the window's part ──
        // where the board lies on the page, for the wave a piece sends through the sand
        "board" => {
            let g = Garden::now();
            let at = |k: &str| a[k].as_f64().unwrap_or(0.0) as f32;
            g.set_board_x(at("x"));
            g.set_board_y(at("y"));
            g.set_board_w(at("w"));
            g.set_board_h(at("h"));
            nothing
        }
        "start" => {
            shell::know(a["modules"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect());
            if shell::has("chat") {
                post::carry(&Carrier);
            }
            room::start();
            nothing
        }
        "show" => {
            room::show(s(&a, "route"), false);
            nothing
        }
        "left" => {
            room::left();
            nothing
        }
        "front" => {
            desk::front(yes(&a, "on"));
            nothing
        }
        "still" => {
            STILL.with(|x| x.set(yes(&a, "on")));
            nothing
        }
        "minute" => {
            room::minute();
            nothing
        }
        // the lines to friends are closed while Tubcal sleeps
        "rest" => {
            friends::rest();
            nothing
        }
        "wake" => {
            friends::wake();
            nothing
        }
        "settings" => {
            room::settings_shown();
            nothing
        }
        "taken" => {
            toast::taken(n(&a, "n"));
            nothing
        }
        // a keyboard joined to the phone: the same keys as on the desktop
        "key" => {
            let text = s(&a, "text");
            Ok(json!(room::grab(text, false).unwrap_or_else(|| room::key(text))))
        }
        "forget" => {
            friends::forget();
            nothing
        }
        // games that need a line open, and who'd wait: a door that stands open for a
        // friend, or one who's at the board
        "awake" => Ok(chess::keep::with(|k| {
            let mut why = "";
            for g in k.games.iter().filter(|g| g.over.is_none()) {
                use chess::game::Foe;
                match &g.foe {
                    Foe::Code { code, .. } if g.waiting() && !code.is_empty() => why = "door",
                    Foe::Code { .. } | Foe::Lichess { .. } if why.is_empty() && fmt::now() - g.at < 20 * 60 && (friends::here(g) == 1 || friends::clocked(g) || g.waiting()) => why = "board",
                    _ => {}
                }
            }
            json!(why)
        })),
        // whether anything with a friend goes on that's worth a look while Tubcal is closed
        "friends" => Ok(json!(chess::keep::with(|k| {
            let on = |g: &&chess::game::Game| g.over.is_none() && !g.computer() && fmt::now() - g.at < 45 * 86_400;
            json!({
                "code": k.games.iter().filter(on).any(|g| matches!(g.foe, chess::game::Foe::Code { .. })),
                "chat": k.games.iter().filter(on).filter_map(|g| if let chess::game::Foe::Chat { talk, .. } = &g.foe { Some(talk.clone()) } else { None }).collect::<std::collections::BTreeSet<_>>(),
                "lichess": !GameSet::now().get_lichess().is_empty(),
            })
        }))),
        "find" => {
            let words = ask::terms(s(&a, "words"));
            let mut all: Vec<(f32, Value)> = chess::keep::with(|k| {
                k.games
                    .iter()
                    .map(|g| {
                        let (title, line) = (format!("Chess with {}", chess::words::name(g)), chess::words::line(g, None));
                        (ask::fit(&words, &title, "chess game", &line), json!({ "id": g.id, "title": title, "note": line, "at": g.at }))
                    })
                    .filter(|x| x.0 > 0.0)
                    .collect()
            });
            all.sort_by(|a, b| b.0.total_cmp(&a.0).then(n(&b.1, "at").cmp(&n(&a.1, "at"))));
            Ok(all.into_iter().take(12).map(|(f, mut v)| {
                v["sure"] = json!(f);
                v
            }).collect())
        }
        "finished" => Ok(json!(GameSet::now().get_finished())),

        // ── letters ──
        "carrier" => {
            MAIL.with(|m| {
                let mut m = m.borrow_mut();
                m.trouble = a["trouble"].as_str().map(String::from);
                m.people = a["people"].as_array().into_iter().flatten().map(|p| post::Person { talk: s(p, "talk").into(), who: s(p, "who").into(), name: s(p, "name").into() }).collect();
            });
            nothing
        }
        "lettered" => {
            let done = MAIL.with(|m| {
                let mut m = m.borrow_mut();
                let i = m.sent.iter().position(|x| x.0 == n(&a, "n"))?;
                Some(m.sent.remove(i).1)
            });
            if let Some(done) = done {
                done(match a["error"].as_str() {
                    Some(e) => Err(e.to_string()),
                    None => Ok(()),
                });
            }
            nothing
        }
        "letters in" => {
            a["all"].as_array().into_iter().flatten().for_each(|l| post::deliver(letter(l)));
            nothing
        }
        "letter open" => {
            post::open(letter(&a["letter"]));
            nothing
        }
        "label" => Ok(json!(post::label(&a["body"]))),
        "unsent" => {
            post::unsent(s(&a, "talk"), &json!({ "game": "chess", "id": "" }), s(&a, "why"));
            nothing
        }

        // the tests' own server, never the real one
        #[cfg(debug_assertions)]
        "lichess at" => {
            let _ = std::fs::write(local::state_dir().join("lichess-at"), s(&a, "at"));
            stand_in();
            nothing
        }
        #[cfg(debug_assertions)]
        "drive" => {
            room::drive(s(&a, "words"));
            nothing
        }
        _ => Err(format!("Minigames doesn't know “{what}”.")),
    }
}

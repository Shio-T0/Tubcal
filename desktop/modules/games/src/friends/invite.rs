//! The sheet where you ask a friend to a game.

use super::{chat, code, lichess, sit_down};
use crate::chess::{keep, letter};
use crate::{Friend, Invite, room, ui};
use slint::{ComponentHandle, ModelRc, VecModel};
use tubcal_core::store::ss;
use tubcal_core::{nav, post, shell};

fn sheet() -> Invite<'static> {
    ui().global::<Invite>()
}

pub fn init() {
    let s = sheet();
    s.on_close(close);
    s.on_edited(|| say("", false));
    s.on_make_code(|| {
        name();
        let id = code::host(room::white(&sheet().get_side()));
        close();
        sit_down(&id);
    });
    s.on_use_code(use_code);
    s.on_send(send);
    s.on_fix(|| match sheet().get_view().as_str() {
        "lichess" => lichess::link(),
        _ if shell::has("chat") => {
            close();
            nav::go("chat");
        }
        _ => {
            close();
            nav::go("settings:modules");
        }
    });
}

pub fn open(way: &str) {
    let s = sheet();
    s.set_typed("".into());
    s.set_chosen("".into());
    s.set_side("either".into());
    s.set_busy(false);
    say("", false);
    s.set_name(ss(keep::with(|k| k.name.clone())));
    s.set_trouble("".into());
    s.set_trouble_act("".into());
    match way {
        "chat" => match post::carrier() {
            None => {
                s.set_trouble(format!("This way goes through the Chat module, which isn’t on this {}. You both need it, and a Matrix account each.", crate::HERE).into());
                s.set_trouble_act("See the modules".into());
            }
            Some(c) => match c.trouble() {
                Some(t) => {
                    s.set_trouble(ss(t));
                    s.set_trouble_act("Go to Chat".into());
                }
                None => {
                    let people = c.people();
                    s.set_friends(rows(people.iter().map(|p| (p.talk.clone(), p.name.clone(), p.who.clone()))));
                }
            },
        },
        "lichess" => lichess_ready(),
        _ => {}
    }
    s.set_view(way.into());
}

/// The Lichess sheet, by whether an account is linked.
pub fn lichess_ready() {
    let s = sheet();
    let me = lichess::me().unwrap_or_default();
    s.set_account(ss(&me));
    s.set_linking(lichess::linking());
    if me.is_empty() {
        s.set_trouble("You need an account on lichess.org, which is free. Your browser opens there and asks whether Tubcal may play and send challenges for you. Your friend can be on any computer or phone. Once it's linked, Tubcal stays connected to lichess.org while it's open, so a challenge reaches you.".into());
        s.set_trouble_act("Link an account".into());
    } else {
        s.set_trouble("".into());
        // the people you played there before
        let mut names: Vec<String> = keep::with(|k| k.games.iter().rev().filter(|g| crate::chess::words::kind(g) == "lichess" && !g.name.is_empty()).map(|g| g.name.clone()).collect());
        let mut seen = vec![];
        names.retain(|n| !seen.contains(n) && {
            seen.push(n.clone());
            true
        });
        names.truncate(6);
        s.set_friends(rows(names.into_iter().map(|n| (n.clone(), n, String::new()))));
    }
}

pub fn again_on_lichess(name: &str, white: bool) {
    open("lichess");
    let s = sheet();
    s.set_typed(ss(name));
    s.set_side(if white { "white" } else { "black" }.into());
}

fn rows(v: impl Iterator<Item = (String, String, String)>) -> ModelRc<Friend> {
    ModelRc::new(VecModel::from(v.map(|(id, name, note)| Friend { id: ss(id), name: ss(name), note: ss(note) }).collect::<Vec<_>>()))
}

pub fn close() {
    let s = sheet();
    if s.get_view() == "lichess" {
        lichess::give_up_linking();
    }
    s.set_view("".into());
    s.set_busy(false);
}

pub fn say(note: &str, bad: bool) {
    let s = sheet();
    s.set_note(note.into());
    s.set_bad(bad);
}

/// Keeps what you'd like to be called.
fn name() {
    let n = letter::plain(&sheet().get_name());
    if keep::with(|k| k.name != n) {
        keep::change(|k| k.name = n);
    }
}

fn use_code() {
    let s = sheet();
    if s.get_busy() {
        return;
    }
    let Some(code) = code::tidy(&s.get_typed()) else {
        say("A code is sixteen letters and numbers, in four groups.", true);
        return;
    };
    name();
    s.set_busy(true);
    say("Looking for your friend’s Tubcal. It can take a few seconds.", false);
    code::join(code, |r| {
        sheet().set_busy(false);
        match r {
            Ok(()) => close(),
            Err(e) => say(&e, true),
        }
    });
}

fn send() {
    let s = sheet();
    if s.get_busy() {
        return;
    }
    let white = s.get_side();
    match s.get_view().as_str() {
        "chat" => {
            let who = s.get_chosen().to_string();
            let Some(p) = post::carrier().and_then(|c| c.people().into_iter().find(|p| p.talk == who)) else { return };
            let id = chat::invite(&p.talk, &p.who, &p.name, room::white(&white));
            close();
            sit_down(&id);
        }
        "lichess" => {
            let to = s.get_typed().trim().to_string();
            if to.is_empty() || !to.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                say("Names on Lichess are letters, numbers, - and _.", true);
                return;
            }
            s.set_busy(true);
            say("", false);
            lichess::challenge(&to, &white, &s.get_pace(), |r| {
                sheet().set_busy(false);
                match r {
                    Ok(id) => {
                        close();
                        sit_down(&id);
                    }
                    Err(e) => say(&e, true),
                }
            });
        }
        _ => {}
    }
}

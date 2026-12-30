//! Calls as the room shows them: that one goes on, that somebody rings, and the way
//! into one. Being in it is another module's (`tubcal_core::calls`). Without that
//! one, Chat says who's calling and where to get it.

use super::*;
use crate::matrix::calls::session::Session;
use crate::matrix::calls::{self as wires, Going, Ring};
use crate::{Ringing, Talk};
use std::cell::RefCell;
use std::collections::HashMap;
use tubcal_core::calls::{self, Call};
use tubcal_core::desk;

thread_local! {
    static GOING: RefCell<HashMap<String, Vec<Going>>> = RefCell::default();
    /// The ones that ring now, the newest at the end.
    static RINGS: RefCell<Vec<Ring>> = const { RefCell::new(Vec::new()) };
}

pub fn init() {
    calls::draws_marks(crest::image);
    calls::watch(bar);
    let r = ui().global::<Ringing>();
    r.on_answer(answer);
    r.on_decline(decline);
    r.on_hush(hush);
    r.on_get_it(|| {
        hush();
        nav::go("settings:modules");
    });
    let t = ui().global::<Talk>();
    t.on_call(|camera| {
        if let Some(k) = open_key() {
            begin(&k, camera, false);
        }
    });
}

/// The call that goes on in a conversation.
pub fn going(key: &str) -> Option<Going> {
    let (a, r) = list::split(key)?;
    GOING.with(|g| g.borrow().get(&a)?.iter().find(|g| g.room == r).cloned())
}

pub fn came(account: String, all: Vec<Going>) {
    GOING.with(|g| g.borrow_mut().insert(account, all));
    list::rebuild();
    bar();
}

/// Forgets accounts that aren't here any more.
pub fn only(accounts: &[String]) {
    GOING.with(|g| g.borrow_mut().retain(|k, _| accounts.contains(k)));
    let had = RINGS.with(|r| r.borrow().len());
    RINGS.with(|r| r.borrow_mut().retain(|r| accounts.contains(&r.account)));
    if had != RINGS.with(|r| r.borrow().len()) {
        rings();
    }
}

/// What the open conversation says of the call in it.
pub fn bar() {
    let t = ui().global::<Talk>();
    let Some(k) = open_key() else { return };
    let here = calls::now().as_deref() == Some(k.as_str());
    let g = going(&k);
    let me = list::split(&k).and_then(|(a, _)| engine::live(&a)).map(|l| l.user.to_string()).unwrap_or_default();
    let words = match &g {
        _ if here => "You’re in a call here".to_string(),
        Some(g) => {
            let names: Vec<String> = g.people.iter().filter(|p| p.id != me).map(|p| p.name.clone()).collect();
            gather::in_call(&names, g.elsewhere)
        }
        None => String::new(),
    };
    t.set_call_here(here);
    t.set_call_words(ss(words));
    t.set_call_since(ss(g.filter(|g| g.since > 0).map(|g| gather::when(g.since)).unwrap_or_default()));
}

/// Into a call: the one there is in that conversation, or a new one. `at_once`: you
/// answered it, and aren't asked anything more.
pub fn begin(key: &str, camera: bool, at_once: bool) {
    let Some(e) = calls::engine() else {
        toast::offer("Calls are a module of their own.", "Get it", || nav::go("settings:modules"));
        return;
    };
    if calls::now().as_deref() == Some(key) {
        e.show();
        return;
    }
    let (Some(c), Some((account, room))) = (list::card(key), list::split(key)) else { return };
    if c.direct || going(key).is_some() || at_once {
        return enter(key, camera, at_once);
    }
    // in a group only its moderators may be in calls at first, and nobody would come
    let key = key.to_string();
    engine::ask(wires::shut(account.clone(), room.clone()), move |shut| {
        if !shut {
            return enter(&key, camera, false);
        }
        toast::offer("Others here aren’t allowed to join calls yet.", "Allow them", move || {
            engine::ask(wires::allow(account, room), move |r| match r {
                Ok(()) => enter(&key, camera, false),
                Err(e) => toast::bad(&e),
            });
        });
    });
}

fn enter(key: &str, camera: bool, at_once: bool) {
    let (Some(e), Some(c), Some((account, room))) = (calls::engine(), list::card(key), list::split(key)) else { return };
    let s = match Session::new(&account, &room) {
        Ok(s) => s,
        Err(e) => return toast::bad(&e),
    };
    voice::scrap();
    let call = Call {
        key: key.into(),
        name: c.name.clone(),
        face: c.avatar.as_deref().map(|a| media::face(&account, a)).unwrap_or_default(),
        mark: c.other.clone().filter(|_| c.direct).unwrap_or(c.id.clone()),
        direct: c.direct,
        going: going(key).is_some(),
        camera,
        at_once,
        sealed: c.encrypted,
    };
    let media = e.begin(call, s.clone());
    s.run(media, c.direct, camera);
}

// ── ringing ──────────────────────────────────────────────────────────────────

pub fn rang(r: Ring) {
    let p = prefs::prefs();
    let key = list::key(&r.account, &r.room);
    let words = match (r.direct, r.video) {
        (true, false) => "Is calling you".to_string(),
        (true, true) => "Is calling you, with video".into(),
        (false, _) => format!("Started a call in {}", r.room_name),
    };
    let away = !desk::in_front();
    if away && p.notify != "none" {
        desk::notice("call-start", &r.who.name, &words);
    }
    if r.loud && p.ring {
        RINGS.with(|x| {
            let mut x = x.borrow_mut();
            x.retain(|o| o.id != r.id && list::key(&o.account, &o.room) != key);
            x.push(r);
        });
        rings();
    } else if !away && open_key().as_deref() != Some(key.as_str()) && p.notify != "none" {
        let name = r.who.name;
        toast::offer(&format!("{name}: {}", words.to_lowercase().replacen(&r.room_name.to_lowercase(), &r.room_name, 1)), "Open", move || open(&key));
    }
}

pub fn quiet(id: &str) {
    RINGS.with(|r| r.borrow_mut().retain(|r| r.id != id));
    rings();
}

/// The card shows whoever rang last.
fn rings() {
    let g = ui().global::<Ringing>();
    let Some(r) = RINGS.with(|r| r.borrow().last().cloned()) else {
        g.set_shown(false);
        bell::stop();
        return;
    };
    let key = list::key(&r.account, &r.room);
    let card = list::card(&key);
    let (url, img) = list::face(&r.account, r.who.avatar.as_deref());
    let was = g.get_shown() && g.get_id() == r.id;
    g.set_id(ss(&r.id));
    g.set_name(ss(&r.who.name));
    g.set_line(ss(match (r.direct, r.video) {
        (true, false) => "is calling you".to_string(),
        (true, true) => "is calling you, with video".into(),
        (false, _) => format!("calls everybody in {}", r.room_name),
    }));
    g.set_to(ss(one_of_several(&r.account).map(|a| format!("to {a}")).unwrap_or_default()));
    g.set_face(img.clone());
    if img.size().width == 0 && !url.is_empty() {
        let id = r.id.clone();
        images::when(&url, images::Size::Face, move |i| {
            if ui().global::<Ringing>().get_id() == id {
                ui().global::<Ringing>().set_face(i);
            }
        });
    }
    g.set_crest(crest::image(&r.who.id));
    g.set_video(r.video);
    g.set_open_to_all(card.is_some_and(|c| !c.encrypted));
    g.set_here(calls::engine().is_some());
    g.set_busy(calls::now().is_some());
    g.set_shown(true);
    // in a call, the card is enough
    if !was && calls::now().is_none() {
        bell::start();
    }
}

fn top() -> Option<Ring> {
    let r = RINGS.with(|r| r.borrow_mut().pop());
    rings();
    r
}

fn answer(camera: bool) {
    if let Some(r) = top() {
        begin(&list::key(&r.account, &r.room), camera, true);
    }
}

fn decline() {
    if let Some(r) = top() {
        engine::ask(wires::refuse(r.account, r.room, r.id), |r| {
            if let Err(e) = r {
                toast::bad(&e);
            }
        });
    }
}

/// It stops here, and nobody's told.
fn hush() {
    top();
}

pub fn shutdown() {
    bell::stop();
}

#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    match arg {
        "answer" => answer(false),
        "answer video" => answer(true),
        "decline" => decline(),
        "hush" => hush(),
        "state" => {
            GOING.with(|g| eprintln!("chat: going {:?}", g.borrow().values().flatten().map(|g| (g.people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), g.elsewhere)).collect::<Vec<_>>()));
            RINGS.with(|r| eprintln!("chat: rings {:?}", r.borrow().iter().map(|r| (&r.who.name, r.loud, r.video)).collect::<Vec<_>>()));
        }
        // a card to look at, without anybody
        "pose" | "pose video" => rang(Ring {
            account: engine::lives().first().map(|l| l.id.clone()).unwrap_or_default(),
            room: "!nobody:example.org".into(),
            room_name: "Garden".into(),
            id: "$pose".into(),
            who: wires::Person { id: "@mizuki:example.org".into(), name: "Mizuki Arai".into(), avatar: None },
            direct: true,
            loud: true,
            video: arg.ends_with("video"),
        }),
        _ => {
            if let Some(k) = open_key() {
                begin(&k, arg == "video", false);
            }
        }
    }
}

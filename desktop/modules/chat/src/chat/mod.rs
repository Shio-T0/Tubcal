//! The Chat room as you see it. What's said to the servers is in `matrix`; it
//! tells this side what happened through `on_event`, on the interface's thread.
//!
//! Routes: `chat` (nothing open) and `chat:<account>|<room>`.

pub mod knows;
mod about;
mod bell;
mod beside;
mod calls;
mod crest;
mod emoji;
mod gather;
mod letters;
mod list;
mod look;
mod notice;
mod pick;
pub mod pond;
mod prefs;
mod proof;
mod seek;
mod sign;
mod talk;
mod text;
mod write;

use crate::matrix::engine::{Event, Line_};
use crate::matrix::{account, engine, media, vault, voice};
use crate::{About, Chat, ChatAccount, Look, Pen, Pick, Pond, Proof, Seek, SignIn, Talk, ui};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
pub(crate) use gather::shape;
pub(crate) use store::ss;
use tubcal_core::{fmt, images, local, nav, pool, store, toast};

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
    static ACCOUNTS: Rc<VecModel<ChatAccount>> = Rc::new(VecModel::default());
    /// The accounts' own pictures, asked for once.
    static FACES: RefCell<std::collections::HashMap<String, Option<String>>> = RefCell::default();
}

fn model_rc<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// Makes a list on the page the same as `new`, touching only what differs, so
/// what you're looking at isn't built again under you.
fn sync<T: Clone + PartialEq + 'static>(m: &Rc<VecModel<T>>, new: Vec<T>, same: impl Fn(&T, &T) -> bool) {
    let old: Vec<T> = m.iter().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let set = |i: usize, was: &T, now: &T| {
        if was != now {
            m.set_row_data(i, now.clone());
        }
    };
    for i in 0..head {
        set(i, &old[i], &new[i]);
    }
    let (o, n) = (old.len() - head - tail, new.len() - head - tail);
    // in between, rows are changed in place as far as they go
    for i in 0..o.min(n) {
        m.set_row_data(head + i, new[head + i].clone());
    }
    for _ in n..o {
        m.remove(head + n);
    }
    for i in o..n {
        m.insert(head + i, new[head + i].clone());
    }
    for i in 0..tail {
        set(head + n + i, &old[head + o + i], &new[head + n + i]);
    }
}

// ── life ─────────────────────────────────────────────────────────────────────

pub fn init() {
    ACCOUNTS.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        ui().global::<Chat>().set_accounts(m.clone().into());
    });
    ui().global::<Pond>().on_touch(pond::touch);
    prefs::init();
    list::init();
    talk::init();
    write::init();
    about::init();
    seek::init();
    sign::init();
    proof::init();
    look::init();
    letters::init();
    pick::init();
    beside::init();
    calls::init();
    let g = ui().global::<Chat>();
    g.on_unlock(|p| unlock(p.to_string()));
    g.on_try_again(|| {
        ui().global::<Chat>().set_trying(true);
        start();
    });
    g.on_banner_act(banner_act);
    g.on_banner_later(banner_later);
    g.on_start_new(|| seek::open("people"));
    g.on_space_inside(|k| if k.is_empty() { seek::open("rooms") } else { seek::space(&k) });
}

/// The accounts are opened, unless a passphrase keeps them.
pub fn start() {
    letters::start();
    pool::bg(vault::open, |f| {
        let g = ui().global::<Chat>();
        g.set_trying(false);
        g.set_trouble("".into());
        // another Tubcal may have files open: this one leaves them alone
        if !matches!(f, vault::Found::Trouble(_)) {
            look::clear_files();
        }
        match f {
            vault::Found::Open => running(),
            vault::Found::Shut => {
                g.set_locked(true);
                g.set_ready(true);
            }
            vault::Found::Trouble(e) => {
                g.set_trouble(ss(e));
                g.set_ready(true);
            }
        }
    });
}

fn running() {
    let g = ui().global::<Chat>();
    g.set_locked(false);
    g.set_ready(true);
    STARTED.with(|s| s.set(true));
    prefs::lock_words();
    accounts();
    engine::ask(
        async {
            account::sweep();
            account::start_all().await;
        },
        |()| accounts(),
    );
}

fn unlock(p: String) {
    let g = ui().global::<Chat>();
    if g.get_unlocking() || p.is_empty() {
        return;
    }
    g.set_unlocking(true);
    pool::interactive(
        move || vault::unlock(&p),
        |r| {
            let g = ui().global::<Chat>();
            g.set_unlocking(false);
            match r {
                Ok(()) => {
                    g.set_unlock_trouble("".into());
                    running();
                    show(&nav::current(), true);
                    tubcal_core::take_keys();
                }
                Err(e) => g.set_unlock_trouble(ss(e)),
            }
        },
    );
}

/// Everything closes, and the passphrase is asked for again.
fn lock() {
    talk::shut();
    voice::stop();
    look::clear_files();
    list::only(&[]);
    calls::only(&[]);
    STARTED.with(|s| s.set(false));
    write::forget();
    engine::ask(
        async {
            for l in engine::lives() {
                engine::take(&l.id);
                account::stop(&l).await;
            }
            vault::shut();
        },
        |()| {
            FACES.with(|f| f.borrow_mut().clear());
            ACCOUNTS.with(|m| m.set_vec(vec![]));
            let g = ui().global::<Chat>();
            g.set_locked(true);
            g.set_banner("".into());
            nav::go("chat");
        },
    );
}

pub fn shutdown() {
    talk::keep_draft();
    voice::scrap();
    voice::stop();
    pond::hide();
    calls::shutdown();
    look::clear_files();
    engine::shutdown();
}

/// It's being taken off this computer: what isn't a file of its own goes here.
pub fn forget() {
    engine::shutdown();
    vault::forget();
}

pub fn minute() {
    if STARTED.with(|s| s.get()) {
        // "Today" becomes "Yesterday"
        list::rebuild();
        talk::minute();
    }
}

// ── what the other side tells ────────────────────────────────────────────────

pub fn on_event(e: Event) {
    match e {
        Event::Accounts => accounts(),
        Event::Rooms(a, cards) => list::came(a, cards),
        Event::Spaces(a, s) => list::spaces_came(a, s),
        Event::Lines { talk, lines, .. } if beside::is(talk) => beside::came(lines),
        Event::Lines { talk, lines, more, loading } => talk::lines_came(talk, lines, more, loading),
        Event::Typing { talk, names } => talk::typing_came(talk, names),
        Event::Ripple { talk, mine } => {
            if talk::is(talk) {
                pond::ripple(mine);
            }
        }
        Event::Verify(c) => proof::came(c),
        Event::Identities(a) => {
            if talk::place().is_some_and(|p| p.0 == a) {
                about::again();
            }
        }
        Event::Notice(n) => notice::came(n),
        Event::Letters(l) => letters::came(l),
        Event::Calls(a, l) => calls::came(a, l),
        Event::Ring(r) => calls::rang(r),
        Event::Quiet(id) => calls::quiet(&id),
        Event::Whisper(w) => letters::whispered(w),
        Event::Unsent { account, room, body, why } => letters::unsent(&account, &room, &body, &why),
        Event::Say(s) => toast::say(&s),
    }
}

pub fn voice_ended(url: &str, whole: bool) {
    talk::voice_ended(url, whole);
}

/// The accounts, and how each is doing.
fn accounts() {
    let known = vault::accounts();
    let ids: Vec<String> = known.iter().map(|a| a.id.clone()).collect();
    list::only(&ids);
    calls::only(&ids);
    let rows: Vec<ChatAccount> = known
        .iter()
        .map(|a| {
            let l = engine::live(&a.id);
            let (state, bad) = match (&l, account::why(&a.id)) {
                (None, Some(e)) => (e, true),
                (None, None) => ("Opening…".to_string(), false),
                (Some(l), _) => match l.line() {
                    Line_::Starting => ("Connecting…".into(), false),
                    Line_::Running => (String::new(), false),
                    Line_::Offline => ("No connection. Reconnecting…".into(), false),
                    Line_::SignedOut => ("Signed out by the server".into(), true),
                },
            };
            let avatar = FACES.with(|f| f.borrow().get(&a.id).cloned());
            if let (None, Some(l)) = (&avatar, &l) {
                let (id, c) = (a.id.clone(), l.client.clone());
                FACES.with(|f| f.borrow_mut().insert(id.clone(), None));
                engine::ask(async move { c.account().get_avatar_url().await.ok().flatten().map(|u| u.to_string()) }, move |u| {
                    if u.is_some() {
                        FACES.with(|f| f.borrow_mut().insert(id, u));
                        accounts();
                    }
                });
            }
            let (face_url, face) = list::face(&a.id, avatar.flatten().as_deref());
            let flag = |m: &std::sync::Mutex<&'static str>| m.lock().map(|v| *v).unwrap_or("");
            ChatAccount {
                id: ss(&a.id),
                user: ss(&a.user),
                name: ss(if a.name.is_empty() { &a.user } else { &a.name }),
                face,
                face_url,
                crest: crest::image(&a.user),
                state: ss(state),
                bad,
                waits: l.as_ref().is_some_and(|l| flag(&l.verified) == "no"),
                recovery: ss(l.as_ref().map(|l| flag(&l.recovery)).unwrap_or("")),
            }
        })
        .collect();
    banner(&rows);
    let was = ACCOUNTS.with(|m| m.row_count());
    ACCOUNTS.with(|m| sync(m, rows, |a, b| a.id == b.id));
    if was != ACCOUNTS.with(|m| m.row_count()) {
        // rows say whose they are, or don't any more
        list::rebuild();
        talk::card_changed();
    }
    talk::warn();
}

/// The account, when you have more than one.
fn whose(id: &str) -> Option<ChatAccount> {
    ACCOUNTS.with(|m| (m.row_count() > 1).then(|| m.iter().find(|a| a.id == id)).flatten())
}

/// What to call it then: its name, or its address when two are called the same.
fn one_of_several(id: &str) -> Option<String> {
    let a = whose(id)?;
    let same = ACCOUNTS.with(|m| m.iter().filter(|b| b.name == a.name).count() > 1);
    Some(if same { a.user } else { a.name }.to_string())
}

/// What an account needs from you, the most pressing first.
fn banner(rows: &[ChatAccount]) {
    let g = ui().global::<Chat>();
    let many = rows.len() > 1;
    let of = |a: &ChatAccount| if many { format!("{}: ", a.user) } else { String::new() };
    let out = rows.iter().find(|a| a.bad && a.state == "Signed out by the server");
    let waits = rows.iter().find(|a| a.waits && !a.bad);
    let later = prefs::prefs().later;
    let bare = rows.iter().find(|a| a.recovery == "off" && !a.waits && !a.bad && !later.contains(&a.id.to_string()));
    let (kind, id, words, action) = if let Some(a) = out {
        ("sign", a, format!("{}the server ended this session.", of(a)), "Sign in again")
    } else if let Some(a) = waits {
        ("confirm", a, format!("{}this device isn't confirmed yet, so earlier encrypted messages stay closed.", of(a)), "Confirm it")
    } else if let Some(a) = bare {
        ("recovery", a, format!("{}without a recovery key, encrypted messages are lost if this computer is.", of(a)), "Make a key")
    } else {
        g.set_banner("".into());
        g.set_banner_action("".into());
        BANNER.with(|b| *b.borrow_mut() = None);
        return;
    };
    let mut words = words;
    if let Some(c) = words.get(..1).filter(|_| !many) {
        words = format!("{}{}", c.to_uppercase(), &words[1..]);
    }
    g.set_banner(ss(words));
    g.set_banner_action(action.into());
    g.set_banner_waits(kind == "recovery");
    BANNER.with(|b| *b.borrow_mut() = Some((kind, id.id.to_string())));
}

thread_local! {
    static BANNER: RefCell<Option<(&'static str, String)>> = const { RefCell::new(None) };
}

fn banner_act() {
    let Some((kind, id)) = BANNER.with(|b| b.borrow().clone()) else { return };
    match kind {
        "sign" => sign::begin(vault::accounts().into_iter().find(|a| a.id == id).map(|a| a.user)),
        "confirm" => proof::confirm(&id),
        _ => proof::new_key(&id),
    }
}

fn banner_later() {
    if let Some(("recovery", id)) = BANNER.with(|b| b.borrow().clone()) {
        prefs::change(|p| p.later.push(id));
        accounts();
    }
}

// ── where you are ────────────────────────────────────────────────────────────

/// The conversation the page is on.
fn open_key() -> Option<String> {
    let k = ui().global::<Chat>().get_open();
    (!k.is_empty()).then(|| k.to_string())
}

/// Goes to a conversation. Going from one to another leaves one step to go back.
fn open(key: &str) {
    let to = format!("chat:{key}");
    let now = nav::current();
    if now == to {
        write::focus();
    } else if now.starts_with("chat:") {
        nav::replace(&to);
    } else {
        nav::go(&to);
    }
}

pub fn show(route: &str, again: bool) {
    pond::show();
    let g = ui().global::<Chat>();
    if g.get_locked() {
        return;
    }
    match route.split_once(':') {
        Some((_, key)) => {
            g.set_open(ss(key));
            sign::leave();
            talk::open(key, again);
        }
        None => {
            g.set_open("".into());
            talk::shut();
        }
    }
    list::rebuild();
}

pub fn left() {
    tubcal_core::ui().global::<tubcal_core::AppState>().set_foot(0.0);
    pond::hide();
    talk::shut();
    ui().global::<Chat>().set_open("".into());
    list::rebuild();
}

/// Back, before the window goes anywhere.
pub fn back() -> bool {
    if ui().global::<Look>().get_shown() {
        look::close();
        return true;
    }
    if !ui().global::<Proof>().get_view().is_empty() {
        proof::close();
        return true;
    }
    if ui().global::<Pick>().get_shown() {
        pick::close();
        return true;
    }
    if ui().global::<Seek>().get_shown() {
        seek::close();
        return true;
    }
    false
}

// ── keys ─────────────────────────────────────────────────────────────────────

/// What's over the window takes the keys first.
pub fn grab(text: &str) -> Option<bool> {
    use slint::platform::Key;
    let is = |k: Key| text == SharedString::from(k).as_str();
    if ui().global::<Look>().get_shown() {
        if is(Key::Escape) || text == "q" {
            look::close();
        } else if is(Key::LeftArrow) || text == "h" || text == "k" {
            look::step(-1);
        } else if is(Key::RightArrow) || text == "l" || text == "j" || text == " " {
            look::step(1);
        } else if text == "s" {
            look::save_shown();
        }
        return Some(true);
    }
    if !ui().global::<Proof>().get_view().is_empty() || ui().global::<Seek>().get_shown() || ui().global::<Pick>().get_shown() {
        if is(Key::Escape) {
            back();
        }
        return Some(true);
    }
    None
}

pub fn key(text: &str) -> bool {
    use slint::platform::Key;
    let is = |k: Key| text == SharedString::from(k).as_str();
    let g = ui().global::<Chat>();
    if g.get_locked() || g.get_accounts().row_count() == 0 || ui().global::<SignIn>().get_shown() {
        return false;
    }
    let t = ui().global::<Talk>();
    let open_now = t.get_shown();
    let go = |k: Option<String>| {
        if let Some(k) = k {
            // the keys stay with the list: the next one moves on
            write::hold_focus();
            open(&k);
        }
        true
    };
    match text {
        "/" => {
            g.set_find_tick(g.get_find_tick() + 1);
            true
        }
        "j" => go(list::step(1)),
        "k" => go(list::step(-1)),
        "u" => go(list::next_new()),
        "n" => {
            seek::open("people");
            true
        }
        "1" | "2" | "3" | "4" => {
            let f = ["all", "people", "groups", "unread"][text.parse::<usize>().unwrap_or(1) - 1];
            g.invoke_pick_filter(f.into());
            true
        }
        "i" if open_now => {
            write::focus();
            true
        }
        "d" if open_now => talk::scroll(-0.5),
        "e" if open_now => talk::scroll(0.5),
        "G" if open_now => {
            talk::to_bottom();
            true
        }
        "f" if open_now => {
            t.invoke_open_find();
            true
        }
        "a" if open_now => {
            ui().global::<About>().invoke_toggle();
            true
        }
        _ if open_now && is(Key::Return) => {
            write::focus();
            true
        }
        _ if open_now && is(Key::UpArrow) => talk::scroll(0.12),
        _ if open_now && is(Key::DownArrow) => talk::scroll(-0.12),
        _ if open_now && is(Key::PageUp) => talk::scroll(0.85),
        _ if open_now && is(Key::PageDown) => talk::scroll(-0.85),
        _ if open_now && is(Key::End) => {
            talk::to_bottom();
            true
        }
        _ if open_now && is(Key::Escape) => {
            if !ui().global::<Pen>().get_emoji_for().is_empty() {
                ui().global::<Pen>().set_emoji_for("".into());
            } else if t.get_finding() {
                t.invoke_close_find();
            } else if ui().global::<About>().get_shown() {
                ui().global::<About>().invoke_toggle();
            } else {
                nav::replace("chat");
            }
            true
        }
        _ => false,
    }
}

pub fn settings_shown() {
    prefs::shown();
}

pub fn sound_started() {
    voice::pause(true);
    talk::voice_tick();
}

/// How the pages get a picture of a conversation: from the account's encrypted
/// store, never through the app's own cache on the disk.
pub fn pictures() -> images::Source {
    images::Source { is_mine: media::is_ours, fetch: media::fetch, local: true }
}

#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
    match what {
        "open" => {
            let k = list::cards().into_iter().find(|c| c.name.eq_ignore_ascii_case(rest)).map(|c| list::key(&c.account, &c.id));
            match k {
                Some(k) => open(&k),
                None => eprintln!("chat: nothing here is called {rest}"),
            }
        }
        "say" => {
            ui().global::<Pen>().set_text(ss(rest));
            ui().global::<Pen>().invoke_typed(ss(rest), rest.len() as i32);
            ui().global::<Pen>().invoke_send();
        }
        "attach" => write::attach_paths(rest.split('|').map(Into::into).collect()),
        "list" => {
            for c in list::cards() {
                eprintln!("chat: {} · {} · unread {} · {}", c.name, if c.direct { "direct" } else { "group" }, c.unread, c.words);
            }
        }
        "about" => ui().global::<About>().invoke_toggle(),
        "space" => {
            let k = ui().global::<Chat>().get_spaces().iter().find(|s| s.name == rest).map(|s| s.id);
            ui().global::<Chat>().invoke_pick_space(k.unwrap_or_default());
        }
        "ripple" => pond::ripple(rest == "mine"),
        "line" => talk::drive(rest),
        "call" => calls::drive(rest),
        "sign" => sign::drive(rest),
        "proof" => proof::drive(rest),
        "seek" => seek::open(rest),
        "pick" => pick::drive(rest),
        "give" => ui().global::<Pen>().invoke_give(),
        "card" => talk::drive_card(rest),
        "beside" => {
            let p = tubcal_core::ui().global::<tubcal_core::Party>();
            p.set_draft(rest.into());
            p.invoke_say();
        }
        _ => eprintln!("chat: {arg}?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_becomes_the_new_one_and_keeps_what_stayed() {
        for (a, b) in [
            ("abcd", "abcd"),
            ("abcd", "abxcd"),
            ("abcd", "ad"),
            ("abcd", "xyz"),
            ("", "abc"),
            ("abc", ""),
            ("abcabc", "cab"),
            ("abcdef", "axxdyyf"),
        ] {
            let m = Rc::new(VecModel::from(a.chars().collect::<Vec<char>>()));
            sync(&m, b.chars().collect(), |x, y| x == y);
            assert_eq!(m.iter().collect::<String>(), b, "{a} -> {b}");
        }
    }
}

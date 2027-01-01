//! Something from another module, and where it goes: the conversations to choose
//! from, a line to write with it, and a number when it has one (an episode).

use super::*;
use crate::{ChatFace, Pick};
use tubcal_core::post::{Parcel, Talk as To};

/// How many conversations are listed. The rest are found by their names.
const MOST: usize = 60;

thread_local! {
    static NOW: RefCell<Option<Parcel>> = const { RefCell::new(None) };
    static ROWS: Rc<VecModel<ChatFace>> = Rc::new(VecModel::default());
}

fn g() -> Pick<'static> {
    ui().global::<Pick>()
}

pub fn init() {
    ROWS.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g().set_rows(m.clone().into());
    });
    let p = g();
    p.on_close(close);
    p.on_search(list_them);
    p.on_choose(|k| {
        g().set_chosen(k);
        list_them();
    });
    p.on_turn(|by| {
        let p = g();
        p.set_dial((p.get_dial() + by).clamp(p.get_dial_least(), p.get_dial_most()));
    });
    p.on_send(send);
}

pub fn open(parcel: Parcel) {
    let p = g();
    p.set_heading(ss(&parcel.heading));
    p.set_button(ss(&parcel.button));
    p.set_card(letters::drawn(&parcel.card));
    images::when(&parcel.card.picture, images::Size::Thumb, {
        let url = parcel.card.picture.clone();
        move |img| {
            let mut c = g().get_card();
            if c.picture_url == url.as_str() {
                c.picture = img;
                g().set_card(c);
            }
        }
    });
    let d = parcel.dial.clone().unwrap_or_default();
    p.set_dial_label(ss(&d.label));
    p.set_dial(d.value as i32);
    p.set_dial_least(d.least as i32);
    p.set_dial_most(d.most as i32);
    p.set_typed("".into());
    p.set_note("".into());
    // the one that's open is likely the one
    p.set_chosen(ss(open_key().unwrap_or_default()));
    NOW.with(|n| *n.borrow_mut() = Some(parcel));
    list_them();
    p.set_shown(true);
}

pub fn close() {
    g().set_shown(false);
    NOW.with(|n| n.borrow_mut().take());
    tubcal_core::take_keys();
}

fn list_them() {
    let p = g();
    let typed = p.get_typed().trim().to_lowercase();
    let sealed = NOW.with(|n| n.borrow().as_ref().is_some_and(|x| x.sealed));
    let all = letters::places();
    let any = !all.is_empty();
    let many = ACCOUNTS.with(|m| m.row_count()) > 1;
    let fit: Vec<_> = all.into_iter().filter(|c| (!sealed || c.encrypted) && (typed.is_empty() || c.name.to_lowercase().contains(&typed))).take(MOST).collect();
    let mut chosen = p.get_chosen().to_string();
    if !fit.iter().any(|c| list::key(&c.account, &c.id) == chosen) {
        chosen = String::new();
        p.set_chosen("".into());
    }
    p.set_none(
        match (fit.is_empty(), any, typed.is_empty()) {
            (false, _, _) => "",
            (_, false, _) => "You have no conversations yet.",
            (_, _, false) => "No conversation has that name.",
            _ => "None of your conversations is encrypted.",
        }
        .into(),
    );
    let rows = fit
        .iter()
        .map(|c| {
            let key = list::key(&c.account, &c.id);
            let (face_url, face) = list::face(&c.account, c.avatar.as_deref());
            let who = if c.direct { String::new() } else { fmt::plural_of(c.joined as usize, "person", "people") };
            let lock = if c.encrypted { "" } else { "Not encrypted" };
            let mine = if many { c.account.as_str() } else { "" };
            ChatFace {
                name: ss(&c.name),
                note: ss([who.as_str(), lock, mine].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" · ")),
                face,
                face_url,
                crest: crest::image(c.other.as_deref().filter(|_| c.direct).unwrap_or(&c.id)),
                on: key == chosen,
                id: ss(key),
                ..Default::default()
            }
        })
        .collect();
    ROWS.with(|m| sync(m, rows, |a, b| a.id == b.id));
}

fn send() {
    let p = g();
    let key = p.get_chosen().to_string();
    let Some(c) = list::card(&key) else { return };
    let Some(parcel) = NOW.with(|n| n.borrow_mut().take()) else { return };
    let (note, dial) = (p.get_note().trim().to_string(), i64::from(p.get_dial()));
    close();
    (parcel.send)(&To { talk: key, name: c.name, direct: c.direct, sealed: c.encrypted }, &note, dial);
}

#[cfg(debug_assertions)]
pub fn drive(rest: &str) {
    let (what, arg) = rest.split_once(' ').unwrap_or((rest, ""));
    let p = g();
    match what {
        "to" => match ROWS.with(|m| m.iter().find(|r| r.name.eq_ignore_ascii_case(arg))) {
            Some(r) => p.invoke_choose(r.id),
            None => eprintln!("chat: {arg} isn't among them"),
        },
        "note" => p.set_note(arg.into()),
        "turn" => p.invoke_turn(arg.parse().unwrap_or(1)),
        "send" => p.invoke_send(),
        "close" => p.invoke_close(),
        _ => eprintln!("chat: pick {rest}?"),
    }
}

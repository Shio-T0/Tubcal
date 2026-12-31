//! Mail on Android: the desktop room's accounts, connections, copy of your mail and
//! composer, and the calls Kotlin makes to them (rooms/mail). What the window kept in
//! mind on the desktop (the box you're in, what's folded) is Kotlin's here.
#![allow(dead_code)]

use tubcal_core::*;

#[path = "../../../../desktop/modules/mail/src/mail"]
mod mail {
    pub mod account;
    pub mod compose;
    pub mod gather;
    pub mod imap;
    pub mod invites;
    pub mod net;
    pub mod oauth;
    pub mod parse;
    pub mod secret;
    pub mod smtp;
    pub mod store;
    pub mod work;

    pub use crate::room::{door, on_event, open_web};
}
mod room;
mod show;

use bridge::{Answer, n, s, yes};
use serde_json::{Value, json};

phone!("tubcal/mail/Lib", open, call);

fn open() -> Result<(), String> {
    room::open()
}

fn text(v: &str) -> Option<String> {
    (!v.trim().is_empty()).then(|| v.trim().to_string())
}

fn call(what: &str, a: Value) -> Answer {
    match what {
        // your choices, for the desktop's own code to read where it always does
        "choices" => room::choices(a["all"].clone()),
        // the threads go while Tubcal is in front, or when it waits for mail straight away
        "awake" => room::awake(yes(&a, "on")),
        "look" => room::look(text(s(&a, "account")), text(s(&a, "folder"))),
        // while it's closed: one look at each inbox, and what waits to go
        "check" => room::check(),
        "next" => Ok(json!(room::next())),
        "minute" => Ok(json!(mail::store::with(mail::store::wake_due).unwrap_or_default().len())),
        "doors" => room::doors(&a["doors"]),

        "state" => show::state(),
        "boxes" => show::boxes(s(&a, "account")),
        "list" => show::list(s(&a, "box"), s(&a, "account"), n(&a, "pile"), s(&a, "query"), n(&a, "limit").clamp(20, 2000) as usize),
        "conv" => show::conv(s(&a, "account"), s(&a, "thread"), s(&a, "box"), s(&a, "query")),
        "letter" => show::letter(n(&a, "id"), yes(&a, "pictures")),
        "out" => show::out(n(&a, "id")),
        "source" => show::source(n(&a, "id")),
        "file" => show::file(n(&a, "id"), n(&a, "part") as usize),
        "waiting" => show::waiting(n(&a, "most").max(1) as usize),
        "fresh" => show::fresh(&a["ids"]),
        "find" => show::find(s(&a, "words"), n(&a, "most").max(1) as usize),
        "snoozes" => Ok(json!(mail::gather::snooze_choices().into_iter().map(|(k, l, w)| json!({ "key": k, "label": l, "when": w })).collect::<Vec<_>>())),

        "act" => room::act(s(&a, "do"), s(&a, "to"), s(&a, "box"), s(&a, "query"), &a["list"]),
        "undo" => room::undo(&a["moves"]),
        "read" => room::read(&a["ids"], yes(&a, "on")),
        "pictures" => room::always_pictures(s(&a, "address")),
        "empty" => room::empty(s(&a, "box"), s(&a, "account")),
        "leave" => room::leave(s(&a, "account"), s(&a, "thread")),

        "place" => Ok(room::place(&a["ids"])),
        "written" => room::letter(&a),
        "write" => room::write(s(&a, "account"), s(&a, "to")),
        "answer" => room::answer(n(&a, "id"), s(&a, "how")),
        "draft" => room::draft(s(&a, "id"), n(&a, "row"), n(&a, "out")),
        "keep" => room::keep(&a["draft"]),
        "shut" => room::shut(&a["draft"], n(&a, "row")),
        "discard" => room::discard(&a["draft"], n(&a, "row")),
        "attach" => room::attach(s(&a, "path"), yes(&a, "inline")),
        "send" => room::send(&a["draft"], n(&a, "row"), n(&a, "at"), yes(&a, "sure")),
        "unsend" => room::unsend(n(&a, "out")),
        "now" => room::send_now(n(&a, "out")),
        "preview" => show::preview(&a["draft"]),
        "people" => show::people(s(&a, "words"), &a["but"]),
        "times" => Ok(json!(["tomorrow", "afternoon", "monday"].iter().map(|k| (*k, mail::gather::send_time(k))).map(|(k, t)| json!({ "key": k, "at": t, "when": mail::gather::ahead(t) })).collect::<Vec<_>>())),

        // a letter about a date, from the Calendar
        "date" => room::date(&a),

        "accounts" => show::accounts(),
        "form" => room::form(s(&a, "id"), s(&a, "kind"), s(&a, "address")),
        "save" => room::save(&a),
        "test" => room::check_form(&a),
        "trust" => room::trust(&a),
        "signin" => room::sign_in(s(&a, "id")),
        "remove" => room::remove(s(&a, "id")),
        "on" => room::switch(s(&a, "id"), yes(&a, "on")),
        "move" => room::shift(s(&a, "id"), n(&a, "by") as i32),
        "copy" => show::copy(),
        "forget" => room::forget_copy(),
        "private" => Ok(Value::Null),
        _ => Err(format!("Mail doesn't know \"{what}\".")),
    }
}

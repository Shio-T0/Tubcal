//! Chat on Android: the desktop room's Matrix client, its vault and what it makes of
//! a conversation, and the calls Kotlin makes to them (rooms/chat).
#![allow(dead_code)]
#![recursion_limit = "256"]

use tubcal_core::*;

#[path = "../../../../desktop/modules/chat/src/matrix/mod.rs"]
mod matrix;

#[path = "../../../../desktop/modules/chat/src/chat"]
mod chat {
    pub mod crest;
    pub mod gather;
    pub mod text;

    pub use crate::room::{browse, on_event};
}
mod people;
mod room;
mod show;
mod talk;

use bridge::{Answer, n, s, yes};
use matrix::{account, engine, find, kept, letters, vault, verify};
use serde_json::{Value, json};
use std::future::Future;

phone!("tubcal/chat/Lib", open, call);

fn open() -> Result<(), String> {
    vault::private_dir(&vault::dir())
}

/// Waits for something on the other side. Never called from one of its own threads.
fn wait<T>(f: impl Future<Output = T>) -> T {
    engine::rt().block_on(f)
}

fn done(r: Result<(), String>) -> Answer {
    r.map(|()| Value::Null)
}

fn own(v: &Value, k: &str) -> String {
    s(v, k).to_string()
}

fn some(v: &Value, k: &str) -> Option<String> {
    Some(own(v, k)).filter(|t| !t.is_empty())
}

fn all(v: &Value, k: &str) -> Vec<String> {
    v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The desktop's sentences are about a computer.
pub fn here(words: &str) -> String {
    words.replace("this computer", "this phone").replace("This computer", "This phone")
}

/// The authorities a server's certificate is checked against, and how. Android keeps
/// its own list where only Java reaches it.
pub fn tls() -> Result<rustls::ClientConfig, String> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let mut c = rustls::ClientConfig::builder_with_provider(rustls::crypto::aws_lc_rs::default_provider().into())
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(c)
}

fn call(what: &str, a: Value) -> Answer {
    answer(what, a).map_err(|e| here(&e))
}

fn answer(what: &str, a: Value) -> Answer {
    let (account, room) = chat::gather::split(s(&a, "key")).unwrap_or_else(|| (own(&a, "account"), own(&a, "room")));
    match what {
        // ── life ──
        "choices" => room::choices(&a),
        "begin" => room::begin(),
        "rest" => {
            wait(engine::rest(yes(&a, "on")));
            Ok(Value::Null)
        }
        "since" => room::since(n(&a, "at")),
        "caught" => Ok(json!(wait(room::caught(n(&a, "secs").clamp(5, 50) as u64)))),
        "forget" => {
            engine::shutdown();
            vault::forget();
            Ok(Value::Null)
        }

        // ── the list ──
        "accounts" => room::accounts(),
        "list" => room::list(&a),
        "count" => Ok(json!(room::count())),
        "head" => room::head(s(&a, "key")),
        "pin" => done(wait(find::favourite(account, room, yes(&a, "on")))),
        "mark" => done(wait(find::mark_unread(account, room, yes(&a, "on")))),
        "ring" => done(wait(find::ring(account, room, people::ring(s(&a, "how"))))),
        "leave" => done(wait(find::leave(account, room))),
        "answer" => done(wait(find::answer(account, room, yes(&a, "yes")))),

        // ── a conversation ──
        "open" => talk::open(s(&a, "key")),
        "close" => talk::close(s(&a, "key")),
        "lines" => talk::lines(n(&a, "shown")),
        "earlier" => talk::earlier(),
        "read" => talk::read(),
        "seek" => talk::seek(s(&a, "event")),
        "find" => talk::find(s(&a, "words")),
        "light" => talk::light(s(&a, "line")),
        "reveal" => talk::reveal(s(&a, "line")),
        "link" => talk::link(s(&a, "line"), s(&a, "to")),
        "pictures" => talk::pictures(),
        "pack" => talk::pack(s(&a, "path"), s(&a, "name")),
        "send" => talk::send(&a),
        "edit" => talk::edit(&a),
        "voice" => talk::voice(&a),
        "writing" => {
            talk::writing(yes(&a, "on"));
            Ok(Value::Null)
        }
        "keep" => room::keep(s(&a, "key"), s(&a, "text"), some(&a, "reply")),
        "draft" => talk::draft(s(&a, "key")),
        "names" => talk::names(s(&a, "text"), n(&a, "at") as usize),
        "react" | "remove" | "again" | "drop" => done(talk::act(what, s(&a, "line"), s(&a, "sign"))),
        "vote" => done(talk::vote(s(&a, "line"), all(&a, "answers"))),
        "words" => talk::words(s(&a, "line")),
        "file" => talk::file(s(&a, "line"), s(&a, "into")),
        "bytes" => talk::bytes(s(&a, "url"), n(&a, "fd") as i32),
        "crest" => talk::crest(s(&a, "id"), n(&a, "side").clamp(16, 256) as u32, n(&a, "fd") as i32),
        "emoji" => Ok(show::emoji(s(&a, "find"))),

        // ── who's in it ──
        "about" => people::about(s(&a, "key")),
        "person" => people::person(s(&a, "key"), s(&a, "id")),
        "ignore" => done(wait(find::ignore(account, own(&a, "id"), yes(&a, "on")))),
        "put out" => done(wait(find::remove(account, room, own(&a, "id")))),
        "go on" => done(wait(verify::go_on(account, own(&a, "id")))),
        "rename" => done(wait(find::rename(account, room, own(&a, "name"), own(&a, "topic")))),
        "encrypt" => done(wait(find::encrypt(account, room))),
        "invite" => done(wait(async {
            for p in all(&a, "people") {
                find::invite(account.clone(), room.clone(), p).await?;
            }
            Ok(())
        })),

        // ── finding ──
        "people" => people::search(&account, s(&a, "typed")),
        "rooms" => people::rooms(&account, s(&a, "typed"), s(&a, "server"), some(&a, "from")),
        "inside" => people::inside(&account, &room),
        "goes" => people::goes(s(&a, "to"), s(&a, "from")),
        "preview" => people::preview(&account, s(&a, "address"), all(&a, "via")),
        "join" => wait(find::join(account.clone(), own(&a, "address"), all(&a, "via"))).map(|r| json!(chat::gather::key(&account, &r))),
        "knock" => done(wait(find::knock(account, own(&a, "address"), all(&a, "via")))),
        "write to" => people::write_to(&account, s(&a, "id")),
        "make" => {
            let plan = find::Plan { name: own(&a, "name"), topic: own(&a, "topic"), people: all(&a, "people"), open: yes(&a, "open"), space: chat::gather::split(s(&a, "space")).filter(|x| x.0 == account).map(|x| x.1) };
            wait(find::create(account.clone(), plan)).map(|r| json!(chat::gather::key(&account, &r)))
        }

        // ── accounts ──
        "look" => wait(account::look(own(&a, "typed"))).map(|d| {
            let home = url::Url::parse(&d.homeserver).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or(d.homeserver);
            json!({ "home": home, "browser": d.browser, "password": d.password })
        }),
        "password" => wait(account::password(own(&a, "user"), own(&a, "password"))).map(Value::from),
        "browser" => wait(account::browser()).map(Value::from),
        "give up" => {
            wait(account::give_up());
            Ok(Value::Null)
        }
        "sign out" => done(wait(account::sign_out(account))),
        "restart" => done(wait(async {
            for a in vault::accounts() {
                account::again(&a.id).await?;
            }
            Ok(())
        })),
        "devices" => people::devices(&account),
        "name" => done(wait(find::set_name(account, own(&a, "name")))),

        // ── checks ──
        "check" => room::check(),
        "check own" => done(wait(verify::ask_own(account))),
        "check person" => done(wait(verify::ask_person(account, own(&a, "id")))),
        "check accept" => done(wait(verify::accept())),
        "check same" => done(wait(verify::same())),
        "check different" => done(wait(verify::different())),
        "check close" => {
            wait(verify::close());
            Ok(Value::Null)
        }
        "recover" => done(wait(verify::recover(account, own(&a, "with")))),
        "new key" => wait(verify::new_key(account)).map(Value::from),
        "start over" => done(wait(verify::start_over(account, own(&a, "password")))),

        // ── from elsewhere ──
        "search" => people::said(&a),
        "write" => done(wait(room::write(account, room, own(&a, "text")))),
        "seen" => done(wait(room::seen(account, room))),
        "letters" => {
            letters::want(yes(&a, "on"));
            Ok(Value::Null)
        }
        "letter" => done(wait(letters::send(account, room, a["body"].clone(), some(&a, "words")))),
        "letters in" => wait(letters::look(account, room)).map(|l| Value::from(l.iter().map(room::letter).collect::<Vec<_>>())),
        "friends" => Ok(room::friends()),
        _ => Err(format!("Chat doesn’t know “{what}”.")),
    }
}

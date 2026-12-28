//! People, rooms and devices, as Kotlin lists them.

use crate::blocks;
use crate::bridge::{Answer, s};
use crate::chat::gather::{self, key, split};
use crate::matrix::find::{self, Found, Person};
use crate::matrix::rooms::Ring;
use crate::matrix::{engine, kept, vault, verify};
use crate::room::{card, cards};
use crate::{fmt, room, show, talk, wait};
use serde_json::{Value, json};
use std::collections::HashSet;

pub fn ring(how: &str) -> Ring {
    match how {
        "never" => Ring::Never,
        "mentions" => Ring::Mentions,
        _ => Ring::All,
    }
}

pub fn face(account: &str, p: &Person) -> Value {
    json!({ "id": p.id, "name": p.name, "face": show::face(account, p.avatar.as_deref()), "sure": p.sure, "role": p.role, "me": p.me, "ignored": p.ignored })
}

/// Everybody in it, the ones who run it first.
pub fn about(k: &str) -> Answer {
    let (a, r) = split(k).ok_or("That isn’t a conversation.")?;
    let l = wait(find::members(a.clone(), r))?;
    Ok(json!({
        "count": l.iter().filter(|p| p.role != "Invited").count(), "total": l.len(),
        // a big room isn't listed to its last face
        "people": l.iter().take(200).map(|p| face(&a, p)).collect::<Vec<_>>(),
    }))
}

pub fn person(k: &str, id: &str) -> Answer {
    let (a, r) = split(k).ok_or("That isn’t a conversation.")?;
    let may = wait(find::may(a.clone(), r.clone()));
    let l = wait(find::members(a.clone(), r)).unwrap_or_default();
    let p = match l.into_iter().find(|p| p.id == id) {
        Some(p) => p,
        None => {
            let known = wait(find::people(a.clone(), id.into())).ok().and_then(|l| l.into_iter().find(|p| p.id == id));
            let sure = match (engine::live(&a), matrix_sdk::ruma::UserId::parse(id)) {
                (Some(l), Ok(u)) => wait(verify::sure_of(&l, &u)),
                _ => "",
            };
            Person { sure, ..known.unwrap_or_else(|| Person { id: id.into(), name: crate::matrix::rooms::person(None, id), ..Default::default() }) }
        }
    };
    let me = p.me || vault::accounts().iter().any(|x| x.id == a && x.user == p.id);
    let direct = card(k).is_some_and(|c| c.direct);
    let mut v = face(&a, &p);
    v["me"] = me.into();
    v["note"] = gather::sure_words(me, p.sure).into();
    v["may_remove"] = (may.remove && !me && p.role != "Admin" && !direct).into();
    v["here"] = card(k).is_some_and(|c| c.direct && c.other.as_deref() == Some(id)).into();
    Ok(v)
}

/// People you already write to.
fn known(a: &str) -> Vec<Person> {
    let mut l: Vec<_> = cards().into_iter().filter(|c| c.account == a && c.direct && c.invite.is_none()).collect();
    l.sort_by_key(|c| -c.at);
    l.into_iter().filter_map(|c| Some(Person { id: c.other.clone()?, name: c.name, avatar: c.avatar, ..Default::default() })).take(30).collect()
}

/// The words go to your own server and nowhere else.
pub fn search(a: &str, typed: &str) -> Answer {
    let typed = typed.trim();
    let mine = known(a);
    let (l, note) = if typed.is_empty() {
        let note = if mine.is_empty() { "Write somebody’s name or Matrix address." } else { "" };
        (mine, note)
    } else {
        let want = typed.to_lowercase();
        let mut l: Vec<Person> = mine.into_iter().filter(|p| p.name.to_lowercase().contains(&want)).collect();
        l.extend(wait(find::people(a.into(), typed.into()))?.into_iter().filter(|p| !p.me));
        let mut seen = HashSet::new();
        l.retain(|p| seen.insert(p.id.clone()));
        let note = if l.is_empty() { "Nobody your server knows by that name. A whole address, @name:server, always works." } else { "" };
        (l, note)
    };
    Ok(json!({ "all": l.iter().map(|p| face(a, p)).collect::<Vec<_>>(), "note": note }))
}

fn place(a: &str, f: &Found) -> Value {
    let people = if f.members > 0 { fmt::plural_of(f.members as usize, "person", "people") } else { String::new() };
    let what = if f.space { "Space" } else { "" };
    let note: Vec<&str> = [what, people.as_str(), if f.address.starts_with('#') { f.address.as_str() } else { "" }].into_iter().filter(|s| !s.is_empty()).collect();
    json!({
        "address": f.address, "id": f.id, "key": key(a, &f.id), "name": if f.name.is_empty() { &f.address } else { &f.name },
        "topic": blocks::cut(&f.topic.split_whitespace().collect::<Vec<_>>().join(" "), 180), "note": note.join(" · "),
        "face": show::face(a, f.avatar.as_deref()), "inside": f.inside, "door": f.door, "space": f.space, "via": f.via,
    })
}

pub fn rooms(a: &str, typed: &str, server: &str, from: Option<String>) -> Answer {
    let first = from.is_none();
    let (l, next) = wait(find::rooms(a.into(), typed.into(), server.trim().into(), from))?;
    let note = match (l.is_empty() && first, typed.trim().is_empty()) {
        (true, true) => "This server lists no public rooms. Another one may: write its name in the second field.",
        (true, false) => "Nothing by that name on this server.",
        _ => "",
    };
    Ok(json!({ "all": l.iter().map(|f| place(a, f)).collect::<Vec<_>>(), "next": next, "note": note }))
}

pub fn inside(a: &str, space: &str) -> Answer {
    Ok(wait(find::inside(a.into(), space.into()))?.iter().map(|f| place(a, f)).collect::<Vec<_>>().into())
}

pub fn preview(a: &str, address: &str, via: Vec<String>) -> Answer {
    Ok(place(a, &wait(find::preview(a.into(), address.into(), via))?))
}

/// A Matrix link, from a message or another app: a person, a conversation you're in, or
/// one you could look at.
pub fn goes(to: &str, from: &str) -> Answer {
    let account = split(from).map(|x| x.0).or_else(|| vault::accounts().first().map(|a| a.id.clone())).unwrap_or_default();
    Ok(match find::link(to) {
        None => Value::Null,
        Some(find::Link::Person(id)) => json!({ "kind": "person", "account": account, "id": id }),
        Some(find::Link::Room { address, via, event }) => match cards().into_iter().find(|c| c.id == address || c.alias.as_deref() == Some(address.as_str())) {
            Some(c) => json!({ "kind": "here", "key": key(&c.account, &c.id), "event": event }),
            None => json!({ "kind": "room", "account": account, "address": address, "via": via }),
        },
    })
}

pub fn write_to(a: &str, user: &str) -> Answer {
    let have = cards().into_iter().find(|c| c.account == a && c.direct && c.other.as_deref() == Some(user) && c.invite.is_none());
    let room = match have {
        Some(c) => c.id,
        None => wait(find::write_to(a.into(), user.into()))?,
    };
    Ok(key(a, &room).into())
}

pub fn devices(a: &str) -> Answer {
    Ok(wait(find::devices(a.into()))?
        .iter()
        .map(|d| json!({ "id": d.id, "name": d.name, "seen": if d.this { "This phone".to_string() } else if d.seen > 0 { format!("Seen {}", fmt::ago(d.seen)) } else { String::new() }, "this": d.this, "sure": d.sure }))
        .collect::<Vec<_>>()
        .into())
}

/// What was said in any conversation, as far as it's on this phone.
pub fn said(a: &Value) -> Answer {
    let words = tubcal_core::ask::terms(s(a, "words"));
    let most = a["most"].as_u64().unwrap_or(12) as usize;
    let mut talks: Vec<_> = cards().into_iter().filter(|c| c.invite.is_none() && c.moved.is_none()).collect();
    talks.sort_by_key(|c| std::cmp::Reverse(c.at));
    let rooms = talks.iter().map(|c| (c.account.clone(), c.id.clone(), c.name.clone())).collect();
    let l = wait(kept::search(rooms, words.clone(), 0, most));
    Ok(l.iter()
        .map(|x| {
            let k = key(&x.account, &x.room);
            let c = card(&k);
            json!({
                "key": k, "event": x.event, "name": c.as_ref().map(|c| c.name.clone()), "face": c.as_ref().map(|c| show::face(&c.account, c.avatar.as_deref())),
                "crest": c.as_ref().map(|c| show::crest_of(c).to_string()), "who": if x.mine { "You" } else { &x.who }, "when": gather::when(x.at),
                "words": tubcal_core::ask::around(&words, &x.words, 160), "score": x.score,
            })
        })
        .collect::<Vec<_>>()
        .into())
}

pub fn here() -> Option<String> {
    talk::key().or_else(|| room::cards().first().map(|c| key(&c.account, &c.id)))
}

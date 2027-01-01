//! A conversation beside what you're watching: the last things said there, and a
//! line to write in. It's the conversation itself, followed a second time, so what's
//! said here is there too.

use super::gather::said_short;
use super::*;
use crate::matrix::talk::{self as said, Body, Line, Message, Sending};
use crate::matrix::{find, send};
use std::sync::Arc;
use tubcal_core::{Party, PartyLine};

/// How many of the last ones are shown.
const LAST: usize = 80;
/// A run by the same person ends after this many seconds.
const RUN: i64 = 300;

#[derive(Default)]
struct Here {
    key: String,
    /// The conversation's number on the other side; 0 while it opens.
    id: u64,
    lines: Vec<(String, Arc<Line>)>,
    /// The newest you've seen.
    seen: Option<String>,
}

thread_local! {
    static NOW: RefCell<Option<Here>> = const { RefCell::new(None) };
    static LINES: Rc<VecModel<PartyLine>> = Rc::new(VecModel::default());
}

/// A message shows over the picture this long, when the conversation isn't in sight.
const PEEK: std::time::Duration = std::time::Duration::from_secs(5);

fn g() -> Party<'static> {
    tubcal_core::ui().global::<Party>()
}

pub fn init() {
    LINES.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g().set_lines(m.clone().into());
    });
    g().on_say(say);
    g().on_looked(read);
}

pub fn key() -> Option<String> {
    NOW.with(|n| n.borrow().as_ref().map(|h| h.key.clone()))
}

pub fn is(id: u64) -> bool {
    id != 0 && NOW.with(|n| n.borrow().as_ref().is_some_and(|h| h.id == id))
}

pub fn follow(talk: Option<&str>) {
    if key().as_deref() == talk {
        return;
    }
    LINES.with(|m| m.set_vec(vec![]));
    let p = g();
    p.set_unread(0);
    p.set_draft("".into());
    p.set_closed("".into());
    p.set_opening(talk.is_some());
    let Some((key, (account, room))) = talk.and_then(|k| Some((k.to_string(), list::split(k)?))) else {
        NOW.with(|n| *n.borrow_mut() = None);
        engine::go(said::close_beside());
        return;
    };
    NOW.with(|n| *n.borrow_mut() = Some(Here { key: key.clone(), ..Default::default() }));
    let want = key.clone();
    engine::ask(find::may(account.clone(), room.clone()), move |m| {
        if self::key().as_ref() == Some(&want) && !m.write {
            g().set_closed("Only some people can write in this room.".into());
        }
    });
    engine::ask(said::beside(account, room), move |r| {
        if self::key().as_ref() != Some(&key) {
            return;
        }
        g().set_opening(false);
        match r {
            Ok(id) => {
                let lines = NOW.with(|n| {
                    let mut n = n.borrow_mut();
                    let h = n.as_mut()?;
                    h.id = id;
                    Some(talk::early(id))
                });
                if let Some(Some(lines)) = lines {
                    came(lines);
                }
            }
            Err(e) => g().set_closed(ss(e)),
        }
    });
}

pub fn came(lines: Vec<(String, Arc<Line>)>) {
    let last = newest(&lines);
    NOW.with(|n| {
        if let Some(h) = n.borrow_mut().as_mut() {
            if h.seen.is_some() && last.is_some() && last != newest(&h.lines) {
                peek(&h.key, lines.iter().rev().find(|(k, _)| Some(k) == last.as_ref()).map(|l| &*l.1));
            }
            if h.seen.is_none() {
                // what was said before you came isn't news
                h.seen = newest(&lines);
            }
            h.lines = lines;
        }
    });
    redraw();
    read();
}

fn newest(lines: &[(String, Arc<Line>)]) -> Option<String> {
    lines.iter().rev().find(|(_, l)| matches!(&**l, Line::Message(_))).map(|(k, _)| k.clone())
}

/// Somebody said something just now.
fn peek(key: &str, l: Option<&Line>) {
    thread_local! {
        static OVER: slint::Timer = slint::Timer::default();
    }
    let Some(Line::Message(m)) = l else { return };
    if m.mine || m.at < crate::fmt::now() - 60 {
        return;
    }
    g().set_peek(ss(format!("{}: {}", m.name, crate::blocks::cut(&words(key, m).split_whitespace().collect::<Vec<_>>().join(" "), 110))));
    OVER.with(|t| t.start(slint::TimerMode::SingleShot, PEEK, || g().set_peek("".into())));
}

fn words(key: &str, m: &Message) -> String {
    match &m.body {
        Body::Text { words, .. } => match letters::title(key, m) {
            Some(t) => t,
            None => words.text.trim().to_string(),
        },
        Body::Shut { words } | Body::Other(words) => words.clone(),
        _ => said_short(m),
    }
}

pub fn redraw() {
    let Some((key, lines)) = NOW.with(|n| n.borrow().as_ref().map(|h| (h.key.clone(), h.lines.clone()))) else { return };
    let Some((account, _)) = list::split(&key) else { return };
    let mut before: Option<(String, i64)> = None;
    let mut rows = vec![];
    for (k, l) in lines.iter().rev().take(LAST).collect::<Vec<_>>().into_iter().rev() {
        let Line::Message(m) = &**l else { continue };
        if matches!(m.body, Body::Gone) {
            continue;
        }
        let first = before.as_ref().is_none_or(|(who, at)| *who != m.sender || m.at - at > RUN);
        before = Some((m.sender.clone(), m.at));
        let (face_url, face) = list::face(&account, m.avatar.as_deref());
        rows.push(PartyLine {
            key: ss(k),
            who: ss(&m.sender),
            name: ss(&m.name),
            face,
            face_url,
            mine: m.mine,
            first,
            words: ss(crate::blocks::cut(&words(&key, m), 1200)),
            time: ss(fmt::clock_at(m.at)),
            state: match m.state {
                Sending::Sent => 0,
                Sending::Going(_) => 1,
                Sending::Failed(_) => 2,
            },
        });
    }
    LINES.with(|m| sync(m, rows, |a, b| a.key == b.key));
}

/// You've seen them, if they're on the screen; else they're counted.
fn read() {
    let p = g();
    let looking = p.get_looking() && tubcal_core::desk::in_front();
    let Some((id, new)) = NOW.with(|n| {
        let mut n = n.borrow_mut();
        let h = n.as_mut()?;
        let after = h.lines.iter().position(|(k, _)| Some(k) == h.seen.as_ref()).map_or(0, |i| i + 1);
        let new = h.lines[after..].iter().filter(|(_, l)| matches!(&**l, Line::Message(m) if !m.mine)).count();
        if looking {
            h.seen = newest(&h.lines);
        }
        Some((h.id, new))
    }) else {
        return;
    };
    p.set_unread(if looking { 0 } else { new as i32 });
    if looking && new > 0 && id != 0 {
        engine::go(async move {
            if let Ok(t) = said::need(id) {
                let _ = t.read().await;
            }
        });
    }
}

fn say() {
    let p = g();
    let text = p.get_draft().trim().to_string();
    let Some(id) = NOW.with(|n| n.borrow().as_ref().map(|h| h.id)).filter(|i| *i != 0 && !text.is_empty()) else { return };
    p.set_draft("".into());
    let back = text.clone();
    engine::ask(send::text(id, send::Draft { text, names: vec![] }, None), move |r| {
        if let Err(e) = r {
            if g().get_draft().is_empty() {
                g().set_draft(ss(back));
            }
            toast::bad(&e);
        }
    });
}

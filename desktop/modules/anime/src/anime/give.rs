//! What can be sent from where you write in Chat: a title, a character, somebody who
//! made it, your profile, or an invitation to watch together. A sheet over the window
//! finds it, and it goes to the conversation you were in.

use super::cards::{self, Thing};
use super::party;
use crate::api::{Get, api, query};
use crate::images;
use crate::store::ss;
use crate::{Give, GiveRow, pool, ui};
use serde_json::Value;
use slint::{ComponentHandle, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use tubcal_core::post::{self, Talk};

/// What's typed is looked for after a rest this long.
const REST: Duration = Duration::from_millis(350);
/// Of your own list, before anything's typed.
const OWN: usize = 24;

struct S {
    to: Talk,
    found: Vec<Thing>,
    asked: u64,
}

thread_local! {
    static NOW: RefCell<Option<S>> = const { RefCell::new(None) };
    static ROWS: Rc<VecModel<GiveRow>> = Rc::new(VecModel::default());
    static REST_TIMER: slint::Timer = slint::Timer::default();
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

/// There may be a Chat now, or none any more.
pub fn arranged() {
    let (chat, player) = (cards::can(), crate::player::here());
    g().set_can(chat);
    g().set_can_party(chat && player);
    ui_core().set_can(chat && player);
}

fn ui_core() -> tubcal_core::Party<'static> {
    tubcal_core::ui().global::<tubcal_core::Party>()
}

fn g() -> Give<'static> {
    ui().global::<Give>()
}

pub struct Us;

impl post::Giver for Us {
    fn label(&self) -> &'static str {
        "Share from Anime"
    }
    fn give(&self, to: Talk) {
        open(to);
    }
}

pub fn init() {
    post::give(&Us);
    ROWS.with(|m| {
        images::watch_model(m, |r, url, img| r.picture_url == url && {
            r.picture = img.clone();
            true
        });
        g().set_rows(m.clone().into());
    });
    let s = g();
    s.on_share_this(|what| {
        cards::share(match &*what {
            "title" => super::media(super::title::here()).as_ref().and_then(Thing::title),
            "user" => super::profile::thing(),
            "studio" => super::studio::thing(),
            what => super::people::thing(what),
        });
    });
    s.on_watch_this(|| party::ask(super::title::here(), None));
    s.on_close(close);
    s.on_pick_view(|v| {
        g().set_view(v);
        look();
    });
    s.on_search(|| {
        let typed = !g().get_typed().trim().is_empty();
        REST_TIMER.with(|t| t.start(slint::TimerMode::SingleShot, if typed { REST } else { Duration::ZERO }, look));
    });
    s.on_choose(|at| choose(at as usize));
    s.on_turn(|by| {
        let s = g();
        s.set_ep((s.get_ep() + by).clamp(1, s.get_ep_most().max(1)));
    });
    s.on_share(|| {
        if let Some((to, t)) = chosen() {
            let note = g().get_note().trim().to_string();
            close();
            cards::send(&to, &t, &note, false);
        }
    });
    s.on_watch(|| {
        if let Some((to, t)) = chosen() {
            let (note, ep) = (g().get_note().trim().to_string(), i64::from(g().get_ep()));
            close();
            party::begin(&to, t.id, ep, &note, &t);
        }
    });
}

fn open(to: Talk) {
    let s = g();
    s.set_place(ss(&to.name));
    s.set_sealed(to.sealed);
    s.set_view("title".into());
    s.set_typed("".into());
    s.set_note("".into());
    NOW.with(|n| *n.borrow_mut() = Some(S { to, found: vec![], asked: 0 }));
    look();
    // what was typed into before doesn't get what's typed here
    tubcal_core::take_keys();
    s.set_shown(true);
}

pub fn close() {
    g().set_shown(false);
    NOW.with(|n| n.borrow_mut().take());
    tubcal_core::take_keys();
}

fn chosen() -> Option<(Talk, Thing)> {
    let at = usize::try_from(g().get_chosen()).ok()?;
    NOW.with(|n| n.borrow().as_ref().and_then(|s| Some((s.to.clone(), s.found.get(at)?.clone()))))
}

/// What's wanted now: your own list, or what's typed, on AniList.
fn look() {
    let s = g();
    let (view, typed) = (s.get_view().to_string(), s.get_typed().trim().to_string());
    let token = ASKED.with(|a| {
        a.set(a.get() + 1);
        a.get()
    });
    NOW.with(|n| {
        if let Some(n) = n.borrow_mut().as_mut() {
            n.asked = token;
        }
    });
    s.set_busy(false);
    if view == "user" {
        return fill(Thing::me().into_iter().collect(), "Link AniList in Settings to share your profile.");
    }
    if typed.is_empty() {
        let own = if view == "title" { super::watching_now(OWN).iter().filter_map(Thing::title).collect() } else { vec![] };
        return fill(own, if view == "title" { "Search for an anime." } else { "Search for a name." });
    }
    s.set_busy(true);
    let (kind, want) = match view.as_str() {
        "title" => ("titles", "title"),
        "character" => ("characters", "character"),
        _ => ("staff", "staff"),
    };
    pool::interactive(
        move || match kind {
            "titles" => api().get(&format!("/anime/find{}", query(&[("q", &typed)]))),
            _ => api().get(&format!("/anime/people{}", query(&[("kind", kind), ("q", &typed)]))),
        },
        move |r: Result<Value, String>| {
            if NOW.with(|n| n.borrow().as_ref().is_none_or(|n| n.asked != token)) {
                return;
            }
            g().set_busy(false);
            match r {
                Ok(v) if kind == "titles" => {
                    v.list("titles").iter().for_each(super::remember_known);
                    fill(v.list("titles").iter().filter_map(Thing::title).collect(), "Nothing by that name.");
                }
                Ok(v) => fill(v.list("items").iter().filter_map(|p| Thing::of(want, p)).collect(), "Nobody by that name."),
                Err(e) => fill(vec![], &e),
            }
        },
    );
}

fn fill(found: Vec<Thing>, none: &str) {
    let rows = found
        .iter()
        .map(|t| GiveRow { title: ss(&t.name), line: ss(&t.line), picture: images::get(&t.image, images::Size::Thumb), picture_url: ss(&t.image), round: t.kind != "title" })
        .collect::<Vec<_>>();
    let s = g();
    s.set_none(if rows.is_empty() { none } else { "" }.into());
    let any = !rows.is_empty();
    ROWS.with(|m| m.set_vec(rows));
    NOW.with(|n| {
        if let Some(n) = n.borrow_mut().as_mut() {
            n.found = found;
        }
    });
    // a search's first answer is likely the one
    let sure = any && (!s.get_typed().trim().is_empty() || s.get_view() == "user");
    choose(if sure { 0 } else { usize::MAX });
}

fn choose(at: usize) {
    let s = g();
    s.set_chosen(i32::try_from(at).unwrap_or(-1));
    let Some((_, t)) = chosen() else { return s.set_can_watch(false) };
    let can = t.kind == "title" && crate::player::here();
    s.set_can_watch(can);
    if can {
        let (next, most) = episodes(t.id);
        s.set_ep(next as i32);
        s.set_ep_most(most as i32);
    }
}

/// The episode you'd watch next, and the last there can be.
pub fn episodes(id: i64) -> (i64, i64) {
    let Some(m) = super::media(id) else { return (1, 9999) };
    let (_, w, _) = super::watch_for(&m);
    let most = [w.aired, m.i("episodes").unwrap_or(0), super::episodes_of(id).map_or(0, |e| e.iter().filter(|e| !e.key.is_empty()).map(|e| e.number).max().unwrap_or(0))];
    let most = if w.aired > 0 { w.aired.max(most[2]) } else { most.into_iter().max().unwrap_or(0) };
    (w.next_n.max(1), if most > 0 { most } else { 9999 }.max(w.next_n))
}

pub fn shown() -> bool {
    g().get_shown()
}

#[cfg(debug_assertions)]
pub fn drive(rest: &str) {
    use slint::Model;
    let (what, arg) = rest.split_once(' ').unwrap_or((rest, ""));
    let s = g();
    match what {
        "view" => s.invoke_pick_view(arg.into()),
        "type" => {
            s.set_typed(arg.into());
            s.invoke_search();
        }
        "choose" => s.invoke_choose(arg.parse().unwrap_or(0)),
        "note" => s.set_note(arg.into()),
        "turn" => s.invoke_turn(arg.parse().unwrap_or(1)),
        "share" => s.invoke_share(),
        "watch" => s.invoke_watch(),
        "state" => eprintln!("give: {} {} · {}", s.get_view(), s.get_none(), ROWS.with(|m| m.iter().map(|r| r.title.to_string()).collect::<Vec<_>>().join(" | "))),
        _ => eprintln!("give: {rest}?"),
    }
}

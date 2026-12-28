//! Finding people and rooms, and starting conversations.

use super::*;
use crate::matrix::find::{self, Found, Person, Plan};
use crate::{ChatFace, ChatPlace, Choice, Seek};
use std::time::Duration;

#[derive(Default)]
struct State {
    people: Vec<Person>,
    chosen: Vec<Person>,
    places: Vec<Found>,
    from: Option<String>,
    /// Which question the last answer has to be to.
    asked: u64,
}

thread_local! {
    static S: RefCell<State> = RefCell::default();
    static WAIT: slint::Timer = slint::Timer::default();
    static PEOPLE: Rc<VecModel<ChatFace>> = Rc::new(VecModel::default());
    static CHOSEN: Rc<VecModel<ChatFace>> = Rc::new(VecModel::default());
    static PLACES: Rc<VecModel<ChatPlace>> = Rc::new(VecModel::default());
}

fn g() -> Seek<'static> {
    ui().global::<Seek>()
}

fn account() -> String {
    g().get_account().to_string()
}

fn begin(view: &str, title: &str) {
    let g = g();
    let all = vault::accounts();
    let now = account();
    if !all.iter().any(|a| a.id == now) {
        let first = talk::place().map(|p| p.0).or_else(|| all.first().map(|a| a.id.clone())).unwrap_or_default();
        g.set_account(ss(first));
    }
    g.set_accounts(model_rc(all.iter().map(|a| Choice { key: ss(&a.id), label: ss(&a.user), ..Default::default() }).collect()));
    S.with(|s| {
        let asked = s.borrow().asked + 1;
        *s.borrow_mut() = State { asked, ..Default::default() };
    });
    g.set_view(view.into());
    g.set_title(title.into());
    g.set_typed("".into());
    g.set_name("".into());
    g.set_topic("".into());
    g.set_open(false);
    g.set_trouble("".into());
    g.set_note("".into());
    g.set_busy(false);
    g.set_more(false);
    CHOSEN.with(|m| m.set_vec(vec![]));
    PLACES.with(|m| m.set_vec(vec![]));
    PEOPLE.with(|m| m.set_vec(vec![]));
    tubcal_core::take_keys();
    g.set_shown(true);
}

pub fn open(view: &str) {
    if vault::accounts().is_empty() {
        return;
    }
    begin(view, "New conversation");
    search_now();
}

pub fn invite() {
    let Some((a, _)) = talk::place() else { return };
    begin("invite", "Invite people");
    g().set_account(ss(a));
    search_now();
}

/// Every room in a space, whether you're in it or not.
pub fn space(key: &str) {
    let name = ui().global::<Chat>().get_spaces().iter().find(|s| s.id == key).map(|s| s.name.to_string()).unwrap_or_default();
    space_called(key, &name);
}

/// One just joined isn't in the list yet, so its name comes along.
pub fn space_called(key: &str, name: &str) {
    let Some((a, r)) = list::split(key) else { return };
    begin("space", name);
    let g = g();
    g.set_account(ss(&a));
    g.set_busy(true);
    g.set_note("Looking…".into());
    let n = S.with(|s| s.borrow().asked);
    engine::ask(find::inside(a, r), move |res| places_came(n, res.map(|l| (l, None)), false));
}

pub fn close() {
    WAIT.with(|w| w.stop());
    S.with(|s| s.borrow_mut().asked += 1);
    g().set_shown(false);
    tubcal_core::take_keys();
}

/// People you already write to, before you've typed anything.
fn known(a: &str) -> Vec<Person> {
    let mut l: Vec<_> = list::cards().into_iter().filter(|c| c.account == a && c.direct && c.invite.is_none()).collect();
    l.sort_by_key(|c| -c.at);
    l.into_iter().filter_map(|c| Some(Person { id: c.other.clone()?, name: c.name, avatar: c.avatar, ..Default::default() })).take(30).collect()
}

fn people_shown(l: Vec<Person>) {
    let a = account();
    let rows = S.with(|s| {
        let mut s = s.borrow_mut();
        s.people = l;
        s.people.iter().filter(|p| !p.me).map(|p| ChatFace { on: s.chosen.iter().any(|c| c.id == p.id), ..about::face_of(&a, p) }).collect::<Vec<_>>()
    });
    PEOPLE.with(|m| sync(m, rows, |a, b| a.id == b.id));
}

fn chosen_shown() {
    let a = account();
    CHOSEN.with(|m| sync(m, S.with(|s| s.borrow().chosen.iter().map(|p| about::face_of(&a, p)).collect()), |a, b| a.id == b.id));
    let l = S.with(|s| s.borrow().people.clone());
    people_shown(l);
}

fn search_soon() {
    WAIT.with(|w| w.start(slint::TimerMode::SingleShot, Duration::from_millis(320), search_now));
}

fn search_now() {
    let g = g();
    let typed = g.get_typed().trim().to_string();
    let n = S.with(|s| {
        let mut s = s.borrow_mut();
        s.asked += 1;
        s.from = None;
        s.asked
    });
    g.set_trouble("".into());
    if g.get_view() == "rooms" {
        g.set_busy(true);
        g.set_note("Looking…".into());
        PLACES.with(|m| m.set_vec(vec![]));
        S.with(|s| s.borrow_mut().places.clear());
        engine::ask(find::rooms(account(), typed, g.get_server().trim().to_string(), None), move |r| places_came(n, r, false));
        return;
    }
    if typed.is_empty() {
        let l = known(&account());
        g.set_note(if l.is_empty() { "Write somebody's name or Matrix address.".into() } else { "".into() });
        people_shown(l);
        return;
    }
    let mine: Vec<Person> = known(&account()).into_iter().filter(|p| p.name.to_lowercase().contains(&typed.to_lowercase())).collect();
    engine::ask(find::people(account(), typed), move |r| {
        if S.with(|s| s.borrow().asked) != n {
            return;
        }
        let g = ui().global::<Seek>();
        match r {
            Ok(l) => {
                let mut all = mine;
                all.extend(l.into_iter().filter(|p| !p.me));
                let mut seen = std::collections::HashSet::new();
                all.retain(|p| seen.insert(p.id.clone()));
                g.set_note(if all.is_empty() { "Nobody your server knows by that name. A whole address, @name:server, always works.".into() } else { "".into() });
                people_shown(all);
            }
            Err(e) => g.set_trouble(ss(e)),
        }
    });
}

fn place_row(a: &str, f: &Found, busy: bool) -> ChatPlace {
    let (face_url, face) = list::face(a, f.avatar.as_deref());
    let people = if f.members > 0 { fmt::plural_of(f.members as usize, "person", "people") } else { String::new() };
    let what = if f.space { "Space" } else { "" };
    let note: Vec<&str> = [what, people.as_str(), if f.address.starts_with('#') { f.address.as_str() } else { "" }].into_iter().filter(|s| !s.is_empty()).collect();
    ChatPlace {
        address: ss(&f.address),
        name: ss(if f.name.is_empty() { &f.address } else { &f.name }),
        topic: ss(crate::blocks::cut(&f.topic.split_whitespace().collect::<Vec<_>>().join(" "), 180)),
        note: ss(note.join(" · ")),
        face,
        face_url,
        crest: crest::image(&f.id),
        inside: f.inside,
        door: f.door.into(),
        space: f.space,
        busy,
    }
}

fn places_came(n: u64, r: Result<(Vec<Found>, Option<String>), String>, more: bool) {
    if S.with(|s| s.borrow().asked) != n {
        return;
    }
    let g = g();
    g.set_busy(false);
    match r {
        Ok((l, from)) => {
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.from = from;
                if more { s.places.extend(l) } else { s.places = l }
                g.set_more(s.from.is_some());
                g.set_note(if s.places.is_empty() { if g.get_typed().trim().is_empty() { "This server lists no public rooms. Another one may: write its name beside the field.".into() } else { "Nothing by that name on this server.".into() } } else { "".into() });
            });
            draw_places(None);
        }
        Err(e) => {
            g.set_note("".into());
            g.set_trouble(ss(e));
        }
    }
}

fn draw_places(busy: Option<usize>) {
    let a = account();
    let rows = S.with(|s| s.borrow().places.iter().enumerate().map(|(i, f)| place_row(&a, f, busy == Some(i))).collect());
    PLACES.with(|m| sync(m, rows, |a, b| a.address == b.address));
}

/// Opens a conversation once the list has it.
fn arrive(a: &str, room: &str) {
    if g().get_shown() {
        close();
    }
    ui().global::<Chat>().set_find("".into());
    super::open(&list::key(a, room));
}

pub fn write_to(a: String, user: String) {
    let have = list::cards().into_iter().find(|c| c.account == a && c.direct && c.other.as_deref() == Some(user.as_str()) && c.invite.is_none());
    if let Some(c) = have {
        return arrive(&a, &c.id);
    }
    let g = g();
    g.set_busy(true);
    engine::ask(find::write_to(a.clone(), user), move |r| {
        ui().global::<Seek>().set_busy(false);
        match r {
            Ok(room) => arrive(&a, &room),
            Err(e) if ui().global::<Seek>().get_shown() => ui().global::<Seek>().set_trouble(ss(e)),
            Err(e) => toast::bad(&e),
        }
    });
}

/// Follows a link to a room: into it if you're there, else what it is.
pub fn go(address: &str, via: Vec<String>, event: Option<String>) {
    let have = list::cards().into_iter().find(|c| c.id == address || c.alias.as_deref() == Some(address));
    if let Some(c) = have {
        super::open(&list::key(&c.account, &c.id));
        if let Some(e) = event {
            slint::Timer::single_shot(Duration::from_millis(600), move || talk::seek(&e));
        }
        return;
    }
    let a = talk::place().map(|p| p.0).or_else(|| vault::accounts().first().map(|a| a.id.clone())).unwrap_or_default();
    begin("space", "A room");
    let g = g();
    g.set_account(ss(&a));
    g.set_busy(true);
    g.set_note("Looking…".into());
    let n = S.with(|s| s.borrow().asked);
    engine::ask(find::preview(a, address.to_string(), via), move |r| places_came(n, r.map(|f| (vec![f], None)), false));
}

fn join(i: usize) {
    let Some(f) = S.with(|s| s.borrow().places.get(i).cloned()) else { return };
    let a = account();
    if f.inside {
        if f.space {
            return space_called(&list::key(&a, &f.id), &f.name);
        }
        return arrive(&a, &f.id);
    }
    draw_places(Some(i));
    if f.door == "ask" {
        engine::ask(find::knock(a, f.address, f.via), move |r| {
            draw_places(None);
            match r {
                Ok(()) => toast::say("Asked. You're let in once somebody there says yes."),
                Err(e) => ui().global::<Seek>().set_trouble(ss(e)),
            }
        });
        return;
    }
    let (is_space, name) = (f.space, f.name.clone());
    engine::ask(find::join(a.clone(), f.address, f.via), move |r| match r {
        Ok(room) if is_space => space_called(&list::key(&a, &room), &name),
        Ok(room) => arrive(&a, &room),
        Err(e) => {
            draw_places(None);
            ui().global::<Seek>().set_trouble(ss(e));
        }
    });
}

fn make() {
    let g = g();
    if g.get_busy() {
        return;
    }
    let a = account();
    let people: Vec<String> = S.with(|s| s.borrow().chosen.iter().map(|p| p.id.clone()).collect());
    g.set_busy(true);
    g.set_trouble("".into());
    if g.get_view() == "invite" {
        let Some((a, r)) = talk::place() else { return };
        engine::ask(
            async move {
                for p in people {
                    find::invite(a.clone(), r.clone(), p).await?;
                }
                Ok::<_, String>(())
            },
            |r| {
                ui().global::<Seek>().set_busy(false);
                match r {
                    Ok(()) => {
                        close();
                        toast::say("Invited.");
                    }
                    Err(e) => ui().global::<Seek>().set_trouble(ss(e)),
                }
            },
        );
        return;
    }
    let space = ui().global::<Chat>().get_space().to_string();
    let plan = Plan {
        name: g.get_name().trim().to_string(),
        topic: g.get_topic().trim().to_string(),
        people,
        open: g.get_open(),
        space: list::split(&space).filter(|(x, _)| *x == a).map(|(_, r)| r),
    };
    engine::ask(find::create(a.clone(), plan), move |r| {
        ui().global::<Seek>().set_busy(false);
        match r {
            Ok(room) => arrive(&a, &room),
            Err(e) => ui().global::<Seek>().set_trouble(ss(e)),
        }
    });
}

pub fn init() {
    let g = g();
    PEOPLE.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g.set_people(m.clone().into());
    });
    CHOSEN.with(|m| g.set_chosen(m.clone().into()));
    PLACES.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g.set_places(m.clone().into());
    });
    g.on_close(close);
    g.on_pick_view(|k| {
        begin(&k, "New conversation");
        search_now();
    });
    g.on_pick_account(|k| {
        ui().global::<Seek>().set_account(k);
        S.with(|s| s.borrow_mut().chosen.clear());
        chosen_shown();
        search_now();
    });
    g.on_search(search_soon);
    g.on_write_to(|id| write_to(account(), id.to_string()));
    g.on_choose(|id| {
        let added = S.with(|s| {
            let mut s = s.borrow_mut();
            if let Some(at) = s.chosen.iter().position(|c| c.id == id.as_str()) {
                s.chosen.remove(at);
                false
            } else if let Some(p) = s.people.iter().find(|p| p.id == id.as_str()).cloned() {
                s.chosen.push(p);
                true
            } else {
                false
            }
        });
        chosen_shown();
        // the field is ready for the next name
        let g = ui().global::<Seek>();
        if added && !g.get_typed().is_empty() {
            g.set_typed("".into());
            g.invoke_search();
        }
    });
    g.on_make(make);
    g.on_join(|i| join(usize::try_from(i).unwrap_or(usize::MAX)));
    g.on_load_more(|| {
        let g = ui().global::<Seek>();
        let (n, from) = S.with(|s| (s.borrow().asked, s.borrow().from.clone()));
        if from.is_none() || g.get_view() != "rooms" {
            return;
        }
        g.set_busy(true);
        engine::ask(find::rooms(account(), g.get_typed().trim().to_string(), g.get_server().trim().to_string(), from), move |r| places_came(n, r, true));
    });
}

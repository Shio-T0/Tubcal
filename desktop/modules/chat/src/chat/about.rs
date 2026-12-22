//! Beside the conversation: who's in it, how it's set, and what you can do
//! about somebody.

use super::*;
use crate::matrix::find::{self, May, Person};
use crate::matrix::rooms::{Card, Ring};
use crate::matrix::verify;
use crate::{About, ChatFace, Choice};

#[derive(Default)]
struct State {
    people: Vec<Person>,
    person: Option<Person>,
    may: May,
}

thread_local! {
    static A: RefCell<State> = RefCell::default();
    static PEOPLE: Rc<VecModel<ChatFace>> = Rc::new(VecModel::default());
}

fn g() -> About<'static> {
    ui().global::<About>()
}

pub fn face_of(account: &str, p: &Person) -> ChatFace {
    let (face_url, face) = list::face(account, p.avatar.as_deref());
    ChatFace {
        name: ss(&p.name),
        note: ss(&p.id),
        face,
        face_url,
        crest: crest::image(&p.id),
        sure: p.sure.into(),
        role: p.role.into(),
        me: p.me,
        on: false,
        ignored: p.ignored,
        id: ss(&p.id),
    }
}

/// Another conversation is on the page.
pub fn opened() {
    A.with(|a| *a.borrow_mut() = State::default());
    let g = g();
    g.set_person("".into());
    g.set_naming(false);
    g.set_sure_of("".into());
    g.set_loading(true);
    g.set_count(0);
    PEOPLE.with(|p| p.set_vec(vec![]));
}

pub fn card_came(c: &Card) {
    let g = g();
    g.set_topic(ss(&c.topic));
    g.set_address(ss(c.alias.as_deref().filter(|_| !c.direct).unwrap_or("")));
    g.set_ring(talk::ring_word(c.ring).into());
    g.set_pinned(c.favourite);
    let (title, note) = match (c.encrypted, c.public) {
        (true, _) => ("Encrypted", "Only the people in it can read what's written. The servers see who is in it, when they write and how much, but not what."),
        (false, true) => ("Public, not encrypted", "Anyone can join and read, and the servers can too. Write here as you would on a noticeboard."),
        (false, false) => ("Not encrypted", "The servers of the people in it can read what's written. Encryption can be turned on, and then never off."),
    };
    g.set_lock_title(title.into());
    g.set_lock_note(note.into());
    lockable(c.encrypted, c.public);
}

fn lockable(encrypted: bool, public: bool) {
    g().set_may_lock(!encrypted && !public && A.with(|a| a.borrow().may.encrypt));
}

pub fn may_came(m: May) {
    A.with(|a| a.borrow_mut().may = m);
    let g = g();
    g.set_may_name(m.name);
    g.set_may_invite(m.invite);
    if let Some(c) = open_key().and_then(|k| list::card(&k)) {
        lockable(c.encrypted, c.public);
    }
}

pub fn people_came(l: &[Person]) {
    let account = talk::place().map(|p| p.0).unwrap_or_default();
    let g = g();
    g.set_loading(false);
    g.set_count(l.iter().filter(|p| p.role != "Invited").count() as i32);
    // a big room isn't listed to its last face
    PEOPLE.with(|m| sync(m, l.iter().take(200).map(|p| face_of(&account, p)).collect(), |a, b| a.id == b.id));
    A.with(|a| a.borrow_mut().people = l.to_vec());
    let now = g.get_person();
    if let Some(p) = l.iter().find(|p| p.id == now.as_str()) {
        show(p.clone());
    }
}

pub fn again() {
    let Some((account, room)) = talk::place() else { return };
    let want = open_key();
    engine::ask(find::members(account, room), move |r| {
        if let Ok(l) = r
            && open_key() == want
        {
            people_came(&l);
        }
    });
    talk::sure();
}

/// Opens somebody's card.
pub fn person(id: &str) {
    let g = g();
    let p = A.with(|a| a.borrow().people.iter().find(|p| p.id == id).cloned());
    g.set_shown(true);
    show(p.unwrap_or_else(|| Person { id: id.into(), name: crate::matrix::rooms::person(None, id), ..Default::default() }));
}

fn show(p: Person) {
    let g = g();
    let account = talk::place().map(|p| p.0).unwrap_or_default();
    let (me, may) = (p.me, A.with(|a| a.borrow().may));
    g.set_card_note(
        match p.sure {
            _ if me => "This is you.",
            "yes" => "You've checked that it's really them.",
            "changed" => "You had checked them, and since then their identity or yours is new. If it isn't yours, ask them why, another way than here.",
            _ => "Not checked yet. Encryption works all the same; checking makes sure nobody stands in between.",
        }
        .into(),
    );
    let mut card = face_of(&account, &p);
    if card.face.size().width == 0 && !card.face_url.is_empty() {
        let id = card.id.clone();
        images::when(&card.face_url, images::Size::Face, move |i| {
            let g = ui().global::<About>();
            let mut c = g.get_card();
            if c.id == id {
                c.face = i;
                g.set_card(c);
            }
        });
    }
    card.on = true;
    if g.get_person() != card.id {
        g.set_sure_of("".into());
    }
    g.set_person(card.id.clone());
    g.set_card(card);
    g.set_may_remove(may.remove && !me && p.role != "Admin" && open_key().and_then(|k| list::card(&k)).is_some_and(|c| !c.direct));
    A.with(|a| a.borrow_mut().person = Some(p));
}

/// The list's menu asked to leave: the second press is here.
pub fn ask_leave() {
    let g = g();
    g.set_person("".into());
    g.set_shown(true);
    g.set_sure_of("leave".into());
}

fn told(r: Result<(), String>) {
    match r {
        Ok(()) => again(),
        Err(e) => toast::bad(&e),
    }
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
    let c = |k: &str, l: &str| Choice { key: k.into(), label: l.into(), ..Default::default() };
    g.set_rings(model_rc(vec![c("all", "Every message"), c("mentions", "Messages that name you"), c("never", "Nothing")]));
    g.on_toggle(|| {
        let g = ui().global::<About>();
        g.set_sure_of("".into());
        if g.get_shown() && !g.get_person().is_empty() {
            g.set_person("".into());
        }
        g.set_shown(!g.get_shown());
    });
    g.on_pick(|id| person(&id));
    g.on_back(|| ui().global::<About>().set_person("".into()));
    g.on_set_ring(|k| {
        let Some((a, r)) = talk::place() else { return };
        ui().global::<About>().set_ring(k.clone());
        let how = match k.as_str() {
            "never" => Ring::Never,
            "mentions" => Ring::Mentions,
            _ => Ring::All,
        };
        engine::ask(find::ring(a, r, how), told);
    });
    g.on_pin(|| {
        if let Some(k) = open_key() {
            ui().global::<Chat>().invoke_act(ss(k), "pin".into());
        }
    });
    g.on_save_name(|| {
        let g = ui().global::<About>();
        let Some((a, r)) = talk::place() else { return };
        let (n, t) = (g.get_new_name().trim().to_string(), g.get_new_topic().trim().to_string());
        if n.is_empty() {
            return;
        }
        g.set_naming(false);
        engine::ask(find::rename(a, r, n, t), told);
    });
    g.on_invite(seek::invite);
    g.on_lock(|| {
        let Some((a, r)) = talk::place() else { return };
        ui().global::<About>().set_sure_of("".into());
        engine::ask(find::encrypt(a, r), told);
    });
    g.on_leave(|| {
        let Some((a, r)) = talk::place() else { return };
        ui().global::<About>().set_sure_of("".into());
        ui().global::<About>().set_shown(false);
        nav::replace("chat");
        engine::ask(find::leave(a, r), |r| match r {
            Ok(()) => toast::say("You left."),
            Err(e) => toast::bad(&e),
        });
    });
    g.on_write_to(|id| {
        if let Some((a, _)) = talk::place() {
            seek::write_to(a, id.to_string());
        }
    });
    g.on_verify(|id| {
        if let Some((a, _)) = talk::place() {
            proof::person(&a, &id);
        }
    });
    g.on_go_on(|id| {
        let Some((a, _)) = talk::place() else { return };
        engine::ask(verify::go_on(a, id.to_string()), told);
    });
    g.on_ignore(|id, on| {
        let Some((a, _)) = talk::place() else { return };
        ui().global::<About>().set_sure_of("".into());
        engine::ask(find::ignore(a, id.to_string(), on), told);
    });
    g.on_remove(|id| {
        let Some((a, r)) = talk::place() else { return };
        ui().global::<About>().set_person("".into());
        engine::ask(find::remove(a, r, id.to_string()), told);
    });
    g.on_copy(|t| {
        tubcal_core::actions::copy(&t);
        toast::say("Copied.");
    });
}

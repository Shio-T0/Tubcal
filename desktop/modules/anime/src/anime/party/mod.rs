//! A watch party: an episode several people see at the same time, each in their own
//! player. One invites in a conversation (`begin`), whoever accepts is told how it
//! stands from device to device (`post::Whisper`), and from then on what any of them
//! does is done for all. It's over the whole room: the episode can be changed from any
//! page, and the party goes on until you leave it.
//!
//! `together` has the rules. Here they meet the player (`Lead`, asked before it does
//! anything), the conversation and the window (the `Party` global).

mod clock;
mod together;

use super::cards::{self, MARK, Thing, names};
use super::give;
use crate::api::{Get, api};
use crate::images;
use crate::player::{self, Ask};
use crate::store::ss;
use crate::{Player, fmt, local, pool, store, toast};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};
use together::{Out, Seen, Status, Together, Why};
use tubcal_core::post::{self, Card, Device, Dial, Letter, Parcel, Press, Talk, Whisper};
use tubcal_core::{Party, PartyFace, desk};

/// Nobody answers for this long: it's over.
const ANSWER: i64 = 12_000;
/// An invitation isn't good for longer, in seconds.
const OLD: i64 = 12 * 3600;
/// What somebody did is shown this long.
const NEWS: i64 = 3_000;
const TICK: Duration = Duration::from_millis(100);
/// The party you were in, in case Tubcal ends before you leave it.
const LEFT: &str = "watch_party";

struct Live {
    id: String,
    talk: String,
    place: String,
    me: Device,
    t: Together,
    /// The show, as it's called until its page is known.
    thing: Thing,
    since: i64,
    /// Something's being said, and there's more to say.
    busy: bool,
    again: bool,
    /// Somebody else has been in it.
    begun: bool,
    /// The episode's been on, and the player stays as large as you left it.
    shown: bool,
    news: String,
    news_until: i64,
    /// Changes with every episode that's opened.
    load: u64,
}

/// What's known of a party from the conversation.
#[derive(Default)]
struct Known {
    /// Who's in it, by device.
    people: BTreeMap<(String, String), String>,
    /// Somebody accepted.
    begun: bool,
    over: bool,
}

thread_local! {
    static NOW: RefCell<Option<Live>> = const { RefCell::new(None) };
    static TIMER: slint::Timer = slint::Timer::default();
    /// The party itself works the player.
    static OWN: Cell<bool> = const { Cell::new(false) };
    static KNOWN: RefCell<HashMap<String, Known>> = RefCell::default();
    static LOOKED: RefCell<HashSet<String>> = RefCell::default();
    static FACES: Rc<VecModel<PartyFace>> = Rc::new(VecModel::default());
}

fn g() -> Party<'static> {
    tubcal_core::ui().global::<Party>()
}

fn with<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    NOW.with(|n| n.borrow_mut().as_mut().map(f))
}

/// Milliseconds, as the clock had it when Tubcal started and even from there.
fn time() -> i64 {
    thread_local! {
        static START: (Instant, i64) = (Instant::now(), chrono::Utc::now().timestamp_millis());
    }
    START.with(|(at, ms)| ms + at.elapsed().as_millis() as i64)
}

fn key(d: &Device) -> String {
    format!("{} {}", d.who, d.device)
}

fn device(key: &str) -> Option<Device> {
    key.split_once(' ').map(|(who, device)| Device { who: who.into(), device: device.into() })
}

pub fn init() {
    FACES.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g().set_people(m.clone().into());
    });
    player::lead(Some(&Lead));
    let p = g();
    p.on_leave(leave);
    p.on_back(back);
    p.on_go_on(|| {
        with(|l| l.t.go_on(time()));
        tick();
    });
    p.on_open_talk(|| {
        if let (Some(talk), Some(c)) = (with(|l| l.talk.clone()), post::carrier()) {
            player::minimize();
            c.open(&talk);
        }
    });
    p.on_start(|| {
        if let Some((show, ep)) = player::current_id().as_deref().and_then(episode) {
            ask(show, Some(ep));
        }
    });
}

/// An episode's id, as the player has it: "anime:<show>:<n>".
fn episode(id: &str) -> Option<(i64, i64)> {
    let (show, n) = id.strip_prefix("anime:")?.split_once(':')?;
    Some((show.parse().ok()?, n.parse().ok()?))
}

pub fn on() -> bool {
    NOW.with(|n| n.borrow().is_some())
}

/// Somebody else is in it, and you're watching with them.
pub fn together() -> bool {
    with(|l| !l.t.alone() && !l.t.joining && !l.t.away()).unwrap_or(false)
}

// ── beginning ────────────────────────────────────────────────────────────────

fn free() -> bool {
    if on() {
        toast::say("You’re already in a watch party. Leave it first.");
        return false;
    }
    if !player::here() {
        toast::bad("The player isn’t installed.");
        return false;
    }
    true
}

/// Invite people to a title, and ask whom. `ep`: the one that's on.
pub fn ask(show: i64, ep: Option<i64>) {
    let Some(t) = super::media(show).as_ref().and_then(Thing::title) else { return };
    let Some(c) = cards::chat().filter(|_| free()) else { return };
    let (next, most) = give::episodes(show);
    let small = player::expanded();
    if small {
        // the sheet is under the picture
        player::minimize();
    }
    let value = ep.unwrap_or(next);
    c.pick(Parcel {
        heading: "Start a watch party".into(),
        button: "Invite".into(),
        card: t.card(),
        sealed: true,
        dial: Some(Dial { label: "Episode".into(), value, least: 1, most: most.max(value) }),
        send: Box::new(move |to, note, ep| {
            begin(to, show, ep, note, &t);
            if small && player::current_id().is_some() {
                crate::ui().global::<Player>().set_expanded(true);
            }
        }),
    });
}

/// The invitation goes out, and you wait for somebody to accept.
pub fn begin(to: &Talk, show: i64, ep: i64, note: &str, t: &Thing) {
    let Some(c) = cards::chat().filter(|_| free()) else { return };
    let Some(me) = c.me(&to.talk) else { return toast::bad("Chat isn’t connected yet. Try again in a moment.") };
    let mut raw = [0u8; 16];
    if getrandom::fill(&mut raw).is_err() {
        return toast::bad("The invitation couldn’t be made.");
    }
    let id: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let body = json!({ MARK: 1, "kind": "party", "told": true, "party": id, "device": me.device, "id": show, "ep": ep, "title": t.name, "image": t.image, "note": note });
    let said = format!("Watch {} with me, from episode {ep}. To join, open this message in Tubcal.\nhttps://anilist.co/anime/{show}", t.name);
    let words = if note.is_empty() { said } else { format!("{note}\n\n{said}") };
    open(Live::new(id.clone(), to, me.clone(), t.clone(), Together::new(key(&me), show, ep)));
    c.share(
        &to.talk,
        body,
        Some(words),
        true,
        Box::new(move |r| match r {
            Ok(()) => {}
            Err(e) => {
                if with(|l| l.id == id && l.t.alone()) == Some(true) {
                    end(None);
                }
                toast::bad(&e);
            }
        }),
    );
}

impl Live {
    fn new(id: String, to: &Talk, me: Device, thing: Thing, t: Together) -> Self {
        Live { id, talk: to.talk.clone(), place: to.name.clone(), me, t, thing, since: time(), busy: false, again: false, begun: false, shown: false, news: String::new(), news_until: 0, load: 0 }
    }
}

fn open(l: Live) {
    local::set(LEFT, json!({ "id": l.id, "talk": l.talk }));
    let joining = l.t.joining;
    NOW.with(|n| *n.borrow_mut() = Some(l));
    if joining {
        run(true);
    }
    show();
    post::changed();
}

fn run(on: bool) {
    TIMER.with(|t| match on {
        true if t.running() => {}
        true => t.start(slint::TimerMode::Repeated, TICK, tick),
        false => t.stop(),
    });
}

/// Go to a party somebody invited you to.
fn join(l: &Letter) {
    let Some(i) = Invitation::read(l) else { return };
    let Some(c) = cards::chat().filter(|_| free()) else { return };
    let (Some(me), Some(to)) = (c.me(&l.talk), cards::to(&l.talk)) else { return toast::bad("Chat isn’t connected yet. Try again in a moment.") };
    let there = KNOWN.with(|k| k.borrow().get(&i.party).map(|k| k.people.keys().cloned().collect::<Vec<_>>()).unwrap_or_default());
    let there = there.into_iter().chain([(l.who.clone(), i.device.clone())]).map(|(who, device)| key(&Device { who, device }));
    let t = Together::join(key(&me), there, time());
    open(Live::new(i.party, &to, me, i.thing, t));
    tick();
}

// ── ending ───────────────────────────────────────────────────────────────────

pub fn leave() {
    let Some((talk, id, to, me, joining)) = with(|l| (l.talk.clone(), l.id.clone(), l.t.to(time()), l.me.clone(), l.t.joining)) else { return };
    if let Some(c) = post::carrier() {
        let to: Vec<Device> = to.iter().filter_map(|k| device(k)).collect();
        if !to.is_empty() {
            c.whisper(&talk, to, json!({ MARK: 1, "party": id, "kind": "bye" }), Box::new(|_| {}));
        }
        if !joining {
            tell(&talk, &id, &me.device, "out", true);
        }
    }
    end(None);
}

/// Over, here.
fn end(why: Option<&str>) {
    let Some(l) = NOW.with(|n| n.borrow_mut().take()) else { return };
    run(false);
    KNOWN.with(|k| {
        if let Some(k) = k.borrow_mut().get_mut(&l.id) {
            k.people.remove(&(l.me.who.clone(), l.me.device.clone()));
        }
    });
    if l.t.joining {
        // nothing was written there that you came
        local::set(LEFT, Value::Null);
    }
    // what you were watching goes on, by your own speed. Before anybody came it was yours
    // alone, paused or not
    let waited = !l.t.alone() && (l.t.state.held || l.t.state.at > time());
    if watches(&l.t.state) && waited && l.t.state.run && !l.t.away() {
        player::hold(false);
    }
    player::pace(None, 1.0);
    if let Some(c) = post::carrier() {
        c.beside(None);
    }
    if let Some(w) = why {
        toast::say(w);
    }
    show();
    post::changed();
}

/// So the card in the conversation says who's there. Nobody sees it as a message.
fn tell(talk: &str, id: &str, device: &str, kind: &str, last: bool) {
    let Some(c) = post::carrier() else { return };
    let party = id.to_string();
    c.share(
        talk,
        json!({ MARK: 1, "kind": kind, "party": id, "device": device }),
        None,
        true,
        Box::new(move |r| {
            if last && r.is_ok() && local::get(LEFT).s("id") == party && !on() {
                local::set(LEFT, Value::Null);
            }
        }),
    );
}

/// Once a minute: a party Tubcal ended in the middle of is left now.
pub fn minute() {
    let left = local::get(LEFT);
    if on() || left.s("id").is_empty() {
        return;
    }
    let Some(c) = post::carrier() else { return };
    if c.trouble().is_none()
        && let Some(me) = c.me(left.s("talk"))
    {
        tell(left.s("talk"), left.s("id"), &me.device, "out", true);
    }
}

// ── what's said ──────────────────────────────────────────────────────────────

pub fn whispered(w: Whisper) {
    let now = time() - w.came.elapsed().as_millis() as i64;
    let outs = with(|l| (w.body.s("party") == l.id && w.talk == l.talk).then(|| l.t.hear(&key(&w.from), &w.name, &w.face, &w.body, now)));
    let Some(Some(outs)) = outs else { return };
    run(true);
    enact(outs);
    joined();
    tick();
}

/// The party let you in, or somebody came to yours: the conversation goes beside it.
fn joined() {
    let new = with(|l| (!l.t.joining && !l.t.alone() && !std::mem::replace(&mut l.begun, true)).then(|| (l.talk.clone(), l.id.clone(), l.me.device.clone())));
    let Some(Some((talk, id, device))) = new else { return };
    tell(&talk, &id, &device, "in", false);
    if let Some(c) = post::carrier() {
        c.beside(Some(&talk));
    }
    post::changed();
}

/// Everybody hears how things are here. One at a time: what changes meanwhile is
/// said after it.
fn speak() {
    let said = with(|l| {
        if l.busy {
            l.again = true;
            return None;
        }
        let now = time();
        let to: Vec<Device> = l.t.to(now).iter().filter_map(|k| device(k)).collect();
        if to.is_empty() {
            return None;
        }
        l.busy = true;
        let mut v = l.t.say(now);
        v[MARK] = json!(1);
        v["party"] = json!(l.id);
        Some((l.id.clone(), l.talk.clone(), to, v))
    });
    let (Some(Some((id, talk, to, v))), Some(c)) = (said, post::carrier()) else { return };
    c.whisper(
        &talk,
        to,
        v,
        Box::new(move |r| {
            let again = with(|l| {
                l.id == id && {
                    l.busy = false;
                    std::mem::take(&mut l.again)
                }
            });
            if let Err(e) = r {
                eprintln!("party: {e}");
            }
            if again == Some(true) {
                speak();
            }
        }),
    );
}

// ── the player ───────────────────────────────────────────────────────────────

fn seen() -> Option<Seen> {
    let n = player::now()?;
    let (show, ep) = episode(&n.id)?;
    Some(Seen { show, ep, pos: n.pos, dur: n.dur, paused: n.paused, loading: n.loading, buffering: n.buffering, ahead: n.ahead, ended: n.ended, failed: !n.error.is_empty() })
}

/// The player has the party's episode in it.
fn watches(s: &together::State) -> bool {
    player::current_id().as_deref().and_then(episode) == Some((s.show, s.ep))
}

/// The party does it, so it isn't asked.
fn own(f: impl FnOnce()) {
    let was = OWN.with(|o| o.replace(true));
    f();
    OWN.with(|o| o.set(was));
}

fn tick() {
    let now = time();
    let seen = seen();
    let Some((outs, late)) = with(|l| (l.t.tick(seen.as_ref(), now), l.t.joining && now - l.since > ANSWER)) else { return };
    if late {
        if let Some(id) = with(|l| l.id.clone()) {
            KNOWN.with(|k| k.borrow_mut().entry(id).or_default().over = true);
        }
        return end(Some("That watch party has ended."));
    }
    enact(outs);
    show();
}

fn enact(outs: Vec<Out>) {
    for o in outs {
        match o {
            Out::Say => speak(),
            Out::Load(_) => load(),
            Out::Hold(on) => player::hold(on),
            Out::GoTo(t) => player::go_to(t),
            Out::Pace(speed, nudge) => player::pace(Some(speed), nudge),
            Out::Came(name) => news(format!("{name} joined"), true),
            Out::Left(name) => news(format!("{name} left"), true),
            Out::Did(who, why) => did(&who, why),
            Out::Begins => begins(),
            Out::Alone => alone(),
        }
    }
}

/// Somebody accepted. It starts with what you invited them to, or from where you are
/// by now in the same show.
fn begins() {
    let now = time();
    let seen = seen();
    let what = with(|l| {
        let s = &l.t.state;
        let on = seen.filter(|p| p.show == s.show && !p.ended && !p.failed);
        let (show, ep, pos) = on.map_or((s.show, s.ep, 0.0), |p| (p.show, p.ep, p.pos));
        l.t.open(show, ep, pos, Why::Start, now);
        (l.t.peers.values().map(|p| p.name.clone()).collect::<Vec<_>>(), line(l))
    });
    if let Some((who, line)) = what
        && !desk::in_front()
    {
        desk::notice("", &format!("{} joined your watch party", names(&who)), &format!("{line} is starting."));
    }
}

fn alone() {
    let (run, here) = with(|l| (l.t.state.run && !l.t.away(), watches(&l.t.state))).unwrap_or_default();
    player::pace(None, 1.0);
    if run && here {
        player::hold(false);
    }
    if with(|l| l.t.joining) == Some(true) {
        end(Some("That watch party has ended."));
    }
}

/// Opens the party's episode here. Its title and its episodes may have to be asked for
/// first.
fn load() {
    let Some((show, ep, token)) = with(|l| {
        l.load += 1;
        (l.t.state.show, l.t.state.ep, l.load)
    }) else {
        return;
    };
    // an answer from before, without this one in it, isn't taken for the last word
    super::forget_episodes_without(show, ep);
    with_title(show, move || {
        super::with_episodes(show, move |_| {
            let now = time();
            let Some((pos, held, speed, small)) = with(|l| (l.load == token && !l.t.away()).then(|| (l.t.opens_at(now), !l.t.state.moving(), l.t.state.speed, l.shown && !player::expanded()))).flatten() else { return };
            match super::item_for(show, ep) {
                Some(item) => {
                    with(|l| l.shown = true);
                    player::pace(Some(speed), 1.0);
                    player::hold(held);
                    own(|| player::play(item, Some(pos)));
                    if small {
                        player::minimize();
                    }
                }
                None => {
                    with(|l| l.t.lost());
                    toast::bad(&format!("No source has episode {ep} for you. The others can go on watching."));
                }
            }
            tick();
        });
    });
}

fn with_title(show: i64, then: impl FnOnce() + 'static) {
    if super::media(show).is_some_and(|m| !m.s("format").is_empty()) {
        return then();
    }
    pool::interactive(
        move || api().get(&format!("/anime/media/{show}")),
        move |r| {
            if let Ok(m) = r {
                super::remember_media(&m);
            }
            then();
        },
    );
}

/// The player asks before it does what you said.
struct Lead;

impl player::Leader for Lead {
    fn asked(&self, what: Ask) -> bool {
        if OWN.with(Cell::get) || !with(|l| !l.t.alone() && !l.t.joining).unwrap_or(false) {
            return false;
        }
        let taken = asked(what);
        tick();
        taken
    }
}

fn asked(what: Ask) -> bool {
    let now = time();
    let seen = seen();
    if let Ask::Play(item, at) = &what {
        return play(item, *at, now);
    }
    with(|l| {
        let t = &mut l.t;
        let here = seen.as_ref().is_some_and(|p| (p.show, p.ep) == (t.state.show, t.state.ep));
        if t.away() {
            // what else you have on is your own
            return here
                && match what {
                    Ask::Toggle | Ask::Go | Ask::To(_) | Ask::Again => {
                        t.back();
                        true
                    }
                    Ask::Close => true,
                    _ => false,
                };
        }
        match what {
            Ask::Toggle if t.state.run => t.pause(seen.map(|p| p.pos), now),
            Ask::Toggle => t.play(now),
            Ask::Pause if t.state.run => t.pause(seen.map(|p| p.pos), now),
            Ask::Go if !t.state.run => t.play(now),
            Ask::To(to) => t.seek(to, now),
            Ask::Speed(s) => t.speed(s, now),
            Ask::Again => {
                let (show, ep) = (t.state.show, t.state.ep);
                t.open(show, ep, 0.0, Why::Episode, now);
            }
            Ask::Hush => {
                t.leave_it();
                return false;
            }
            Ask::Pause | Ask::Go | Ask::Close | Ask::Play(..) => {}
        }
        true
    })
    .unwrap_or(false)
        && {
            if g().get_others() && matches!(what, Ask::Close) {
                player::minimize();
                toast::say("The others are still watching. To close it, leave the party.");
            }
            true
        }
}

/// Something is to play: for everyone if it's an episode, just here if it isn't.
fn play(item: &Value, at: Option<f64>, now: i64) -> bool {
    let id = item.s("id");
    let Some((show, ep)) = episode(id) else {
        let was = with(|l| {
            let was = !l.t.away();
            l.shown = false;
            l.t.leave_it();
            was
        });
        if was == Some(true) {
            player::pace(None, 1.0);
            toast::say("The party goes on without you. “Return” brings you back.");
        }
        return false;
    };
    let on = watches_now(show, ep);
    let other = on && item.at("extra").s("stream_key") != super::watching::stream_key();
    with(|l| {
        let t = &mut l.t;
        if (t.state.show, t.state.ep) != (show, ep) {
            // the next one is from its beginning, wherever one of you once stopped in it
            let next = (show, ep) == (t.state.show, t.state.ep + 1);
            t.open(show, ep, at.unwrap_or_else(|| if next { 0.0 } else { store::resume_at(id) }), Why::Episode, now);
            return true;
        }
        if t.away() {
            t.back();
            return true;
        }
        if other {
            // in the other language: that's only yours
            t.reloads();
            return false;
        }
        match at {
            Some(to) if on => t.seek(to, now),
            _ => {}
        }
        if on {
            crate::ui().global::<Player>().set_expanded(true);
        }
        true
    })
    .unwrap_or(false)
}

fn watches_now(show: i64, ep: i64) -> bool {
    player::current_id().as_deref().and_then(episode) == Some((show, ep))
}

/// Where an episode that's opened again should start, to be with the others.
pub fn opens_at() -> Option<f64> {
    with(|l| l.t.opens_at(time())).filter(|_| together())
}

/// "Stay" at the end of an episode: nobody goes to the next one.
pub fn stays() {
    if together() {
        with(|l| l.t.pause(None, time()));
        tick();
    }
}

fn back() {
    with(|l| l.t.back());
    if with(|l| watches(&l.t.state)) == Some(true) {
        crate::ui().global::<Player>().set_expanded(true);
    } else {
        with(|l| l.shown = false);
    }
    tick();
}

// ── what's shown ─────────────────────────────────────────────────────────────

fn news(words: String, loud: bool) {
    with(|l| {
        l.news = words.clone();
        l.news_until = time() + NEWS;
    });
    if loud && !player::expanded() {
        toast::say(&words);
    }
}

fn did(who: &str, why: Why) {
    let who = if who.is_empty() { "Somebody" } else { who };
    let Some((pos, speed, line, away)) = with(|l| (l.t.state.pos, l.t.state.speed, line(l), l.t.away())) else { return };
    if away {
        return;
    }
    match why {
        Why::Pause => {
            super::watching::stop_countdown();
            news(format!("{who} paused"), false);
        }
        Why::Play => news(format!("{who} pressed play"), false),
        Why::Seek => news(format!("{who} went to {}", fmt::length(pos.max(1.0))), false),
        Why::Speed => news(format!("{who} set the speed to {speed}×"), false),
        Why::Episode => news(format!("{who} put on {line}"), true),
        Why::Start | Why::Stall | Why::Go => {}
    }
}

/// "Frieren · Episode 4"
fn line(l: &Live) -> String {
    let (show, ep) = (l.t.state.show, l.t.state.ep);
    let known = super::media(show).map(|m| m.s("title").to_string()).filter(|t| !t.is_empty());
    let name = known.or_else(|| (l.thing.id == show || show == 0).then(|| l.thing.name.clone())).unwrap_or_else(|| "An anime".into());
    if ep > 0 { format!("{name} · Episode {ep}") } else { name }
}

fn show() {
    let p = g();
    let now = time();
    let Some(changed) = with(|l| {
        let t = &l.t;
        let s = &t.state;
        let (alone, here) = (t.alone(), watches(s) && !t.away());
        let who: Vec<String> = t.peers.values().map(|p| p.name.clone()).collect();
        let waits = t.waits_for(now);
        let slow = names(&waits);
        p.set_waiting(alone && !t.joining);
        p.set_joining(t.joining);
        p.set_others(!alone && !t.joining);
        p.set_begun(l.begun);
        p.set_away(t.away() && !alone);
        p.set_showing(here && !t.joining);
        p.set_place(ss(&l.place));
        let who_now = ss(names(&who));
        let what = ss(line(l));
        let changed = p.get_with() != who_now || p.get_line() != what;
        p.set_with(who_now);
        p.set_line(what);
        let hold = if slow.is_empty() || t.away() { String::new() } else { format!("Waiting for {slow}") };
        p.set_can_go_on(t.can_go_on(now));
        p.set_state(ss(match () {
            _ if t.joining => "Joining…".to_string(),
            _ if alone && l.begun => "Nobody else is here now".to_string(),
            _ if alone => "Waiting for someone to accept".to_string(),
            _ if t.status == Status::Lost => "It can’t be played here".to_string(),
            _ if t.away() => format!("{} {} {}", names(&who), if who.len() == 1 { "is at" } else { "are at" }, fmt::length(s.pos_at(now).max(1.0))),
            _ if !hold.is_empty() => hold.clone(),
            _ if !s.run => "Paused".to_string(),
            _ if t.status != Status::Ready => "Loading…".to_string(),
            _ => "Watching".to_string(),
        }));
        p.set_hold(ss(hold));
        p.set_news(if now < l.news_until { ss(&l.news) } else { "".into() });
        let mut faces = vec![PartyFace { who: ss(&l.me.who), name: "You".into(), note: ss(if alone { "" } else { note(t.status, &l.t, None) }), away: t.away(), ..Default::default() }];
        for (k, f) in &t.peers {
            faces.push(PartyFace {
                who: ss(k.split(' ').next().unwrap_or_default()),
                name: ss(&f.name),
                face: images::get(&f.face, images::Size::Face),
                face_url: ss(&f.face),
                note: ss(note(f.status, t, Some(k))),
                waits: waits.contains(&f.name),
                away: f.status == Status::Away,
            });
        }
        FACES.with(|m| {
            if m.iter().ne(faces.iter().cloned()) {
                m.set_vec(faces);
            }
        });
        changed
    }) else {
        if p.get_on() {
            for f in [Party::set_waiting, Party::set_joining, Party::set_others, Party::set_away, Party::set_showing, Party::set_can_go_on] {
                f(&p, false);
            }
            for f in [Party::set_hold, Party::set_news, Party::set_with, Party::set_state] {
                f(&p, "".into());
            }
            FACES.with(|m| m.set_vec(vec![]));
            p.set_on(false);
        }
        return;
    };
    p.set_on(true);
    if changed {
        post::changed();
    }
}

fn note(s: Status, t: &Together, k: Option<&String>) -> &'static str {
    match s {
        Status::Loading if t.state.held || k.is_none() => "Loading",
        Status::Catching => "Catching up",
        Status::Away => "Watching something else",
        Status::Lost => "Can’t play it",
        _ => "",
    }
}

// ── in the conversation ──────────────────────────────────────────────────────

struct Invitation {
    party: String,
    device: String,
    ep: i64,
    thing: Thing,
}

fn party_id(b: &Value) -> Option<String> {
    Some(b.s("party")).filter(|p| p.len() == 32 && p.bytes().all(|b| b.is_ascii_hexdigit())).map(String::from)
}

impl Invitation {
    fn read(l: &Letter) -> Option<Self> {
        let b = &l.body;
        // one that came in the clear could be from anybody
        if b.s("kind") != "party" || !l.sealed {
            return None;
        }
        let thing = Thing { kind: "title".into(), id: cards::id(b.i("id"))?, name: cards::words(b.s("title"), 200)?, image: cards::picture(b.s("image")), line: String::new() };
        Some(Invitation { party: party_id(b)?, device: cards::words(b.s("device"), 200)?, ep: b.i("ep").filter(|n| (1..100_000).contains(n))?, thing })
    }
}

/// Who came and who left, as it's written in the conversation.
pub fn letter(l: &Letter) {
    let (Some(party), true) = (party_id(&l.body), l.sealed) else { return };
    let Some(device) = cards::words(l.body.s("device"), 200) else { return };
    KNOWN.with(|k| {
        let mut all = k.borrow_mut();
        let k = all.entry(party).or_default();
        let at = (l.who.clone(), device);
        k.begun |= l.body.s("kind") == "in";
        match l.body.s("kind") {
            "party" | "in" => {
                k.people.insert(at, if l.mine { "You".into() } else { l.name.clone() });
            }
            "out" => {
                k.people.remove(&at);
            }
            _ => {}
        }
    });
    post::changed();
}

pub fn card(l: &Letter) -> Option<Card> {
    let i = Invitation::read(l)?;
    let mut c = Card { kind: "Watch party".into(), picture: i.thing.image.clone(), title: i.thing.name.clone(), line: format!("Episode {}", i.ep), ..Default::default() };
    c.note = l.body.s("note").trim().chars().take(4000).collect();
    let button = |key: &str, label: &str, main| Press { key: key.into(), label: label.into(), main };
    let here = NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref().filter(|n| n.id == i.party)?;
        let now = ((n.t.state.show, n.t.state.ep) != (i.thing.id, i.ep) && n.t.state.ep > 0).then(|| line(n));
        Some((n.t.joining, n.t.peers.values().map(|p| p.name.clone()).collect::<Vec<_>>(), n.begun, now))
    });
    if let Some((joining, who, begun, now)) = here {
        if let Some(now) = now {
            c.line = format!("Now {now}");
        }
        c.live = true;
        c.state = match (joining, who.is_empty()) {
            (true, _) => "Joining…".into(),
            (_, true) if begun => "Nobody else is here now".into(),
            (_, true) => "Waiting for someone to accept".into(),
            _ => format!("Watching with {}", names(&who)),
        };
        if !who.is_empty() {
            c.buttons.push(button("show", "Show", true));
        }
        c.buttons.push(button("leave", if who.is_empty() { "Cancel" } else { "Leave" }, false));
        return Some(c);
    }
    let known = KNOWN.with(|k| k.borrow().get(&i.party).map(|k| (k.people.values().cloned().collect::<Vec<_>>(), k.begun, k.over)));
    let old = fmt::now() - l.at > OLD;
    if known.is_none() && !old && LOOKED.with(|s| s.borrow_mut().insert(i.party.clone())) {
        // who came is written further on in the conversation
        if let Some(c) = post::carrier() {
            c.look(&l.talk);
        }
    }
    let (mut who, begun, over) = known.unwrap_or_else(|| (vec![if l.mine { "You".into() } else { l.name.clone() }], false, false));
    who.dedup();
    if old || over || who.is_empty() || who == ["You"] {
        c.state = "Ended".into();
        return Some(c);
    }
    c.live = true;
    c.state = match who.as_slice() {
        [one] if begun => format!("{one} is watching"),
        [one] => format!("{one} is waiting for someone to accept"),
        all => format!("{} are watching", names(all)),
    };
    c.buttons.push(button("join", "Watch together", true));
    Some(c)
}

pub fn press(l: &Letter, key: &str) {
    let Some(i) = Invitation::read(l) else { return };
    match key {
        "join" => join(l),
        "leave" => leave(),
        "show" => {
            if with(|l| l.t.away()) == Some(true) {
                back();
            } else if g().get_showing() {
                crate::ui().global::<Player>().set_expanded(true);
            }
        }
        _ => crate::nav::go(&format!("title:{}", i.thing.id)),
    }
}

#[cfg(debug_assertions)]
pub fn drive(rest: &str) {
    let (what, arg) = rest.split_once(' ').unwrap_or((rest, ""));
    match what {
        "ask" => {
            let mut n = arg.split_whitespace().filter_map(|n| n.parse().ok());
            ask(n.next().unwrap_or(0), n.next());
        }
        "leave" => leave(),
        "back" => back(),
        "on" => g().invoke_go_on(),
        "tab" => crate::ui().global::<Player>().set_tab("party".into()),
        "say" => {
            g().set_draft(arg.into());
            g().invoke_say();
        }
        "state" => {
            let p = g();
            eprintln!(
                "party: on={} waiting={} showing={} away={} with=[{}] line=[{}] state=[{}] hold=[{}] go-on={} unread={} lines={}",
                p.get_on(),
                p.get_waiting(),
                p.get_showing(),
                p.get_away(),
                p.get_with(),
                p.get_line(),
                p.get_state(),
                p.get_hold(),
                p.get_can_go_on(),
                p.get_unread(),
                p.get_lines().iter().map(|l| format!("{}: {}", l.name, l.words)).collect::<Vec<_>>().join(" | "),
            );
            if let Some(n) = player::now() {
                let t = chrono::Utc::now().timestamp_millis();
                eprintln!("party: at {t} {} pos={:.3} paused={} loading={} ahead={:.1} spot={:.3}", n.id, n.pos, n.paused, n.loading, n.ahead, n.pos - (t % 100_000_000) as f64 / 1000.0);
            }
        }
        _ => eprintln!("party: {rest}?"),
    }
}

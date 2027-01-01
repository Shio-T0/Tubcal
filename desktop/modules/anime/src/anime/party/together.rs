//! The rules of a watch party, with no window, player or network in them: what the
//! others said and what the player does come in, and what to say and to do goes out.
//!
//! Everybody has the same `State`: which episode, and where it was at what moment.
//! Whoever does something makes the next one, and the newest counts for everyone, so
//! there's nobody in charge. Each says how they're getting on (`Status`), and while
//! somebody still loads, the state is held. Everyone's times are by their own clock;
//! `Clock` says how far apart those are.

use super::clock::Clock;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Something is said at least this often, and whoever hasn't been heard for `GONE` is.
const BEAT: i64 = 5_000;
const GONE: i64 = 30_000;
/// And not more often than this, while somebody drags along the bar.
const APART: i64 = 200;
/// A stutter shorter than this is nobody's business.
const STUCK: i64 = 450;
/// This much has to be loaded before it goes on, in seconds, or as much as there is
/// after a while.
const ENOUGH: f64 = 3.0;
const ANYWAY: i64 = 4_000;
/// The first of those who are ready says it goes on. If they don't, the next one does.
const TURN: i64 = 1_500;
/// The others can go on without whoever loads, after this long.
const PATIENCE: i64 = 20_000;
/// Apart by less, it's left (and once it's being closed, until it's this close).
const NEAR: f64 = 0.08;
const CLOSED: f64 = 0.03;
/// Apart by more, it jumps; in between it plays a little faster or slower.
const FAR: f64 = 1.5;
const NUDGE: f64 = 0.05;
/// Somebody who comes while it's going on goes a little past where the others are, and
/// waits for them there: this much for a jump, and for opening it.
const JUMP: f64 = 1.2;
const OPENS: f64 = 4.0;
/// Nobody starts a party of more.
const MOST: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Watching, or ready to go on.
    Ready,
    /// The others wait.
    #[default]
    Loading,
    /// Loading too, but the others don't wait: they came while it was going on.
    Catching,
    /// Doing something else.
    Away,
    /// It can't be played there.
    Lost,
}

const STATUSES: [(Status, &str); 5] = [(Status::Ready, "ready"), (Status::Loading, "loading"), (Status::Catching, "catching"), (Status::Away, "away"), (Status::Lost, "lost")];

impl Status {
    fn word(self) -> &'static str {
        STATUSES.iter().find(|(s, _)| *s == self).map_or("", |(_, w)| w)
    }
    fn of(word: &str) -> Option<Self> {
        STATUSES.iter().find(|(_, w)| *w == word).map(|(s, _)| *s)
    }
}

/// What made a state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Why {
    #[default]
    Start,
    Episode,
    Play,
    Pause,
    Seek,
    Speed,
    /// Somebody loads.
    Stall,
    /// Everybody is ready.
    Go,
}

const WHYS: [(Why, &str); 8] =
    [(Why::Start, "start"), (Why::Episode, "episode"), (Why::Play, "play"), (Why::Pause, "pause"), (Why::Seek, "seek"), (Why::Speed, "speed"), (Why::Stall, "stall"), (Why::Go, "go")];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Each has one more than the one it follows.
    pub rev: u64,
    /// Who made it, on which device.
    pub by: String,
    pub why: Why,
    pub show: i64,
    pub ep: i64,
    /// It was here, in seconds…
    pub pos: f64,
    /// …at this moment, by this computer's clock. It can be a little ahead, so that
    /// everybody starts at once.
    pub at: i64,
    /// It's playing, or would be if nobody had to load.
    pub run: bool,
    /// It waits for somebody.
    pub held: bool,
    pub speed: f64,
    /// The others went on without these.
    pub without: Vec<String>,
}

impl State {
    pub fn tag(&self) -> String {
        format!("{} {}", self.rev, self.by)
    }

    pub fn moving(&self) -> bool {
        self.run && !self.held
    }

    /// Where it is at a moment.
    pub fn pos_at(&self, now: i64) -> f64 {
        if self.moving() && now > self.at { self.pos + (now - self.at) as f64 / 1000.0 * self.speed } else { self.pos }
    }

    /// Somebody did it. What the players settle among themselves gives way to it.
    fn meant(&self) -> bool {
        !matches!(self.why, Why::Stall | Why::Go)
    }

    fn newer(&self, than: &State) -> bool {
        (self.rev, self.meant(), &self.by) > (than.rev, than.meant(), &than.by)
    }

    fn say(&self) -> Value {
        json!({
            "rev": self.rev, "by": self.by, "why": WHYS.iter().find(|(w, _)| *w == self.why).map(|(_, s)| s),
            "show": self.show, "ep": self.ep, "pos": (self.pos * 1000.0).round() / 1000.0, "at": self.at,
            "run": self.run, "held": self.held, "speed": self.speed, "without": self.without,
        })
    }

    /// Somebody else's words, so nothing in them is taken for granted. `off`: their
    /// clock less ours.
    fn read(v: &Value, off: i64) -> Option<State> {
        let s = State {
            rev: v["rev"].as_u64().filter(|r| (1..1 << 50).contains(r))?,
            by: v["by"].as_str().filter(|b| b.len() < 600)?.into(),
            why: WHYS.iter().find(|(_, w)| v["why"] == *w)?.0,
            show: v["show"].as_i64().filter(|n| *n > 0)?,
            ep: v["ep"].as_i64().filter(|n| (0..100_000).contains(n))?,
            pos: v["pos"].as_f64().filter(|p| (0.0..200_000.0).contains(p))?,
            at: v["at"].as_i64().and_then(|a| a.checked_sub(off))?,
            run: v["run"].as_bool()?,
            held: v["held"].as_bool()?,
            speed: v["speed"].as_f64().filter(|s| (0.25..=4.0).contains(s))?,
            without: v["without"].as_array()?.iter().take(MOST).filter_map(|w| w.as_str().map(String::from)).collect(),
        };
        Some(s)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Peer {
    pub name: String,
    pub face: String,
    pub status: Status,
    /// The state that's about.
    tag: String,
    clock: Clock,
    /// When something was last heard, by our clock, and when that was sent, by theirs.
    heard: i64,
    sent: i64,
}

/// The player, as it is now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// What it shows.
    pub show: i64,
    pub ep: i64,
    pub pos: f64,
    pub dur: f64,
    pub paused: bool,
    pub loading: bool,
    pub buffering: bool,
    pub ahead: f64,
    pub ended: bool,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// Tell everybody how things are.
    Say,
    /// Open the state's episode here.
    Load(f64),
    Hold(bool),
    GoTo(f64),
    Pace(f64, f64),
    Came(String),
    Left(String),
    /// Somebody else did this.
    Did(String, Why),
    /// It's the first one who came: the party begins.
    Begins,
    /// Nobody else is left.
    Alone,
}

#[derive(Debug, Default)]
pub struct Together {
    /// This device: `who device`.
    pub me: String,
    pub state: State,
    pub peers: BTreeMap<String, Peer>,
    /// Devices that should be in it, and since when they're spoken to, until they're heard.
    met: BTreeMap<String, i64>,
    pub status: Status,
    /// The state my status is about.
    tag: String,
    /// Waiting to hear how it stands.
    pub joining: bool,
    /// The episode the player was asked to open.
    asked: Option<(i64, i64)>,
    /// It stutters since.
    stuck: Option<i64>,
    /// It's been good since.
    good: Option<i64>,
    /// Everybody has been ready since.
    all: Option<i64>,
    /// The last jump.
    jumped: i64,
    /// An episode and how long it is. At its end the player puts its place and its length
    /// back to nothing, a moment before it says that it's over.
    long: (i64, i64, f64),
    nudging: bool,
    /// It's been held since, by our clock.
    held: i64,
    said: i64,
    /// There's something to say.
    news: bool,
}

impl Together {
    /// A party of your own, and nobody's come yet.
    pub fn new(me: String, show: i64, ep: i64) -> Self {
        Together { me, state: State { show, ep, speed: 1.0, run: true, held: true, ..Default::default() }, ..Default::default() }
    }

    /// Somebody else's, which you're going to. `there`: who should be in it.
    pub fn join(me: String, there: impl IntoIterator<Item = String>, now: i64) -> Self {
        let met = there.into_iter().filter(|k| *k != me).take(MOST).map(|k| (k, now)).collect();
        Together { joining: true, news: true, met, ..Together::new(me, 0, 0) }
    }

    /// Everybody something's said to.
    pub fn to(&self, now: i64) -> Vec<String> {
        let met = self.met.iter().filter(|(k, at)| now - **at < GONE && !self.peers.contains_key(*k));
        self.peers.keys().chain(met.map(|(k, _)| k)).cloned().collect()
    }

    pub fn alone(&self) -> bool {
        self.peers.is_empty()
    }

    pub fn away(&self) -> bool {
        self.status == Status::Away
    }

    // ── what's said ──────────────────────────────────────────────────────────

    /// What everybody hears from here.
    pub fn say(&mut self, now: i64) -> Value {
        self.said = now;
        self.news = false;
        let echo: Map<String, Value> = self.peers.iter().map(|(k, p)| (k.clone(), json!([p.sent, now - p.heard]))).collect();
        let mut v = json!({
            "kind": if self.joining { "hello" } else { "beat" },
            "sent": now,
            "echo": echo,
            "me": { "status": self.status.word(), "tag": self.tag },
            "people": self.peers.keys().collect::<Vec<_>>(),
        });
        if self.state.rev > 0 {
            v["state"] = self.state.say();
        }
        v
    }

    /// What somebody said. `now`: when it arrived.
    pub fn hear(&mut self, from: &str, name: &str, face: &str, v: &Value, now: i64) -> Vec<Out> {
        let mut out = vec![];
        if from == self.me {
            return out;
        }
        if v["kind"] == "bye" {
            if let Some(p) = self.peers.remove(from) {
                out.push(Out::Left(p.name));
                self.fewer(now, &mut out);
            }
            return out;
        }
        let (Some(sent), true) = (v["sent"].as_i64(), self.peers.contains_key(from) || self.peers.len() < MOST) else { return out };
        let new = !self.peers.contains_key(from);
        let p = self.peers.entry(from.to_string()).or_default();
        if !new && sent <= p.sent {
            return out;
        }
        p.name = name.into();
        p.face = face.into();
        p.sent = sent;
        p.heard = now;
        let echo = &v["echo"][&self.me];
        p.clock.heard(sent, now, echo[0].as_i64().zip(echo[1].as_i64()));
        let off = p.clock.off();
        if let Some(s) = v["me"]["status"].as_str().and_then(Status::of) {
            p.status = s;
            p.tag = v["me"]["tag"].as_str().unwrap_or_default().into();
        }
        if new {
            if !self.joining && v["kind"] == "hello" {
                out.push(Out::Came(name.into()));
            }
            self.news = true;
        }
        if let Some(s) = State::read(&v["state"], off) {
            self.take(s, from, now, &mut out);
        }
        if new && !self.joining && self.peers.len() == 1 && v["kind"] == "hello" {
            out.push(Out::Begins);
        }
        // somebody they know and we don't should hear of us, and will answer
        for k in v["people"].as_array().into_iter().flatten().filter_map(Value::as_str).take(MOST) {
            if k != self.me && k.len() < 600 && !self.peers.contains_key(k) && !self.met.contains_key(k) && self.met.len() < 2 * MOST {
                self.met.insert(k.into(), now);
                self.news = true;
            }
        }
        self.speak(now, &mut out);
        out
    }

    fn take(&mut self, s: State, from: &str, now: i64, out: &mut Vec<Out>) {
        if s.rev == self.state.rev && s.by == self.state.by {
            // the same one, and its maker knows best when it was
            if s.by == from {
                self.state.at = s.at;
            }
            return;
        }
        if !s.newer(&self.state) {
            return;
        }
        if s.meant() && !self.joining {
            let who = self.peers.get(&s.by).map(|p| p.name.clone()).unwrap_or_default();
            out.push(Out::Did(who, s.why));
        }
        let first = std::mem::take(&mut self.joining);
        self.put(s, now);
        if first && self.state.moving() && self.status == Status::Loading {
            self.status = Status::Catching;
        }
    }

    /// From here on it's so.
    fn put(&mut self, s: State, now: i64) {
        if s.held && !self.state.held {
            self.held = now;
        }
        let other = (s.show, s.ep) != (self.state.show, self.state.ep);
        self.state = s;
        self.tag = self.state.tag();
        self.all = None;
        self.stuck = None;
        self.good = None;
        self.news = true;
        if other {
            self.held = now;
            self.asked = None;
        }
        self.status = match self.status {
            Status::Away => Status::Away,
            Status::Lost if !other => Status::Lost,
            // whoever is still coming isn't waited for, unless everybody opens another one
            Status::Catching if matches!(self.state.why, Why::Stall | Why::Go | Why::Play | Why::Pause | Why::Speed | Why::Seek) => Status::Catching,
            _ if self.state.without.contains(&self.me) => Status::Catching,
            _ if self.state.held => Status::Loading,
            s => s,
        };
    }

    fn speak(&mut self, now: i64, out: &mut Vec<Out>) {
        let due = now - self.said >= if self.news { APART } else { BEAT };
        if due && (!self.peers.is_empty() || self.joining) {
            // `say` sets it too; until then it isn't asked for twice
            self.said = now;
            self.news = false;
            out.push(Out::Say);
        }
    }

    fn fewer(&mut self, now: i64, out: &mut Vec<Out>) {
        if self.peers.is_empty() {
            // it goes on here, whoever it waited for
            self.state.held = false;
            self.state.at = now;
            self.state.without.clear();
            out.push(Out::Alone);
        }
    }

    // ── what you do ──────────────────────────────────────────────────────────

    /// Where it's opened, if that's now.
    pub fn opens_at(&self, now: i64) -> f64 {
        let s = &self.state;
        if s.moving() { s.pos_at(now) + OPENS * s.speed } else { s.pos }
    }

    /// The next state, made here.
    fn make(&mut self, now: i64, why: Why, with: impl FnOnce(&mut State)) {
        let mut s = self.state.clone();
        s.pos = s.pos_at(now);
        s.at = now;
        s.rev += 1;
        s.by = self.me.clone();
        s.why = why;
        let well = |k: &String| self.peers.get(k).is_none_or(|p| p.status == Status::Ready);
        s.without.retain(|k| if *k == self.me { self.status != Status::Ready } else { !well(k) });
        with(&mut s);
        self.put(s, now);
    }

    /// How far ahead a start is set, so that everyone hears of it in time.
    fn lead(&self) -> i64 {
        let slowest = self.peers.values().filter_map(|p| p.clock.trip()).max().unwrap_or(400);
        (slowest / 2 + 150).clamp(300, 1_200)
    }

    /// An episode for everyone, from a place.
    pub fn open(&mut self, show: i64, ep: i64, pos: f64, why: Why, now: i64) {
        if self.away() {
            self.status = Status::Loading;
        }
        self.make(now, why, |s| {
            s.show = show;
            s.ep = ep;
            s.pos = pos.max(0.0);
            s.run = true;
            s.held = true;
            s.without.clear();
        });
    }

    pub fn play(&mut self, now: i64) {
        let lead = self.lead();
        let wait = self.status == Status::Loading || !self.slow().is_empty();
        self.make(now, Why::Play, |s| {
            s.run = true;
            s.held = wait;
            s.at = now + lead;
        });
    }

    /// `here`: where yours is, which is what you saw when you paused it.
    pub fn pause(&mut self, here: Option<f64>, now: i64) {
        let here = here.filter(|_| self.status == Status::Ready && self.state.moving());
        self.make(now, Why::Pause, |s| {
            s.pos = here.unwrap_or(s.pos);
            s.run = false;
            s.held = false;
        });
    }

    pub fn seek(&mut self, to: f64, now: i64) {
        self.make(now, Why::Seek, |s| {
            s.pos = to.max(0.0);
            s.held = s.run;
        });
    }

    pub fn speed(&mut self, speed: f64, now: i64) {
        self.make(now, Why::Speed, |s| s.speed = speed.clamp(0.25, 4.0));
    }

    /// On without whoever still loads.
    pub fn go_on(&mut self, now: i64) {
        let (slow, lead) = (self.slow(), self.lead());
        self.make(now, Why::Go, |s| {
            s.without.extend(slow);
            s.held = false;
            s.at = now + lead;
        });
    }

    pub fn leave_it(&mut self) {
        self.status = Status::Away;
        self.asked = None;
        self.news = true;
    }

    /// Back to where the others are.
    pub fn back(&mut self) {
        self.status = if self.state.moving() { Status::Catching } else { Status::Loading };
        self.asked = None;
        self.tag = self.state.tag();
        self.news = true;
    }

    /// Yours starts over, in another language or at another quality: nobody waits.
    pub fn reloads(&mut self) {
        if matches!(self.status, Status::Ready | Status::Lost) {
            self.status = Status::Catching;
            self.news = true;
        }
    }

    /// It can't be opened here.
    pub fn lost(&mut self) {
        if !self.away() {
            self.status = Status::Lost;
            self.news = true;
        }
    }

    // ── who waits for whom ───────────────────────────────────────────────────

    /// The others who aren't ready for how it is now.
    pub fn slow(&self) -> Vec<String> {
        let tag = self.state.tag();
        let waits = |p: &Peer| match p.status {
            Status::Away | Status::Lost => false,
            Status::Loading => true,
            // what they said was about the state before
            Status::Ready | Status::Catching => p.tag != tag && p.status == Status::Ready,
        };
        self.peers.iter().filter(|(k, p)| waits(p) && !self.state.without.contains(k)).map(|(k, _)| k.clone()).collect()
    }

    /// Who it waits for, by name, once that's worth a word.
    pub fn waits_for(&self, now: i64) -> Vec<String> {
        if !self.state.held || !self.state.run || now - self.held < 700 {
            return vec![];
        }
        self.slow().iter().filter_map(|k| self.peers.get(k)).map(|p| p.name.clone()).collect()
    }

    pub fn can_go_on(&self, now: i64) -> bool {
        self.status == Status::Ready && self.state.held && now - self.held > PATIENCE && !self.slow().is_empty()
    }

    // ── what the player does ─────────────────────────────────────────────────

    /// Ten times a second. `seen`: the player, if there's something in it.
    pub fn tick(&mut self, seen: Option<&Seen>, now: i64) -> Vec<Out> {
        let mut out = vec![];
        let gone: Vec<String> = self.peers.iter().filter(|(_, p)| now - p.heard > GONE).map(|(k, _)| k.clone()).collect();
        self.met.retain(|_, at| now - *at < 2 * GONE);
        for k in gone {
            if let Some(p) = self.peers.remove(&k) {
                out.push(Out::Left(p.name));
                self.fewer(now, &mut out);
            }
        }
        if !self.alone() && !self.joining && self.state.ep > 0 && !self.away() {
            let before = self.status;
            self.follow(seen, now, &mut out);
            self.news |= before != self.status;
            self.start(now);
        }
        self.speak(now, &mut out);
        out
    }

    fn follow(&mut self, seen: Option<&Seen>, now: i64, out: &mut Vec<Out>) {
        let s = self.state.clone();
        let here = s.pos_at(now);
        let Some(p) = seen.filter(|p| (p.show, p.ep) == (s.show, s.ep)) else {
            if self.status == Status::Ready {
                self.status = if s.held { Status::Loading } else { Status::Catching };
            }
            if self.status != Status::Lost && self.asked != Some((s.show, s.ep)) {
                self.asked = Some((s.show, s.ep));
                self.jumped = now;
                out.push(Out::Load(self.opens_at(now)));
            }
            return;
        };
        if p.failed {
            self.status = Status::Lost;
            return;
        }
        if self.status == Status::Lost {
            self.status = Status::Catching;
        }
        if p.dur > 0.0 {
            self.long = (p.show, p.ep, p.dur);
        }
        let long = if (self.long.0, self.long.1) == (s.show, s.ep) { self.long.2 } else { 0.0 };
        let over = if long > 0.0 { here >= long - 0.5 } else { p.ended };
        if p.ended {
            if over {
                self.status = Status::Ready;
            } else if self.jumped + 1_000 < now {
                // back from the end
                self.jumped = now;
                out.push(Out::Load(here));
            }
            return;
        }
        let busy = p.loading || p.buffering;
        let settled = now - self.jumped > 1_500;
        if s.moving() && now >= s.at {
            let apart = here - p.pos;
            // past where the others are: they're nearly here
            if self.status == Status::Catching && !busy && (-20.0..-0.1).contains(&apart) {
                if !p.paused {
                    out.push(Out::Hold(true));
                }
                self.stuck = None;
                return;
            }
            if p.paused {
                out.push(Out::Hold(false));
            }
            if busy {
                self.good = None;
                self.pace(1.0, out);
                let since = *self.stuck.get_or_insert(now);
                if p.loading {
                    // it jumps, or opens again in another language
                    self.reloads();
                } else if self.status == Status::Ready && now - since >= STUCK && !s.without.contains(&self.me) && !over {
                    let at = p.pos.min(here);
                    self.make(now, Why::Stall, |s| {
                        s.pos = at;
                        s.held = true;
                    });
                }
                return;
            }
            self.stuck = None;
            let since = *self.good.get_or_insert(now);
            if apart.abs() > FAR && !over {
                if settled {
                    self.jumped = now;
                    self.status = Status::Catching;
                    out.push(Out::GoTo(here + JUMP * s.speed));
                }
                return;
            }
            self.nudging = apart.abs() > if self.nudging { CLOSED } else { NEAR } && !over;
            self.pace(if self.nudging { 1.0 + (apart / 2.0).clamp(-NUDGE, NUDGE) } else { 1.0 }, out);
            if now - since > 300 {
                self.status = Status::Ready;
            }
            return;
        }
        // it stands, or starts in a moment
        if !p.paused {
            out.push(Out::Hold(true));
        }
        self.pace(1.0, out);
        self.stuck = None;
        if p.loading {
            self.good = None;
            return;
        }
        if (p.pos - s.pos).abs() > 0.3 && !over {
            self.good = None;
            if settled || self.status != Status::Ready && now - self.jumped > 300 {
                self.jumped = now;
                out.push(Out::GoTo(s.pos));
            }
            return;
        }
        let since = *self.good.get_or_insert(now);
        let left = if long > 0.0 { long - p.pos - 0.5 } else { f64::MAX };
        if p.ahead >= ENOUGH.min(left) || now - since > ANYWAY && p.ahead > 0.3 {
            self.status = Status::Ready;
        }
    }

    fn pace(&self, nudge: f64, out: &mut Vec<Out>) {
        out.push(Out::Pace(self.state.speed, nudge));
    }

    /// Everybody is ready: it goes on.
    fn start(&mut self, now: i64) {
        let s = &self.state;
        if !s.held || !s.run || self.status != Status::Ready || !self.slow().is_empty() {
            self.all = None;
            return;
        }
        let since = *self.all.get_or_insert(now);
        let before = self.peers.iter().filter(|(k, p)| **k < self.me && p.status == Status::Ready).count() as i64;
        if now - since >= before * TURN {
            let lead = self.lead();
            self.make(now, Why::Go, |s| {
                s.held = false;
                s.at = now + lead;
            });
        }
    }
}

#[cfg(test)]
#[path = "together_tests.rs"]
mod tests;

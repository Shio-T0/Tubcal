//! Several people, each with a clock, a player and a network of their own, all made
//! up, and the rules between them.

use super::*;

const DUR: f64 = 1_440.0;

struct Player {
    show: i64,
    ep: i64,
    pos: f64,
    paused: bool,
    speed: f64,
    /// Opening or jumping until then.
    loads: i64,
    cached: f64,
    /// Seconds of it that arrive in a second.
    rate: f64,
    buffering: bool,
    /// How long opening and jumping take.
    opens: i64,
    jumps: i64,
    moves: usize,
    /// It came to its end then.
    done: i64,
}

struct Person {
    t: Together,
    /// Their clock less the true one.
    off: i64,
    p: Player,
    log: Vec<Out>,
    there: bool,
}

struct World {
    now: i64,
    people: Vec<Person>,
    /// When it arrives, for whom, from whom.
    post: Vec<(i64, usize, usize, Value)>,
    seed: u64,
    slow: i64,
}

impl World {
    fn new(offs: &[i64]) -> Self {
        let people = offs
            .iter()
            .enumerate()
            .map(|(i, off)| Person {
                t: if i == 0 { Together::new(name(0), 7, 4) } else { Together::join(name(i), [name(0)], 1_000_000 + off) },
                off: *off,
                p: Player { show: 0, ep: 0, pos: 0.0, paused: true, speed: 1.0, loads: 0, cached: 0.0, rate: 8.0, buffering: false, opens: 1_500, jumps: 400, moves: 0, done: 0 },
                log: vec![],
                there: i == 0,
            })
            .collect();
        World { now: 1_000_000, people, post: vec![], seed: 7, slow: 60 }
    }

    fn chance(&mut self, most: i64) -> i64 {
        self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.seed >> 33) % most as u64) as i64
    }

    fn act(&mut self, i: usize, outs: Vec<Out>) {
        for o in outs {
            let now = self.now + self.people[i].off;
            match &o {
                Out::Say => {
                    let v = self.people[i].t.say(now);
                    for to in self.people[i].t.to(now) {
                        let Some(j) = (0..self.people.len()).find(|j| name(*j) == to) else { continue };
                        let on_its_way = self.slow + self.chance(120);
                        self.post.push((self.now + on_its_way, j, i, v.clone()));
                    }
                }
                Out::Begins => {
                    let (show, ep) = (self.people[i].t.state.show, self.people[i].t.state.ep);
                    self.people[i].t.open(show, ep, 0.0, Why::Start, now);
                }
                Out::Load(at) => {
                    let s = self.people[i].t.state.clone();
                    let p = &mut self.people[i].p;
                    (p.show, p.ep, p.pos, p.cached, p.paused, p.buffering) = (s.show, s.ep, *at, *at, false, false);
                    p.loads = self.now + p.opens;
                }
                Out::GoTo(at) => {
                    let p = &mut self.people[i].p;
                    if !(p.pos..p.cached).contains(at) {
                        p.cached = *at;
                    }
                    p.pos = *at;
                    p.buffering = false;
                    p.loads = self.now + p.jumps;
                    p.moves += 1;
                }
                Out::Hold(on) => self.people[i].p.paused = *on,
                Out::Pace(speed, nudge) => self.people[i].p.speed = speed * nudge,
                _ => {}
            }
            if !matches!(o, Out::Pace(..) | Out::Say) {
                self.people[i].log.push(o);
            }
        }
    }

    /// Goes on for so long, 20 ms at a time.
    fn run(&mut self, ms: i64) {
        for _ in 0..ms / 20 {
            self.now += 20;
            for h in &mut self.people {
                let p = &mut h.p;
                if p.show == 0 || self.now < p.loads {
                    continue;
                }
                p.cached = (p.cached + p.rate * 0.02).min(p.pos + 30.0).min(DUR);
                if p.buffering && p.cached - p.pos > 1.0 {
                    p.buffering = false;
                }
                if !p.paused && !p.buffering && p.pos < DUR {
                    p.pos = (p.pos + 0.02 * p.speed).min(p.cached);
                    p.buffering = p.pos >= p.cached && p.cached < DUR;
                    if p.pos >= DUR {
                        p.done = self.now;
                    }
                }
            }
            let (due, later) = std::mem::take(&mut self.post).into_iter().partition(|m| m.0 <= self.now);
            self.post = later;
            let due: Vec<(i64, usize, usize, Value)> = due;
            for (_, to, from, v) in due {
                if self.people[to].there && self.people[from].there {
                    let now = self.now + self.people[to].off;
                    let outs = self.people[to].t.hear(&name(from), &name(from), "", &v, now);
                    self.act(to, outs);
                }
            }
            if self.now % 100 == 0 {
                for i in 0..self.people.len() {
                    if !self.people[i].there {
                        continue;
                    }
                    let seen = self.seen(i);
                    let now = self.now + self.people[i].off;
                    let outs = self.people[i].t.tick(seen.as_ref(), now);
                    self.act(i, outs);
                }
            }
        }
    }

    fn seen(&self, i: usize) -> Option<Seen> {
        let p = &self.people[i].p;
        // at the end the place and the length are gone, and a while later it's said to be over
        let over = p.pos >= DUR;
        (p.show > 0).then(|| Seen {
            show: p.show,
            ep: p.ep,
            pos: if over { 0.0 } else { p.pos },
            dur: if over { 0.0 } else { DUR },
            paused: p.paused,
            loading: self.now < p.loads,
            buffering: p.buffering,
            ahead: p.cached - p.pos,
            ended: over && self.now > p.done + 400,
            failed: false,
        })
    }

    fn does(&mut self, i: usize, f: impl FnOnce(&mut Together, f64, i64)) {
        let (pos, now) = (self.people[i].p.pos, self.now + self.people[i].off);
        f(&mut self.people[i].t, pos, now);
    }

    fn comes(&mut self, i: usize) {
        let now = self.now + self.people[i].off;
        self.people[i].t = Together::join(name(i), [name(0)], now);
        self.people[i].there = true;
    }

    /// How far the first and the last are apart.
    fn spread(&self) -> f64 {
        let all: Vec<f64> = self.people.iter().filter(|h| h.there && !h.t.away()).map(|h| h.p.pos).collect();
        all.iter().cloned().fold(f64::MIN, f64::max) - all.iter().cloned().fold(f64::MAX, f64::min)
    }

    fn plays(&self, i: usize) -> bool {
        let p = &self.people[i].p;
        !p.paused && !p.buffering && self.now >= p.loads
    }

    fn all_play(&self) -> bool {
        (0..self.people.len()).filter(|i| self.people[*i].there && !self.people[*i].t.away()).all(|i| self.plays(i))
    }
}

fn name(i: usize) -> String {
    format!("@p{i}:x D{i}")
}

/// Three people whose clocks are far apart, watching.
fn three() -> World {
    let mut w = World::new(&[0, 5_000, -40_000]);
    w.comes(1);
    w.comes(2);
    w.run(12_000);
    w
}

#[test]
fn it_starts_together_once_everyone_has_it() {
    let w = three();
    assert!(w.all_play());
    assert!(w.spread() < 0.12, "{}", w.spread());
    assert!(w.people[0].p.pos > 5.0);
    for h in &w.people {
        assert_eq!(h.t.peers.len(), 2);
        assert_eq!(h.t.status, Status::Ready);
        assert_eq!((h.p.show, h.p.ep), (7, 4));
    }
}

#[test]
fn nobody_waits_alone() {
    let mut w = World::new(&[0]);
    w.run(40_000);
    assert!(w.people[0].log.is_empty());
    assert!(w.people[0].t.alone());
}

#[test]
fn a_pause_and_a_jump_are_everyones() {
    let mut w = three();
    w.does(2, |t, pos, now| t.pause(Some(pos), now));
    w.run(1_500);
    assert!(w.people.iter().all(|h| h.p.paused));
    assert!(w.spread() < 0.31, "{}", w.spread());
    assert!(w.people[0].log.contains(&Out::Did(name(2), Why::Pause)));
    w.does(1, |t, _, now| t.seek(600.0, now));
    w.run(1_500);
    assert!(w.people.iter().all(|h| h.p.paused && (h.p.pos - 600.0).abs() < 0.3));
    w.does(0, |t, _, now| t.play(now));
    w.run(6_000);
    assert!(w.all_play());
    assert!(w.spread() < 0.12, "{}", w.spread());
    assert!(w.people[1].p.pos > 604.0);
    // while it plays: everybody has it loaded before it goes on
    w.does(0, |t, _, now| t.seek(100.0, now));
    w.run(5_000);
    assert!(w.all_play());
    assert!(w.spread() < 0.12 && w.people[2].p.pos > 102.0, "{}", w.spread());
}

#[test]
fn everyone_waits_for_whoever_loads_and_goes_on_together() {
    let mut w = three();
    w.people[1].p.rate = 0.0;
    w.people[1].p.cached = w.people[1].p.pos;
    w.run(2_500);
    assert!(w.people[0].p.paused && w.people[2].p.paused);
    let now = w.now;
    assert_eq!(w.people[0].t.waits_for(now), vec![name(1)]);
    assert!(!w.people[0].t.can_go_on(now));
    let before = w.people[0].p.pos;
    w.run(5_000);
    assert!((w.people[0].p.pos - before).abs() < 1.0);
    w.people[1].p.rate = 8.0;
    w.run(4_000);
    assert!(w.all_play());
    assert!(w.spread() < 0.12, "{}", w.spread());
    assert!(w.people[0].t.waits_for(w.now).is_empty());
}

#[test]
fn the_others_can_go_on_after_a_while() {
    let mut w = three();
    w.people[1].p.rate = 0.0;
    w.people[1].p.cached = w.people[1].p.pos;
    w.run(23_000);
    assert!(w.people[0].t.can_go_on(w.now));
    w.does(0, |t, _, now| t.go_on(now));
    w.run(3_000);
    assert!(w.plays(0) && w.plays(2) && !w.plays(1));
    assert_eq!(w.people[1].t.status, Status::Catching);
    // and whoever was left behind comes after them
    w.people[1].p.rate = 8.0;
    w.run(15_000);
    assert!(w.all_play());
    assert!(w.spread() < 0.15, "{}", w.spread());
    assert_eq!(w.people[1].t.status, Status::Ready);
}

#[test]
fn somebody_who_comes_later_stops_nobody() {
    let mut w = World::new(&[0, 5_000, -40_000]);
    w.comes(1);
    w.run(60_000);
    let (before, at) = (w.people[0].p.pos, w.now);
    w.comes(2);
    w.people[2].p.opens = 6_000;
    w.run(20_000);
    let went = w.people[0].p.pos - before;
    assert!((went - (w.now - at) as f64 / 1000.0).abs() < 0.2, "{went}");
    assert!(w.all_play());
    assert!(w.spread() < 0.15, "{}", w.spread());
    assert_eq!(w.people[2].t.peers.len(), 2);
    assert!(!w.people[2].log.iter().any(|o| matches!(o, Out::Did(..))));
}

#[test]
fn another_episode_opens_for_all_and_two_at_once_end_up_as_one() {
    let mut w = three();
    w.does(0, |t, _, now| t.open(7, 5, 0.0, Why::Episode, now));
    w.does(1, |t, _, now| t.open(9, 1, 0.0, Why::Episode, now));
    w.run(8_000);
    let one = &w.people[0].t.state;
    for h in &w.people {
        assert_eq!((h.p.show, h.p.ep), (one.show, one.ep));
        assert_eq!(h.t.state.tag(), one.tag());
    }
    assert!(w.all_play());
    assert!(w.spread() < 0.12, "{}", w.spread());
}

#[test]
fn doing_something_else_holds_nobody_up_and_back_is_where_they_are() {
    let mut w = three();
    w.does(1, |t, _, _| t.leave_it());
    w.people[1].p.show = 0;
    w.does(0, |t, _, now| t.seek(700.0, now));
    w.run(10_000);
    assert!(w.plays(0) && w.plays(2) && w.people[1].p.show == 0);
    w.does(1, |t, _, _| t.back());
    w.run(12_000);
    assert!(w.all_play());
    assert!(w.spread() < 0.15, "{}", w.spread());
    assert!(w.people[1].p.pos > 715.0);
}

#[test]
fn opening_yours_again_in_another_language_stops_nobody() {
    let mut w = three();
    let before = w.people[0].p.pos;
    w.does(1, |t, _, _| t.reloads());
    w.people[1].p.loads = w.now + 3_000;
    w.people[1].p.cached = w.people[1].p.pos;
    w.run(10_000);
    assert!((w.people[0].p.pos - before - 10.0).abs() < 0.2);
    assert!(w.all_play() && w.spread() < 0.15, "{}", w.spread());
}

#[test]
fn whoever_falls_silent_isnt_waited_for_for_ever() {
    let mut w = three();
    // the first of them would say it goes on
    w.does(1, |t, _, now| t.seek(300.0, now));
    w.people[0].there = false;
    w.run(4_000);
    assert!(w.people[1].p.paused);
    w.run(34_000);
    assert!(w.plays(1) && w.plays(2));
    assert!((w.people[1].p.pos - w.people[2].p.pos).abs() < 0.12);
    assert!(w.people[1].log.contains(&Out::Left(name(0))));
    assert_eq!(w.people[1].t.peers.len(), 1);
}

#[test]
fn a_word_lost_or_a_slow_network_changes_nothing_in_the_end() {
    let mut w = three();
    w.slow = 900;
    w.does(0, |t, _, now| t.seek(200.0, now));
    w.run(600);
    w.post.clear();
    w.run(25_000);
    assert!(w.all_play());
    assert!(w.spread() < 0.3, "{}", w.spread());
}

#[test]
fn the_end_is_everyones_and_the_beginning_again_too() {
    let mut w = three();
    w.does(0, |t, _, now| t.seek(DUR - 5.0, now));
    w.run(3_000);
    w.people.iter_mut().for_each(|h| h.log.clear());
    w.run(9_000);
    assert!(w.people.iter().all(|h| h.p.pos >= DUR));
    for h in &w.people {
        assert!(!h.log.iter().any(|o| matches!(o, Out::GoTo(_) | Out::Load(_))), "{:?}", h.log);
    }
    assert!(w.people.iter().all(|h| h.t.status == Status::Ready));
    w.does(2, |t, _, now| t.seek(0.0, now));
    w.run(8_000);
    assert!(w.all_play());
    assert!(w.spread() < 0.15 && w.people[0].p.pos < 10.0, "{}", w.spread());
}

#[test]
fn it_hardly_ever_jumps_while_nobody_does_anything() {
    let mut w = three();
    let before: Vec<usize> = w.people.iter().map(|h| h.p.moves).collect();
    w.run(120_000);
    assert_eq!(before, w.people.iter().map(|h| h.p.moves).collect::<Vec<_>>());
    assert!(w.spread() < 0.1, "{}", w.spread());
}

#[test]
fn bye_is_heard_and_the_last_one_goes_on_alone() {
    let mut w = three();
    w.does(1, |t, _, now| t.seek(400.0, now));
    for i in [0, 2] {
        w.people[i].there = false;
        let now = w.now + w.people[1].off;
        let outs = w.people[1].t.hear(&name(i), "", "", &json!({ "kind": "bye" }), now);
        w.act(1, outs);
    }
    assert!(w.people[1].log.contains(&Out::Alone));
    assert!(w.people[1].t.alone() && !w.people[1].t.state.held);
}

#[test]
fn what_others_write_is_looked_at_first() {
    let good = three().people[0].t.state.say();
    assert!(State::read(&good, 0).is_some());
    for (k, v) in [
        ("pos", json!(-1.0)),
        ("pos", json!("1")),
        ("speed", json!(0.0)),
        ("speed", json!(400)),
        ("rev", json!(0)),
        ("rev", json!(u64::MAX)),
        ("show", json!(0)),
        ("ep", json!(-3)),
        ("at", json!(1.5)),
        ("why", json!("boom")),
        ("run", json!("yes")),
        ("without", json!(null)),
    ] {
        let mut bad = good.clone();
        bad[k] = v;
        assert!(State::read(&bad, 0).is_none(), "{k}");
    }
    assert!(State::read(&json!({ "at": i64::MIN }), 1).is_none());
    let mut t = Together::new(name(0), 7, 4);
    assert!(t.hear(&name(1), "Anna", "", &json!({ "kind": "beat" }), 5).is_empty());
    assert!(t.alone());
}

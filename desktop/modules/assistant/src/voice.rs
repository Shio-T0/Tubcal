//! The conversation aloud. One thread has the microphone, the loudspeaker and the
//! turn-taking; one hears words and one makes them, so neither holds it up. The
//! interface tells it things (`Cmd`) and is told (`News`).
//!
//! The microphone is open from when you start talking until the conversation ends,
//! and otherwise only with the wake word on. What it hears isn't kept: a sentence
//! is forgotten once it's words.

use crate::langs::Ear;
use crate::sound::{Clean, Eye, Look, Mic, Out, Played, sane};
use crate::speech::{Ears, Gate, Mouth, RATE, WINDOW, Waker};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub lang: &'static str,
    /// The model that hears it.
    pub ear: Ear,
    pub voice: i32,
    pub speed: f32,
    /// The microphone stays open for "Hey Tubcal".
    pub wake: bool,
    /// You can speak over it.
    pub interrupt: bool,
}

pub enum Cmd {
    Set(Set),
    /// A conversation begins, and ends.
    Talk,
    End,
    /// An answer is being thought about: what belonged to another is dropped.
    Turn(u64),
    Say { turn: u64, id: u64, text: String },
    /// That was all of the answer.
    Said(u64),
    Hush,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// The microphone is closed.
    #[default]
    Off,
    /// It's open for the wake word alone.
    Asleep,
    Listening,
    /// You're speaking.
    Hearing,
    Thinking,
    Speaking,
}

pub enum News {
    Mode(Mode),
    /// "Hey Tubcal": a conversation began by itself.
    Woke,
    /// What you've said so far, and all of it.
    Partly(String),
    Heard(String),
    /// You spoke over it.
    Interrupted,
    /// The sentence with this number sounds now.
    Began(u64),
    /// The conversation ended by itself.
    Over,
    Trouble(String),
}

enum In {
    Cmd(Cmd),
    Mic(Vec<f32>),
    MicLost,
    Played(Played),
    Words { job: u64, text: String, last: bool },
    Sound { turn: u64, id: u64, pcm: Vec<f32>, rate: u32 },
    Trouble(String),
    /// The phone it talked with is gone.
    Quit,
}

/// What a phone is to play: a sentence by its number, or quiet.
pub enum Aloud {
    Say { id: u64, pcm: Vec<f32>, rate: u32 },
    Hush,
}

/// A conversation aloud with a phone: its microphone and its loudspeaker are there,
/// and the turn-taking, the hearing and the voice here. Dropped, it ends.
pub struct Afar(Sender<In>);

impl Afar {
    pub fn new(set: Set, on: impl Fn(News) + Send + 'static, aloud: impl Fn(Aloud) + Send + 'static) -> Afar {
        let (tx, rx) = channel();
        let me = tx.clone();
        let _ = std::thread::Builder::new().name("tubcal-voice-afar".into()).spawn(move || {
            let mut l = Loop::new(me, on);
            l.set = Set { wake: false, ..set };
            l.afar = Some(Box::new(aloud));
            l.run(rx);
        });
        Afar(tx)
    }
    pub fn tell(&self, cmd: Cmd) {
        let _ = self.0.send(In::Cmd(cmd));
    }
    /// From its microphone, at `RATE`.
    pub fn heard(&self, pcm: Vec<f32>) {
        let _ = self.0.send(In::Mic(pcm));
    }
    /// The sentences that began to sound, how many are done when it's quiet, and how
    /// loud it is.
    pub fn played(&self, began: Vec<u64>, dry: Option<u64>, loud: f32) {
        let _ = self.0.send(In::Played(Played { pcm: vec![loud], began, dry }));
    }
}

impl Drop for Afar {
    fn drop(&mut self) {
        let _ = self.0.send(In::Quit);
    }
}

struct Hear {
    job: u64,
    pcm: Vec<f32>,
    last: bool,
    ear: Ear,
}

struct Speak {
    turn: u64,
    id: u64,
    text: String,
    lang: &'static str,
    voice: i32,
    speed: f32,
}

static LOOK: Mutex<Option<Look>> = Mutex::new(None);
static LINE: OnceLock<Sender<In>> = OnceLock::new();

/// What sounds at this moment.
pub fn look() -> Look {
    LOOK.lock().ok().and_then(|l| l.clone()).unwrap_or_default()
}

/// Starts the thread. `on` is called on it.
pub fn start(on: impl Fn(News) + Send + 'static) {
    LINE.get_or_init(|| {
        let (tx, rx) = channel();
        let me = tx.clone();
        let _ = std::thread::Builder::new().name("tubcal-voice".into()).spawn(move || Loop::new(me, on).run(rx));
        tx
    });
}

pub fn tell(cmd: Cmd) {
    if let Some(l) = LINE.get() {
        let _ = l.send(In::Cmd(cmd));
    }
}

const fn secs(tenths: usize) -> usize {
    RATE * tenths / 10
}
/// Kept from before the voice was noticed: a word's first sound is a soft one.
const BEFORE: usize = secs(4);
/// This much quiet and what was said is worked out; this much and it was all.
const PAUSE: usize = secs(3);
const END: usize = secs(7);
/// Speaking over it for this long stops it.
const OVER: usize = RATE * 24 / 100;
/// Nobody says anything: the conversation is over.
const ALONE: usize = secs(150);
const LONGEST: usize = secs(900);
/// The models are let go of after this long unused.
const LET_GO: Duration = Duration::from_secs(240);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Listen,
    Hear,
    Wait,
    Speak,
}

struct Loop<F: Fn(News)> {
    me: Sender<In>,
    on: F,
    set: Set,
    mic: Option<Mic>,
    out: Option<Out>,
    clean: Clean,
    gate: Option<Gate>,
    waker: Option<Waker>,
    ears: Sender<Hear>,
    mouth: Sender<Speak>,
    talking: bool,
    phase: Phase,
    mode: Mode,
    /// Heard, and not looked at yet.
    raw: Vec<f32>,
    before: VecDeque<f32>,
    said: Vec<f32>,
    quiet: usize,
    alone: usize,
    over: usize,
    /// The words being worked out, by number: a later one makes an earlier void.
    job: u64,
    asked: bool,
    text: Option<String>,
    part_at: usize,
    part_busy: bool,
    turn: u64,
    /// Sentences not made yet, and not played yet.
    making: usize,
    lined: u64,
    all_said: bool,
    eye: Eye,
    loud_out: f32,
    used: Instant,
    ticked: Instant,
    /// Which answer is wanted now, for the thread that makes sentences.
    wanted: Arc<AtomicU64>,
    /// It's with a phone: where its voice goes.
    afar: Option<Box<dyn Fn(Aloud) + Send>>,
    open: bool,
}

fn rms(p: &[f32]) -> f32 {
    (p.iter().map(|s| s * s).sum::<f32>() / p.len().max(1) as f32).sqrt()
}

/// A thread with a model that comes when it's needed and goes when it isn't.
fn worker<J: Send + 'static, M: 'static>(name: &str, me: Sender<In>, open: impl Fn(&J) -> Result<M, String> + Send + 'static, fits: impl Fn(&J, &M) -> bool + Send + 'static, work: impl Fn(&M, J, &Receiver<J>) -> Option<In> + Send + 'static) -> Sender<J> {
    let (tx, rx) = channel::<J>();
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
        let mut model: Option<M> = None;
        loop {
            let job = if model.is_some() {
                match rx.recv_timeout(LET_GO) {
                    Ok(j) => j,
                    Err(RecvTimeoutError::Timeout) => {
                        model = None;
                        continue;
                    }
                    Err(_) => return,
                }
            } else {
                match rx.recv() {
                    Ok(j) => j,
                    Err(_) => return,
                }
            };
            if model.as_ref().is_some_and(|m| !fits(&job, m)) {
                model = None;
            }
            if model.is_none() {
                match open(&job) {
                    Ok(m) => model = Some(m),
                    Err(e) => {
                        let _ = me.send(In::Trouble(e));
                        continue;
                    }
                }
            }
            if let Some(m) = &model
                && let Some(said) = work(m, job, &rx)
                && me.send(said).is_err()
            {
                return;
            }
        }
    });
    tx
}

impl<F: Fn(News)> Loop<F> {
    fn new(me: Sender<In>, on: F) -> Self {
        let ears = worker(
            "tubcal-ears",
            me.clone(),
            |j: &Hear| Ears::new(j.ear).map(|e| (e, j.ear)),
            |j, m| j.ear == m.1,
            |m, mut j, rx| {
                // the latest is all that counts
                while let Ok(n) = rx.try_recv() {
                    j = n;
                }
                (!j.pcm.is_empty()).then(|| In::Words { job: j.job, text: m.0.hear(&j.pcm), last: j.last })
            },
        );
        let wanted = Arc::new(AtomicU64::new(0));
        let now = wanted.clone();
        let mouth = worker(
            "tubcal-mouth",
            me.clone(),
            |_: &Speak| Mouth::new(),
            |_, _| true,
            move |m, j, _| {
                if j.text.is_empty() {
                    return None;
                }
                // of an answer nobody waits for any more: said to be made, and empty
                let (pcm, rate) = if now.load(Ordering::Relaxed) == j.turn { m.say(&j.text, j.lang, j.voice, j.speed) } else { (Vec::new(), 1) };
                Some(In::Sound { turn: j.turn, id: j.id, pcm, rate })
            },
        );
        Loop {
            me,
            on,
            set: Set { lang: "en", ear: Ear::English, voice: 0, speed: 1.0, wake: false, interrupt: true },
            mic: None,
            out: None,
            clean: Clean::new(),
            gate: None,
            waker: None,
            ears,
            mouth,
            talking: false,
            phase: Phase::Listen,
            mode: Mode::Off,
            raw: Vec::new(),
            before: VecDeque::new(),
            said: Vec::new(),
            quiet: 0,
            alone: 0,
            over: 0,
            job: 0,
            asked: false,
            text: None,
            part_at: 0,
            part_busy: false,
            turn: 0,
            making: 0,
            lined: 0,
            all_said: true,
            eye: Eye::default(),
            loud_out: 0.0,
            used: Instant::now(),
            ticked: Instant::now(),
            wanted,
            afar: None,
            open: false,
        }
    }

    /// There's something to hear with.
    fn hears(&self) -> bool {
        if self.afar.is_some() { self.open } else { self.mic.is_some() }
    }

    fn run(mut self, rx: Receiver<In>) {
        loop {
            // with nothing open and nothing to see fade, it only waits to be told
            let busy = self.hears() || self.out.is_some() || self.eye.look.loud > 0.0;
            let next = if busy {
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(n) => Some(n),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(_) => return,
                }
            } else {
                match rx.recv() {
                    Ok(n) => Some(n),
                    Err(_) => return,
                }
            };
            match next {
                Some(In::Quit) => return,
                Some(n) => self.take(n),
                None => {}
            }
            if self.ticked.elapsed() >= Duration::from_millis(40) {
                self.ticked = Instant::now();
                self.tick();
            }
            self.show();
        }
    }

    fn take(&mut self, n: In) {
        match n {
            In::Cmd(c) => self.told(c),
            In::Mic(mut pcm) => {
                if !self.hears() {
                    return;
                }
                sane(&mut pcm);
                let mut raw = std::mem::take(&mut self.raw);
                // a phone takes its own voice out of what it hears itself
                if self.afar.is_some() { raw.extend(pcm) } else { self.clean.heard(&pcm, &mut raw) }
                let mut at = 0;
                while at + WINDOW <= raw.len() {
                    self.step(&raw[at..at + WINDOW]);
                    at += WINDOW;
                }
                raw.drain(..at);
                self.raw = raw;
            }
            In::MicLost => {
                if self.mic.take().is_some() {
                    self.end();
                    (self.on)(News::Trouble("The microphone was unplugged, or another program took it.".into()));
                }
            }
            In::Played(p) => {
                self.loud_out = rms(&p.pcm).max(self.loud_out * 0.9);
                if self.afar.is_none() {
                    self.clean.played(&p.pcm);
                }
                if self.phase == Phase::Speak || !self.talking {
                    self.see(&p.pcm);
                }
                for id in p.began {
                    (self.on)(News::Began(id));
                }
                if p.dry.is_some_and(|n| n >= self.lined) && self.making == 0 && self.all_said && self.phase == Phase::Speak {
                    self.answered();
                }
            }
            In::Words { job, text, last } => {
                if job != self.job || !self.talking || self.phase != Phase::Hear {
                    self.part_busy = false;
                    return;
                }
                self.part_busy = false;
                if last {
                    self.text = Some(text);
                    self.settle();
                } else if !text.is_empty() {
                    (self.on)(News::Partly(text));
                }
            }
            In::Sound { turn, id, pcm, rate } => {
                if turn != self.turn {
                    return;
                }
                self.making = self.making.saturating_sub(1);
                if pcm.is_empty() {
                    return;
                }
                if let Some(out) = &self.afar {
                    self.phase = Phase::Speak;
                    self.lined += 1;
                    out(Aloud::Say { id, pcm, rate });
                    return;
                }
                if self.out.is_none() {
                    let me = self.me.clone();
                    match Out::open(move |p| {
                        let _ = me.send(In::Played(p));
                    }) {
                        Ok(o) => self.out = Some(o),
                        Err(e) => {
                            self.making = 0;
                            (self.on)(News::Trouble(e));
                            self.answered();
                            return;
                        }
                    }
                }
                self.phase = Phase::Speak;
                if let Some(o) = &self.out {
                    self.lined = o.say(id, &pcm, rate);
                }
            }
            In::Trouble(e) => {
                self.making = 0;
                self.part_busy = false;
                (self.on)(News::Trouble(e));
                self.end();
            }
            In::Quit => {}
        }
    }

    fn told(&mut self, c: Cmd) {
        match c {
            Cmd::Set(s) => {
                self.set = s;
                self.rest();
            }
            Cmd::Talk => self.talk(),
            Cmd::End => self.end(),
            Cmd::Turn(t) => {
                self.drop_answer();
                (self.turn, self.all_said) = (t, false);
                self.wanted.store(t, Ordering::Relaxed);
                self.phase = Phase::Wait;
            }
            Cmd::Say { turn, id, text } => {
                if turn == self.turn && !text.is_empty() {
                    self.making += 1;
                    self.used = Instant::now();
                    let _ = self.mouth.send(Speak { turn, id, text, lang: self.set.lang, voice: self.set.voice, speed: self.set.speed });
                }
            }
            Cmd::Said(turn) => {
                if turn == self.turn {
                    self.all_said = true;
                    if self.making == 0 && self.phase == Phase::Wait {
                        self.answered();
                    }
                }
            }
            Cmd::Hush => {
                self.drop_answer();
                self.answered();
            }
        }
    }

    fn drop_answer(&mut self) {
        self.turn = 0;
        self.making = 0;
        self.all_said = true;
        self.wanted.store(0, Ordering::Relaxed);
        if let Some(out) = &self.afar {
            out(Aloud::Hush);
        }
        if let Some(o) = &self.out {
            o.hush();
        }
    }

    /// It has said its piece: your turn.
    fn answered(&mut self) {
        self.listen();
        if !self.talking {
            self.used = Instant::now();
        }
    }

    fn listen(&mut self) {
        self.phase = Phase::Listen;
        self.said.clear();
        self.before.clear();
        (self.quiet, self.alone, self.over, self.part_at) = (0, 0, 0, 0);
        self.job += 1;
        self.asked = false;
        self.text = None;
        if let Some(g) = &self.gate {
            g.reset();
        }
    }

    fn open_mic(&mut self) -> bool {
        if self.afar.is_some() {
            self.raw.clear();
            self.open = true;
        }
        if self.hears() {
            return true;
        }
        let (a, b) = (self.me.clone(), self.me.clone());
        match Mic::open(
            move |p| {
                let _ = a.send(In::Mic(p));
            },
            move || {
                let _ = b.send(In::MicLost);
            },
        ) {
            Ok(m) => {
                self.raw.clear();
                self.clean = Clean::new();
                self.mic = Some(m);
                true
            }
            Err(e) => {
                (self.on)(News::Trouble(e));
                false
            }
        }
    }

    fn talk(&mut self) {
        if self.talking {
            return;
        }
        if self.gate.is_none() {
            match Gate::new() {
                Ok(g) => self.gate = Some(g),
                Err(e) => {
                    (self.on)(News::Trouble(e));
                    return;
                }
            }
        }
        if !self.open_mic() {
            return;
        }
        // both models come now, while the first words are being said
        let _ = self.ears.send(Hear { job: 0, pcm: Vec::new(), last: false, ear: self.set.ear });
        let _ = self.mouth.send(Speak { turn: 0, id: 0, text: String::new(), lang: self.set.lang, voice: 0, speed: 1.0 });
        self.talking = true;
        self.listen();
    }

    fn end(&mut self) {
        self.talking = false;
        self.drop_answer();
        self.listen();
        self.gate = None;
        self.rest();
    }

    /// Outside a conversation: the microphone is open for the wake word or not at
    /// all.
    fn rest(&mut self) {
        if self.talking {
            return;
        }
        if !self.set.wake {
            self.waker = None;
            self.mic = None;
            self.open = false;
            return;
        }
        if self.waker.is_none() {
            match Waker::new() {
                Ok(w) => self.waker = Some(w),
                Err(e) => {
                    self.set.wake = false;
                    self.mic = None;
                    (self.on)(News::Trouble(e));
                    return;
                }
            }
        }
        if !self.open_mic() {
            self.set.wake = false;
        }
    }

    /// The next 32 ms of what's in the room.
    fn step(&mut self, w: &[f32]) {
        if !self.talking {
            if self.waker.as_ref().is_some_and(|k| k.push(w)) {
                self.talk();
                if self.talking {
                    (self.on)(News::Woke);
                }
            }
            return;
        }
        let Some(gate) = &self.gate else { return };
        let on = gate.push(w);
        if matches!(self.phase, Phase::Listen | Phase::Hear) {
            self.see(w);
        }
        match self.phase {
            Phase::Listen => {
                self.keep(w);
                if on {
                    self.said = self.before.drain(..).collect();
                    (self.quiet, self.part_at) = (0, self.said.len());
                    self.phase = Phase::Hear;
                } else {
                    self.alone += w.len();
                    if self.alone >= ALONE {
                        self.end();
                        (self.on)(News::Over);
                    }
                }
            }
            Phase::Hear => {
                self.said.extend_from_slice(w);
                if on {
                    self.quiet = 0;
                    if self.asked {
                        // they went on: what was worked out isn't all of it
                        self.asked = false;
                        self.text = None;
                        self.job += 1;
                    }
                } else {
                    self.quiet += w.len();
                }
                let long = self.said.len() > LONGEST;
                if (self.quiet >= PAUSE || long) && !self.asked {
                    self.asked = true;
                    self.job += 1;
                    let _ = self.ears.send(Hear { job: self.job, pcm: self.said.clone(), last: true, ear: self.set.ear });
                } else if !self.asked && !self.part_busy && self.said.len() > self.part_at + secs(6) && self.said.len() < secs(250) {
                    self.part_at = self.said.len();
                    self.part_busy = true;
                    let _ = self.ears.send(Hear { job: self.job, pcm: self.said.clone(), last: false, ear: self.set.ear });
                }
                self.settle();
            }
            Phase::Wait | Phase::Speak => {
                if !self.set.interrupt {
                    return;
                }
                self.keep(w);
                // what's left of its own voice is faint beside yours
                let loud = rms(w);
                if on && loud > 0.008 && loud > self.loud_out * 0.12 {
                    self.over += w.len();
                } else {
                    self.over = self.over.saturating_sub(w.len());
                }
                if self.over >= OVER {
                    self.drop_answer();
                    (self.on)(News::Interrupted);
                    let said: Vec<f32> = self.before.drain(..).collect();
                    self.job += 1;
                    (self.asked, self.text, self.quiet, self.over) = (false, None, 0, 0);
                    self.part_at = said.len();
                    self.said = said;
                    self.phase = Phase::Hear;
                }
            }
        }
    }

    fn keep(&mut self, w: &[f32]) {
        self.before.extend(w);
        // over its own voice yours is noticed later
        let most = if self.phase == Phase::Listen { BEFORE } else { BEFORE + OVER + secs(5) };
        while self.before.len() > most {
            self.before.pop_front();
        }
    }

    /// Long enough quiet, and the words are in: that's what was said.
    fn settle(&mut self) {
        if !self.asked || (self.quiet < END && self.said.len() <= LONGEST) {
            return;
        }
        let Some(text) = self.text.take() else { return };
        if text.chars().filter(|c| c.is_alphanumeric()).count() < 2 && !text.chars().any(|c| c as u32 > 0x2e80) {
            // a cough, a door
            self.listen();
            return;
        }
        self.said.clear();
        self.before.clear();
        self.phase = Phase::Wait;
        self.over = 0;
        (self.on)(News::Heard(text));
    }

    fn see(&mut self, pcm: &[f32]) {
        // the ring on a phone is drawn there
        if self.afar.is_some() {
            return;
        }
        if self.eye.push(pcm) {
            self.used = Instant::now();
            if let Ok(mut l) = LOOK.lock() {
                *l = Some(self.eye.look.clone());
            }
        }
    }

    fn tick(&mut self) {
        let seen = self.used.elapsed() > Duration::from_millis(90);
        if (seen || self.phase == Phase::Wait) && self.eye.look != Look::default() {
            self.eye.quiet();
            if self.afar.is_none()
                && let Ok(mut l) = LOOK.lock()
            {
                *l = Some(self.eye.look.clone());
            }
        }
        // the loudspeaker is let go of a moment after the last word
        if !self.talking && self.out.is_some() && self.making == 0 && self.phase == Phase::Listen && self.used.elapsed() > Duration::from_secs(2) {
            self.out = None;
        }
    }

    fn show(&mut self) {
        let mode = match (self.talking, self.phase) {
            (true, Phase::Listen) => Mode::Listening,
            (true, Phase::Hear) => Mode::Hearing,
            (_, Phase::Wait) => Mode::Thinking,
            (_, Phase::Speak) => Mode::Speaking,
            (false, _) if self.mic.is_some() => Mode::Asleep,
            (false, _) => Mode::Off,
        };
        if mode != self.mode {
            self.mode = mode;
            (self.on)(News::Mode(mode));
        }
    }
}

//! The Assistant, asked from a phone that's linked to this computer (the Phone module
//! has the line: `tubcal_core::far`). The model, the rooms and the voice are here; the
//! screen, the player, the microphone and the loudspeaker are the phone's. So what's
//! opened or played goes there (`Hands`) and what's said is heard there (`voice::Afar`).
//!
//! One line is one conversation on the phone's screen. All of it is on the interface
//! thread. When the line breaks, an answer that's coming is still finished and written
//! down: it's in the conversation when the phone is back.
//!
//! The phone says: `{id?, private, there}` to begin, then `{ask, aloud, there}`,
//! `{stop}`, `{yes}`, `{no}`, `{change}`, `{fresh}`, `{open: id}`, `{past: words}`,
//! `{delete: id}`, `{clear}`, `{slip: n}`, `{did: n, ok, words, there}`, `{talk, over}`,
//! `{end}`, `{played: {began, dry, loud}}`, and sound (16 kHz, 16 bit).
//!
//! It hears: `{talk: {id, title, lines, tries}}`, `{add}`, `{live}`, `{unlive}`,
//! `{doing}`, `{busy}`, `{mode}`, `{heard}`, `{trouble, act}`, `{waiting}`, `{past}`,
//! `{act, n, …}`, `{began}`, `{say, rate, samples}` with its sound after it, `{hush}`.

use crate::keep::{self, Line, Talk, Who};
use crate::langs::Answer;
use crate::meant;
use crate::mind::host::Stop;
use crate::mind::talk::{Call, Step};
use crate::mind::words::{self, Sentences};
use crate::prefs::prefs;
use crate::room::{self, line};
use crate::tools::{self, Desk, Hands, Pending, Shown};
use crate::voice::{Afar, Aloud, Cmd, Mode, News, Set};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tubcal_core::far::{Answers, Out, Sent};
use tubcal_core::{ask, catalogue, fmt, local, pool, shell};

pub struct Far;

thread_local! {
    static ALL: RefCell<HashMap<u64, Rc<Session>>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

/// What it says when the phone can't be reached.
const GONE: &str = "The phone isn't connected any more.";

struct Turn {
    id: u64,
    stop: Arc<Stop>,
    text: String,
    sentences: Sentences,
    aloud: bool,
    used: Rc<RefCell<Vec<Shown>>>,
    drawn: Instant,
}

struct Session {
    id: u64,
    out: Out,
    /// The phone is on the line.
    on: Cell<bool>,
    /// A private session there: nothing of it is kept here.
    private: Cell<bool>,
    talk: Rc<RefCell<Talk>>,
    turn: RefCell<Option<Turn>>,
    number: Cell<u64>,
    waits: RefCell<Option<Pending>>,
    /// What the same answer wants a yes for after that one.
    next: RefCell<std::collections::VecDeque<Pending>>,
    /// The phone's screen and player: `{room, playing: {title, from, at, long, paused}}`.
    there: RefCell<Value>,
    /// What it was asked to do, until it says how that went.
    acts: RefCell<HashMap<u64, ask::Done<String>>>,
    voice: RefCell<Option<Afar>>,
    /// A conversation aloud goes on.
    aloud: Cell<bool>,
}

fn session(id: u64) -> Option<Rc<Session>> {
    ALL.with(|a| a.borrow().get(&id).cloned())
}

/// Another screen went on with a conversation: whoever else has it open gets it.
pub fn spread(t: &Talk, but: Option<u64>) {
    let all: Vec<Rc<Session>> = ALL.with(|a| a.borrow().values().filter(|s| Some(s.id) != but).cloned().collect());
    for s in all {
        if s.on.get() && s.turn.borrow().is_none() && s.talk.borrow().id == t.id {
            *s.talk.borrow_mut() = t.clone();
            s.show();
        }
    }
}

impl Answers for Far {
    fn state(&self) -> Value {
        let p = prefs();
        let speaks = room::can_speak();
        json!({
            "ready": p.ready,
            "trouble": if p.ready { "" } else { "The Assistant isn't set up on the computer yet. Open it there once." },
            "mind": p.model, "hears": speaks, "speaks": speaks,
        })
    }

    fn line(&self, ask: Value, out: Out) -> Box<dyn FnMut(Sent)> {
        let id = NEXT.with(|n| n.replace(n.get() + 1));
        let s = Rc::new(Session {
            id,
            out,
            on: Cell::new(true),
            private: Cell::new(ask["private"] == true),
            talk: Rc::new(RefCell::new(Talk::new())),
            turn: RefCell::default(),
            number: Cell::new(0),
            waits: RefCell::default(),
            next: RefCell::default(),
            there: RefCell::new(ask["there"].clone()),
            acts: RefCell::default(),
            voice: RefCell::default(),
            aloud: Cell::new(false),
        });
        ALL.with(|a| a.borrow_mut().insert(id, s.clone()));
        if prefs().ready {
            room::warm();
        }
        match ask["id"].as_str().filter(|i| !i.is_empty()) {
            Some(i) => s.open(i),
            None => s.show(),
        }
        Box::new(move |x| match x {
            Sent::Words(v) => s.told(v),
            Sent::Bytes(b) => {
                if let Some(v) = &*s.voice.borrow() {
                    v.heard(b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32768.0).collect());
                }
            }
            Sent::End => s.left(),
        })
    }
}

/// The phone, as the tools reach it.
struct There(u64);

impl Hands for There {
    fn on_screen(&self) -> Option<&'static str> {
        let s = session(self.0)?;
        let there = s.there.borrow();
        catalogue::choice(there["room"].as_str()?).map(|c| c.id)
    }

    fn playing(&self) -> Option<shell::Playing> {
        let s = session(self.0)?;
        let there = s.there.borrow();
        let p = there.get("playing").filter(|p| p.is_object())?;
        let words = |k: &str| p[k].as_str().unwrap_or_default().to_string();
        Some(shell::Playing { title: words("title"), from: words("from"), at: p["at"].as_f64().unwrap_or(0.0), long: p["long"].as_f64().unwrap_or(0.0), paused: p["paused"] == true })
    }

    fn act(&self, mut act: Value, done: ask::Done<String>) {
        let Some(s) = session(self.0).filter(|s| s.on.get()) else { return done(Err(GONE.into())) };
        let n = s.count();
        act["n"] = json!(n);
        s.acts.borrow_mut().insert(n, done);
        s.out.say(act);
        // it may have to look something up before it plays
        slint::Timer::single_shot(Duration::from_secs(25), move || {
            let late = s.acts.borrow_mut().remove(&n);
            if let Some(done) = late {
                done(Err("The phone didn't say whether it worked.".into()));
            }
        });
    }
}

fn mode_word(m: Mode) -> &'static str {
    match m {
        Mode::Off | Mode::Asleep => "off",
        Mode::Listening => "listening",
        Mode::Hearing => "hearing",
        Mode::Thinking => "thinking",
        Mode::Speaking => "speaking",
    }
}

impl Session {
    fn count(&self) -> u64 {
        self.number.set(self.number.get() + 1);
        self.number.get()
    }

    fn say(&self, v: Value) {
        if self.on.get() {
            self.out.say(v);
        }
    }

    // ── what the phone says ─────────────────────────────────────────────────

    fn told(self: &Rc<Self>, v: Value) {
        if v["there"].is_object() {
            *self.there.borrow_mut() = v["there"].clone();
        }
        let words = |k: &str| v[k].as_str().map(str::trim).filter(|w| !w.is_empty()).map(str::to_string);
        if let Some(n) = v["did"].as_u64() {
            let done = self.acts.borrow_mut().remove(&n);
            if let Some(done) = done {
                let said = ask::short(v["words"].as_str().unwrap_or_default(), 600);
                done(if v["ok"] == true { Ok(said) } else { Err(if said.is_empty() { "The phone couldn't do it.".into() } else { said }) });
            }
        } else if let Some(p) = v.get("played") {
            if let Some(voice) = &*self.voice.borrow() {
                voice.played(p["began"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect(), p["dry"].as_u64(), p["loud"].as_f64().unwrap_or(0.0) as f32);
            }
        } else if let Some(t) = words("ask") {
            self.asked(&t, v["aloud"] == true);
        } else if v["stop"] == true {
            self.stop(true);
        } else if v["yes"] == true {
            self.yes(None);
        } else if v["no"] == true {
            self.no(None);
        } else if v["change"] == true {
            self.change();
        } else if v["fresh"] == true {
            self.begin(Talk::new());
        } else if let Some(id) = words("open") {
            self.open(&id);
        } else if v.get("past").is_some() {
            self.past(words("past").unwrap_or_default());
        } else if let Some(id) = words("delete") {
            if self.talk.borrow().id == id {
                self.begin(Talk::new());
            }
            room::drop_talk(&id);
        } else if v["clear"] == true {
            self.begin(Talk::new());
            room::clear_all();
        } else if let Some(n) = v["slip"].as_u64() {
            self.slip(n as usize);
        } else if v["talk"] == true {
            self.talk_aloud(v["over"] == true);
        } else if v["end"] == true {
            self.end();
        }
    }

    /// The line is gone. An answer that's coming is still finished.
    fn left(&self) {
        self.on.set(false);
        self.aloud.set(false);
        *self.voice.borrow_mut() = None;
        *self.waits.borrow_mut() = None;
        let acts: Vec<ask::Done<String>> = self.acts.borrow_mut().drain().map(|x| x.1).collect();
        acts.into_iter().for_each(|done| done(Err(GONE.into())));
        if let Some(t) = self.turn.borrow_mut().as_mut() {
            t.aloud = false;
        } else {
            ALL.with(|a| a.borrow_mut().remove(&self.id));
        }
    }

    // ── the conversation ────────────────────────────────────────────────────

    fn line(&self, l: &Line) -> Value {
        let shown = if l.who == Who::It { words::without_refs(&l.text) } else { l.text.clone() };
        let t = self.talk.borrow();
        let slips: Vec<Value> = l
            .refs
            .iter()
            .filter_map(|n| {
                let r = t.refs.get(n.wrapping_sub(1))?;
                let note = [r.from.clone(), tools::when(r.at)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
                Some(json!({ "n": n, "room": r.room, "title": r.title, "note": note }))
            })
            .take(6)
            .collect();
        json!({
            "who": match l.who { Who::You => "you", Who::It => "it", Who::Note => "note" },
            "words": if l.who == Who::It { room::marked(&shown) } else { shown.clone() }, "plain": shown, "at": l.at, "slips": slips,
        })
    }

    /// All of it, as the phone's page shows it.
    fn show(&self) {
        let p = prefs();
        let lines: Vec<Line> = self.talk.borrow().lines.iter().filter(|l| !l.text.is_empty()).cloned().collect();
        let lines: Vec<Value> = lines.iter().map(|l| self.line(l)).collect();
        let (id, title) = {
            let t = self.talk.borrow();
            (t.id.clone(), t.title.clone())
        };
        self.say(json!({ "talk": { "id": id, "title": title, "lines": lines, "tries": room::tries(&p) }, "state": Far.state() }));
        self.waiting();
    }

    fn begin(self: &Rc<Self>, t: Talk) {
        self.stop(true);
        *self.waits.borrow_mut() = None;
        self.next.borrow_mut().clear();
        *self.talk.borrow_mut() = t;
        self.show();
    }

    fn open(self: &Rc<Self>, id: &str) {
        let (me, id) = (self.clone(), id.to_string());
        pool::interactive(move || keep::open(&id), move |t| {
            if !me.on.get() {
                return;
            }
            match t {
                Some(t) => me.begin(t),
                None => {
                    me.begin(Talk::new());
                    me.trouble("That conversation is no longer here.", "");
                }
            }
        });
    }

    fn past(self: &Rc<Self>, words: String) {
        let me = self.clone();
        pool::interactive(
            move || {
                let all = if words.is_empty() { keep::all() } else { keep::find(&words) };
                (words, all)
            },
            move |(words, all): (String, Vec<keep::Entry>)| {
                let all: Vec<Value> = all.iter().take(400).map(|e| json!({ "id": e.id, "title": e.title, "at": e.at, "day": room::day(e.at) })).collect();
                me.say(json!({ "past": all, "words": words }));
            },
        );
    }

    fn add(&self, l: Line) {
        if !l.text.is_empty() {
            self.say(json!({ "add": self.line(&l) }));
        }
        self.talk.borrow_mut().lines.push(l);
    }

    fn write_down(&self) {
        if self.private.get() || local::private() {
            return;
        }
        let t = {
            let mut t = self.talk.borrow_mut();
            room::named(&mut t);
            t.clone()
        };
        self.say(json!({ "title": t.title, "id": t.id }));
        room::went_on(&t);
        spread(&t, Some(self.id));
        pool::bg(move || keep::write(&t), |()| room::changed());
    }

    fn doing(&self, what: &str) {
        self.say(json!({ "doing": what }));
    }

    fn trouble(&self, what: &str, act: &str) {
        self.say(json!({ "trouble": what, "act": act }));
    }

    fn desk(self: &Rc<Self>) -> Rc<Desk> {
        let turn = self.turn.borrow();
        let (me, waits) = (self.clone(), self.clone());
        Rc::new(Desk {
            hands: Some(Rc::new(There(self.id))),
            aloud: turn.as_ref().is_some_and(|t| t.aloud) || self.aloud.get(),
            talk: self.talk.clone(),
            off: prefs().off,
            doing: Rc::new(move |d| me.doing(&room::words_of(&d))),
            waits: Rc::new(move |p| waits.wait(p)),
            used: turn.as_ref().map(|t| t.used.clone()).unwrap_or_default(),
        })
    }

    fn asked(self: &Rc<Self>, text: &str, aloud: bool) {
        if self.answered(text) {
            return;
        }
        self.put(text, aloud, "");
    }

    /// Whether it was the yes or the no that something waits for.
    fn answered(self: &Rc<Self>, text: &str) -> bool {
        if self.waits.borrow().is_none() {
            return false;
        }
        let said = self.aloud.get().then_some(text);
        match prefs().lang().answer(text) {
            Some(Answer::Yes) => self.yes(said),
            Some(Answer::No) => self.no(said),
            None => return false,
        }
        true
    }

    fn put(self: &Rc<Self>, text: &str, aloud: bool, aside: &str) {
        let p = prefs();
        if !p.ready {
            return self.trouble("The Assistant isn't set up on the computer yet. Open it there once.", "");
        }
        self.stop(true);
        self.trouble("", "");
        let l = room::asked(text, self.aloud.get(), aside, || format!(" They ask from their phone: what you open or play is on its screen.{}", room::now_there(&self.desk(), &p, false)));
        self.add(l);
        let aloud = (aloud || self.aloud.get()) && self.voiced();
        let id = self.count();
        let stop = Arc::new(Stop::default());
        *self.turn.borrow_mut() = Some(Turn { id, stop: stop.clone(), text: String::new(), sentences: Sentences::default(), aloud, used: Rc::default(), drawn: Instant::now() });
        if aloud {
            self.tell(Cmd::Turn(id));
        }
        self.doing("");
        self.say(json!({ "busy": true }));
        let (talk, me) = (self.talk.clone(), self.id);
        let all = |reach| room::messages(&talk.borrow(), room::system(&p), reach);
        room::think(&p, &self.desk(), all, text, aside, stop, move |x| {
            if let Some(s) = session(me) {
                s.step(id, x);
            }
        });
    }

    fn step(self: &Rc<Self>, id: u64, s: Step) {
        if self.turn.borrow().as_ref().map(|t| t.id) != Some(id) {
            return;
        }
        match s {
            Step::Words(w) => {
                let (said, live) = {
                    let mut t = self.turn.borrow_mut();
                    let Some(t) = t.as_mut() else { return };
                    t.text.push_str(&w);
                    let said = if t.aloud { t.sentences.push(&w) } else { Vec::new() };
                    // the line carries all of it each time, so not too often
                    let live = (t.drawn.elapsed() > Duration::from_millis(90)).then(|| words::without_refs(&t.text)).filter(|w| !w.trim().is_empty());
                    if live.is_some() {
                        t.drawn = Instant::now();
                    }
                    (said, live)
                };
                said.into_iter().for_each(|s| self.sentence(id, s));
                if let Some(w) = live {
                    self.say(json!({ "live": room::marked(&w) }));
                }
            }
            Step::Aside => {
                let rest = {
                    let mut t = self.turn.borrow_mut();
                    let Some(t) = t.as_mut() else { return };
                    t.text.clear();
                    t.sentences.rest().filter(|_| t.aloud)
                };
                if let Some(r) = rest {
                    self.sentence(id, r);
                }
                self.say(json!({ "unlive": true }));
            }
            Step::Call(Call { name, args, answer }) => {
                if tubcal_core::driven() {
                    eprintln!("assistant, a phone: {name} {args}");
                }
                self.desk().run(
                    &name,
                    &args,
                    Box::new(move |s| {
                        if tubcal_core::driven() {
                            eprintln!("assistant, a phone: -> {}", ask::short(&s, 400));
                        }
                        let _ = answer.send(s);
                    }),
                );
            }
            Step::Done(res) => self.done(id, res),
        }
    }

    fn done(self: &Rc<Self>, id: u64, res: Result<Vec<Value>, String>) {
        let Some(mut t) = self.turn.borrow_mut().take() else { return };
        if t.aloud {
            if let Some(r) = t.sentences.rest() {
                self.sentence(id, r);
            }
            self.tell(Cmd::Said(id));
        }
        self.doing("");
        self.say(json!({ "unlive": true }));
        match res {
            Ok(mut steps) => {
                steps.pop();
                self.finish(&t, steps);
            }
            Err(e) => {
                if t.text.trim().is_empty() { self.write_down() } else { self.finish(&t, Vec::new()) }
                let (e, _) = room::excuse(e);
                self.trouble(&e, "");
            }
        }
        self.say(json!({ "busy": false }));
        if !self.on.get() {
            ALL.with(|a| a.borrow_mut().remove(&self.id));
        }
    }

    fn finish(&self, t: &Turn, steps: Vec<Value>) {
        let text = t.text.trim().to_string();
        if !text.is_empty() {
            let refs = room::rests_on(&text, &t.used.borrow(), &self.talk.borrow());
            self.add(Line { who: Who::It, text, at: fmt::now(), refs, steps, ..Default::default() });
        }
        self.write_down();
    }

    /// Lets go of the answer that's coming. What it said so far stays, if it's worth it.
    fn stop(&self, quiet: bool) {
        let Some(t) = self.turn.borrow_mut().take() else {
            if quiet {
                self.tell(Cmd::Hush);
            }
            return;
        };
        t.stop.stop();
        if t.aloud && quiet {
            self.tell(Cmd::Hush);
        }
        self.say(json!({ "unlive": true, "busy": false }));
        if t.text.trim().chars().count() > 12 {
            self.finish(&Turn { text: format!("{}…", t.text.trim()), ..t }, Vec::new());
        }
        self.doing("");
    }

    /// What an answer came from, opened on the phone.
    fn slip(self: &Rc<Self>, n: usize) {
        let r = self.talk.borrow().refs.get(n.wrapping_sub(1)).cloned();
        let Some(r) = r else { return };
        let item = tools::rooms(&[]).into_iter().find(|k| k.id == r.room).and_then(|k| k.source.afar(&r.id));
        let Some(item) = item else { return self.trouble("The phone can't open this one. It's on the computer.", "") };
        let me = self.clone();
        There(self.id).act(
            json!({ "act": "open", "room": r.room, "item": item }),
            Box::new(move |res| {
                if let Err(e) = res {
                    me.trouble(&e, "");
                }
            }),
        );
    }

    // ── what waits for a yes ────────────────────────────────────────────────

    fn wait(&self, p: Pending) {
        // nobody there to say yes
        if self.on.get() {
            if matches!(p, Pending::Plan { after: true, .. }) && self.waits.borrow().is_some() {
                return self.next.borrow_mut().push_back(p);
            }
            self.next.borrow_mut().clear();
            *self.waits.borrow_mut() = Some(p);
            self.waiting();
        }
    }

    fn waiting(&self) {
        let w = self.waits.borrow().clone();
        let what = |room: &str| tools::rooms(&[]).into_iter().find(|k| k.id == room);
        self.say(json!({ "waiting": match w {
            None => Value::Null,
            Some(Pending::Letter { room, letter }) => json!({
                "kind": "letter", "room": room,
                "what": what(room).and_then(|k| k.source.writer()).map(|w| crate::prefs::capital(w.what())).unwrap_or_default(),
                "to": letter.to.iter().map(|p| if p.note.is_empty() || p.note == p.name { p.name.clone() } else { format!("{} ({})", p.name, p.note) }).collect::<Vec<_>>().join(", "),
                "subject": letter.subject, "words": letter.words,
            }),
            Some(Pending::Search { room, words }) => json!({
                "kind": "search", "room": room, "what": what(room).and_then(|k| k.source.site()).unwrap_or_default(), "words": words,
            }),
            Some(Pending::Plan { room, plan, .. }) => json!({
                "kind": "plan", "room": room, "what": tools::plan_ask(&plan), "yes": tools::plan_yes(plan.what),
                "subject": plan.title, "words": plan.when, "was": plan.was, "more": plan.more, "warn": plan.warn,
            }),
        } }));
    }

    fn yes(self: &Rc<Self>, said: Option<&str>) {
        let Some(p) = self.waits.borrow_mut().take() else { return };
        let (me, said) = (self.clone(), said.map(str::to_string));
        match p {
            Pending::Letter { room, letter } => {
                let writer = tools::rooms(&prefs().off).into_iter().find(|k| k.id == room).and_then(|k| k.source.writer());
                let Some(w) = writer else { return self.waiting() };
                self.say(json!({ "sending": true }));
                let to = letter.to.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(", ");
                let back = letter.clone();
                self.stop(true);
                w.send(
                    letter,
                    Box::new(move |res| {
                        match &res {
                            Ok(how) => me.note(&format!("Sent to {to}."), said.as_deref(), &format!("{} the letter was sent. {how} Tell them in a few words.", room::AGREED)),
                            Err(e) => {
                                // it's still here to try again
                                *me.waits.borrow_mut() = Some(Pending::Letter { room, letter: back });
                                me.note(&format!("It wasn't sent: {e}"), said.as_deref(), &format!("Sending the letter failed: {e} Tell them."));
                            }
                        }
                        me.waiting();
                    }),
                );
            }
            Pending::Search { room, words } => {
                self.waiting();
                self.stop(true);
                self.desk().agreed(
                    room,
                    &words,
                    Box::new(move |found| {
                        let aside = format!("(The user agreed to the search. It brought:\n{found}\n\nAnswer with this what they asked before.)");
                        me.put(said.as_deref().unwrap_or(""), false, &aside);
                    }),
                );
            }
            Pending::Plan { room, plan, .. } => {
                self.stop(true);
                let (note, aside) = tools::kept(room, &plan);
                self.ended(&note, said.as_deref(), &aside);
            }
        }
    }

    /// How one ended, and the question about the one after it (room.rs has the same).
    fn ended(self: &Rc<Self>, note: &str, said: Option<&str>, aside: &str) {
        let next = self.next.borrow_mut().pop_front();
        let ask = match &next {
            Some(Pending::Plan { plan, .. }) => tools::plan_question(plan),
            _ => String::new(),
        };
        if next.is_some() {
            *self.waits.borrow_mut() = next;
        }
        self.waiting();
        self.note(note, said, &tools::and_next(aside, &ask));
        if said.is_none() && !ask.is_empty() {
            self.add(line(Who::It, &ask, ""));
            self.write_down();
        }
    }

    /// Writes down what became of a letter, and in a conversation aloud says it.
    fn note(self: &Rc<Self>, note: &str, said: Option<&str>, aside: &str) {
        match said.filter(|_| self.on.get()) {
            Some(s) => {
                let l = line(Who::Note, note, "");
                self.put(s, true, &format!("({aside})"));
                self.add(l);
            }
            None => {
                self.add(line(Who::Note, note, room::brief(aside)));
                self.write_down();
            }
        }
    }

    fn no(self: &Rc<Self>, said: Option<&str>) {
        let Some(p) = self.waits.borrow_mut().take() else { return };
        self.ended(p.refused(), said, "The user said no, and nothing was done. Say all right in a word or two.");
    }

    /// The letter goes to the room's own composer, on the phone.
    fn change(self: &Rc<Self>) {
        let Some(p) = self.waits.borrow_mut().take() else { return };
        self.waiting();
        let Pending::Letter { room, letter } = p else { return };
        let Some(k) = tools::rooms(&prefs().off).into_iter().find(|k| k.id == room) else { return };
        let answers = (!letter.answers.is_empty()).then(|| k.source.afar(&letter.answers)).flatten().unwrap_or(Value::Null);
        let to: Vec<Value> = letter.to.iter().map(|p| json!({ "to": p.to, "name": p.name })).collect();
        let me = self.clone();
        let (name, back) = (k.name, letter.clone());
        There(self.id).act(
            json!({ "act": "write", "room": room, "to": to, "subject": letter.subject, "words": letter.words, "answers": answers }),
            Box::new(move |res| match res {
                Ok(_) => me.note(&format!("Moved to {name} to finish there."), None, ""),
                Err(e) => {
                    *me.waits.borrow_mut() = Some(Pending::Letter { room, letter: back });
                    me.waiting();
                    me.trouble(&e, "");
                }
            }),
        );
    }

    // ── aloud ───────────────────────────────────────────────────────────────

    fn tell(&self, c: Cmd) {
        if let Some(v) = &*self.voice.borrow() {
            v.tell(c);
        }
    }

    /// There's a voice for this line. Made when it's first wanted: its models take
    /// memory.
    fn voiced(&self) -> bool {
        if self.voice.borrow().is_some() {
            return true;
        }
        if !self.on.get() || !room::can_speak() {
            return false;
        }
        let p = prefs();
        let set = Set { lang: p.lang().code, ear: p.lang().ear(p.fine), voice: p.speaker, speed: p.speed, wake: false, interrupt: false };
        let (id, out) = (self.id, self.out.clone());
        let news = move |n: News| {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(s) = session(id) {
                    s.news(n);
                }
            });
        };
        let aloud = move |a: Aloud| match a {
            Aloud::Say { id, pcm, rate } => {
                out.say(json!({ "say": id, "rate": rate, "samples": pcm.len() }));
                let bytes: Vec<u8> = pcm.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
                // in pieces: the first of them can sound while the rest comes
                bytes.chunks(48 * 1024).for_each(|b| out.bytes(b.to_vec()));
            }
            Aloud::Hush => out.say(json!({ "hush": true })),
        };
        *self.voice.borrow_mut() = Some(Afar::new(set, news, aloud));
        true
    }

    fn sentence(&self, turn: u64, text: String) {
        let id = self.count();
        self.tell(Cmd::Say { turn, id, text });
    }

    /// The ring was pressed there. `over`: the phone doesn't hear itself, so it can be
    /// spoken over.
    fn talk_aloud(self: &Rc<Self>, over: bool) {
        if !self.voiced() {
            return self.trouble("The Assistant's hearing and voice aren't on the computer. Add them there, in Settings → Assistant.", "");
        }
        let p = prefs();
        self.tell(Cmd::Set(Set { lang: p.lang().code, ear: p.lang().ear(p.fine), voice: p.speaker, speed: p.speed, wake: false, interrupt: p.interrupt && over }));
        self.trouble("", "");
        self.stop(true);
        self.aloud.set(true);
        self.tell(Cmd::Talk);
    }

    fn end(&self) {
        self.aloud.set(false);
        self.tell(Cmd::End);
        self.stop(false);
    }

    fn news(self: &Rc<Self>, n: News) {
        match n {
            News::Mode(m) => {
                if matches!(m, Mode::Off | Mode::Asleep) {
                    self.aloud.set(false);
                }
                self.say(json!({ "mode": mode_word(m) }));
            }
            News::Woke => {}
            News::Partly(t) => self.say(json!({ "heard": t })),
            News::Heard(t) => {
                self.say(json!({ "heard": "" }));
                if self.answered(&t) {
                    return;
                }
                match meant::bye(&t) {
                    true => self.end(),
                    false => self.put(&t, true, ""),
                }
            }
            News::Interrupted => self.stop(false),
            News::Began(id) => self.say(json!({ "began": id })),
            News::Over => {}
            News::Trouble(e) => self.trouble(&e, ""),
        }
    }
}

//! How the Assistant is set: the "assistant" key of desktop.json, and its section
//! of Settings.

use crate::langs::{self, LANGS, Lang};
use crate::mind::host::{self, Host, Model};
use crate::mind::own;
use crate::voice::{self, Cmd, Set};
use crate::{AssistSet, RoomSwitch, fetch, keep, room, setup, speech, ui};
use serde::{Deserialize, Serialize};
use serde_json::json;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tubcal_core::{Choice, ask, catalogue, local, nav, pool, shell, toast};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// It was set up: there's a language and a model.
    pub ready: bool,
    pub lang: String,
    pub model: String,
    pub thinks: bool,
    pub tools: bool,
    pub reach: u64,
    /// The model is in Tubcal's own Ollama, not the computer's.
    pub own: bool,
    /// It hears and speaks.
    pub voice: bool,
    /// With the larger model, where its language has one.
    pub fine: bool,
    pub speaker: i32,
    pub speed: f32,
    pub wake: bool,
    pub interrupt: bool,
    pub aloud: bool,
    /// Rooms it doesn't know of.
    pub off: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            ready: false,
            lang: langs::system().code.into(),
            model: String::new(),
            thinks: false,
            tools: true,
            reach: 8192,
            own: false,
            voice: true,
            fine: false,
            speaker: 0,
            speed: 1.0,
            wake: false,
            interrupt: true,
            aloud: false,
            off: Vec::new(),
        }
    }
}

impl Prefs {
    pub fn lang(&self) -> &'static Lang {
        langs::lang(&self.lang)
    }
    pub fn model(&self) -> Model {
        Model { name: self.model.clone(), size: 0, tools: self.tools, thinks: self.thinks, reach: self.reach }
    }
    /// Where the model is. Starts Tubcal's own Ollama if it's there: not on the
    /// interface thread.
    pub fn host(&self) -> Result<Host, String> {
        if self.own { own::host() } else { Ok(host::system()) }
    }
}

thread_local! {
    static PREFS: RefCell<Prefs> = RefCell::new(serde_json::from_value(local::get("assistant")).unwrap_or_default());
    static WAKING: Cell<bool> = const { Cell::new(false) };
    /// Another hearing model is on its way: how to stop it.
    static HEARING: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

pub fn prefs() -> Prefs {
    PREFS.with(|p| p.borrow().clone())
}

/// `f` changes a copy and calls nothing of ours.
pub fn change(f: impl FnOnce(&mut Prefs)) {
    let p = PREFS.with(|p| {
        let mut p = p.borrow_mut();
        f(&mut p);
        p.clone()
    });
    local::set("assistant", json!(p));
    apply();
}

/// Tells the voice how it's set.
pub fn apply() {
    let p = prefs();
    if p.ready && p.voice && speech::ready(p.lang(), p.fine) {
        voice::start(room::on_news);
        voice::tell(Cmd::Set(Set { lang: p.lang().code, ear: p.lang().ear(p.fine), voice: p.speaker, speed: p.speed, wake: p.wake && speech::wake_ready(), interrupt: p.interrupt }));
    }
    show();
}

pub const SPEAKERS: [&str; speech::VOICES as usize] = ["Voice 1", "Voice 2", "Voice 3", "Voice 4", "Voice 5", "Voice 6", "Voice 7", "Voice 8", "Voice 9", "Voice 10"];

fn g() -> AssistSet<'static> {
    ui().global::<AssistSet>()
}

fn list<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

pub fn choice(key: &str, label: &str, note: &str) -> Choice {
    Choice { key: key.into(), label: label.into(), note: note.into(), icon: Default::default() }
}

pub fn langs_list() -> ModelRc<Choice> {
    list(LANGS.iter().map(|l| choice(l.code, l.own, if l.own == l.name { "" } else { l.name })).collect())
}

/// The rooms it could look in, whether they're on or not.
fn switches() -> Vec<RoomSwitch> {
    let off = prefs().off;
    let icons = tubcal_core::ui().global::<tubcal_core::Icons>();
    ask::sources()
        .into_iter()
        .map(|k| RoomSwitch {
            id: k.id.into(),
            name: k.name.into(),
            icon: catalogue::choice(k.id).map_or_else(|| icons.get_bookmark(), |c| (c.icon)(&icons)),
            words: capital(&yours(k.source.holds())).into(),
            on: !off.iter().any(|o| o == k.id),
            private: k.source.private(),
        })
        .collect()
}

/// A room says to the model what it holds of "theirs"; to you it's yours.
fn yours(t: &str) -> String {
    t.split(' ').map(|w| match w { "their" => "your", "they" => "you", w => w }).collect::<Vec<_>>().join(" ")
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn show() {
    let (p, g) = (prefs(), g());
    let lang = p.lang();
    g.set_ready(p.ready);
    g.set_lang_name(if lang.own == lang.name { lang.own.into() } else { format!("{} ({})", lang.own, lang.name).into() });
    g.set_mind_name(setup::name_of(&p.model).into());
    g.set_mind_line(
        match (p.ready, p.own) {
            (false, _) => "None yet.",
            (_, true) => "Runs in Tubcal's own copy of Ollama, only while Tubcal is open.",
            _ => "Runs in the Ollama that's on this computer.",
        }
        .into(),
    );
    g.set_voice(p.ready && p.voice);
    g.set_speaker(p.speaker.to_string().into());
    g.set_speaker_name(SPEAKERS[p.speaker.clamp(0, speech::VOICES - 1) as usize].into());
    g.set_speed(p.speed);
    g.set_wake(p.wake);
    if !WAKING.with(Cell::get) {
        g.set_wake_line("".into());
    }
    let fetching = HEARING.with(|h| h.borrow().is_some());
    g.set_hearing_busy(fetching);
    if !fetching {
        g.set_hearing_line("".into());
    }
    g.set_hears(list(hears(lang)));
    g.set_hearing(if p.fine { FINE } else { PLAIN }.into());
    g.set_hearing_name(HEARS[p.fine as usize].1.into());
    g.set_interrupt(p.interrupt);
    g.set_aloud(p.aloud);
    g.set_summary(if p.ready { format!("{}, {}", lang.own, setup::name_of(&p.model)).into() } else { "Not set up".into() });
}

const PLAIN: &str = "plain";
const FINE: &str = "fine";
const HEARS: [(&str, &str); 2] = [(PLAIN, "Standard"), (FINE, "More accurate")];

/// The models that could hear this language, where there's more than one.
fn hears(lang: &Lang) -> Vec<Choice> {
    if lang.finer().is_none() {
        return Vec::new();
    }
    HEARS
        .iter()
        .map(|(key, name)| {
            let t = speech::hearing(lang.ear(*key == FINE));
            choice(key, name, &if fetch::here(&t, &speech::store()) { "Here".to_string() } else { fetch::size_words(t.size) })
        })
        .collect()
}

/// Another model to hear with. It's fetched first, and the one in use goes on until
/// it's there.
fn hear_with(fine: bool) {
    let p = prefs();
    let t = speech::hearing(p.lang().ear(fine));
    if p.fine == fine || HEARING.with(|h| h.borrow().is_some()) {
        return;
    }
    if fetch::here(&t, &speech::store()) {
        change(|p| p.fine = fine);
        shown();
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    HEARING.with(|h| *h.borrow_mut() = Some(stop.clone()));
    let size = fetch::size_words(t.size);
    g().set_hearing_busy(true);
    g().set_hearing_line(format!("Downloading {size}…").into());
    pool::bg(
        move || {
            let told = Cell::new(Instant::now());
            fetch::bring(&t, &speech::store(), &|_| true, &stop, &|n| {
                if told.get().elapsed() > Duration::from_millis(250) {
                    told.set(Instant::now());
                    let line = format!("Downloading… {} of {size}", fetch::size_words(n));
                    let _ = slint::invoke_from_event_loop(move || g().set_hearing_line(line.into()));
                }
            })
        },
        move |res| {
            HEARING.with(|h| *h.borrow_mut() = None);
            match res {
                Ok(()) => change(|p| p.fine = fine),
                Err(e) => {
                    if e != fetch::STOPPED {
                        toast::bad(&e);
                    }
                }
            }
            shown();
        },
    );
}

/// Its section is on screen: what takes a look at the disk too.
pub fn shown() {
    show();
    g().set_rooms(list(switches()));
    g().set_clearing(false);
    let p = prefs();
    // what a download brings is about to be used
    let busy = setup::busy();
    pool::bg(
        move || (keep::all().len(), size_of(&crate::folder()), if busy { Vec::new() } else { spare(&p) }),
        |(n, size, spare)| {
            g().set_spare(spare.join(", ").into());
            g().set_kept(n as i32);
            g().set_disk(if size == 0 { "Nothing yet.".into() } else { format!("{} on this computer. It goes when you take the Assistant off in Modules.", fetch::size_words(size)).into() });
        },
    );
}

/// The models Tubcal fetched that nothing uses, by name.
fn spare(p: &Prefs) -> Vec<String> {
    let mut out: Vec<String> = match (own::here(), p.own) {
        (false, _) => Vec::new(),
        // the computer's own answers: this one isn't started just to be asked
        (true, false) => vec!["Tubcal's copy of Ollama, with its models".into()],
        (true, true) => unused(p).unwrap_or_default().iter().map(|m| setup::name_of(m)).collect(),
    };
    for dir in speech::unused(p.lang(), Some(p.fine), p.wake) {
        let name = speech::called(&dir).to_string();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn unused(p: &Prefs) -> Result<Vec<String>, String> {
    Ok(own::host()?.models()?.into_iter().map(|m| m.name).filter(|m| *m != p.model).collect())
}

fn size_of(dir: &std::path::Path) -> u64 {
    let mut sum = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        sum += if m.is_dir() { size_of(&e.path()) } else { m.len() };
    }
    sum
}

/// "Hey Tubcal", on or off. What it needs is fetched the first time.
fn wake(on: bool) {
    if !on || speech::wake_ready() {
        change(|p| p.wake = on);
        return;
    }
    if WAKING.with(|w| w.replace(true)) {
        return;
    }
    g().set_wake(true);
    g().set_wake_line("Downloading…".into());
    let needs = speech::wake_needs();
    let all: u64 = needs.iter().map(|t| t.size).sum();
    pool::bg(
        move || {
            let mut before = 0;
            for t in &needs {
                fetch::bring(t, &speech::store(), &|_| true, &AtomicBool::new(false), &|n| {
                    let share = (before + n) * 100 / all;
                    if n % 9 == 0 {
                        let _ = slint::invoke_from_event_loop(move || g().set_wake_line(format!("Downloading… {share}%").into()));
                    }
                })?;
                before += t.size;
            }
            Ok::<(), String>(())
        },
        |res| {
            WAKING.with(|w| w.set(false));
            match res {
                Ok(()) => change(|p| p.wake = true),
                Err(e) => {
                    toast::bad(&e);
                    show();
                }
            }
        },
    );
}

pub fn init() {
    let g = g();
    g.set_voices(list(SPEAKERS.iter().enumerate().map(|(i, n)| choice(&i.to_string(), n, "")).collect()));
    g.on_set_up(|| {
        setup::open();
        nav::go("assistant");
    });
    g.on_pick_speaker(|k| {
        change(|p| p.speaker = k.parse().unwrap_or(0));
        room::sample();
    });
    g.on_set_speed(|v, done| {
        if done { change(|p| p.speed = (v * 20.0).round() / 20.0) } else { ui().global::<AssistSet>().set_speed(v) }
    });
    g.on_hear(room::sample);
    g.on_pick_hearing(|k| hear_with(k == FINE));
    g.on_stop_hearing(|| HEARING.with(|h| {
        if let Some(stop) = h.borrow().as_ref() {
            stop.store(true, Ordering::Relaxed);
        }
    }));
    g.on_put(|key, on| match key.as_str() {
        "wake" => wake(on),
        "interrupt" => change(|p| p.interrupt = on),
        "aloud" => change(|p| p.aloud = on),
        _ => {}
    });
    g.on_room(|id, on| {
        change(|p| {
            p.off.retain(|o| *o != id.as_str());
            if !on {
                p.off.push(id.to_string());
            }
        });
        ui().global::<AssistSet>().set_rooms(list(switches()));
        room::greet();
        shell::told("assistant");
    });
    g.on_clear(|| {
        room::clear_all();
        shown();
    });
    g.on_clear_spare(|| {
        if setup::busy() || HEARING.with(|h| h.borrow().is_some()) || WAKING.with(Cell::get) {
            toast::bad("Something is still being downloaded. Try again when that's done.");
            return;
        }
        let p = prefs();
        pool::bg(
            move || {
                speech::tidy(p.lang(), Some(p.fine), p.wake);
                if !own::here() {
                    return Ok(());
                }
                if !p.own {
                    return own::remove();
                }
                let host = own::host()?;
                unused(&p)?.iter().try_for_each(|m| host.delete(m))
            },
            |res| {
                if let Err(e) = res {
                    toast::bad(&e);
                }
                shown();
            },
        );
    });
    show();
}

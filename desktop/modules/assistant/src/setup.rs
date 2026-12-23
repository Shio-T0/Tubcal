//! Getting it ready: which language, which model, and whether it hears and speaks.
//! Everything that will come is on the page with its size before anything does.

use crate::langs;
use crate::mind::host::{self, Host, Model, Stop};
use crate::mind::models::{self, Computer, OFFERS};
use crate::mind::own;
use crate::prefs::{self, prefs};
use crate::{Assist, Fetching, Mind, Setup, fetch, room, speech, ui};
use slint::{ComponentHandle, Model as _, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tubcal_core::pool;

/// What's on this computer to think with.
#[derive(Clone, Default)]
struct Found {
    computer: Computer,
    /// The computer's own Ollama, if it has one, and its models.
    system: Option<Vec<Model>>,
    /// Tubcal's.
    own: Vec<Model>,
    own_here: bool,
}

#[derive(Default)]
struct Halt {
    flag: AtomicBool,
    line: Mutex<Option<Arc<Stop>>>,
}

thread_local! {
    static FOUND: RefCell<Found> = RefCell::new(Found::default());
    static LANG: RefCell<String> = const { RefCell::new(String::new()) };
    static MIND: RefCell<String> = const { RefCell::new(String::new()) };
    static ALOUD: Cell<bool> = const { Cell::new(true) };
    static HALT: RefCell<Option<Arc<Halt>>> = const { RefCell::new(None) };
    static LINES: Rc<VecModel<Fetching>> = Rc::new(VecModel::default());
}

fn g() -> Setup<'static> {
    ui().global::<Setup>()
}

/// "qwen3.5:9b" as it's called on the page.
pub fn name_of(model: &str) -> String {
    if model.is_empty() {
        return "None".into();
    }
    OFFERS.iter().find(|o| o.model == model).map_or_else(|| model.trim_end_matches(":latest").to_string(), |o| o.name.to_string())
}

pub fn busy() -> bool {
    HALT.with(|h| h.borrow().is_some())
}

/// The page, with what this computer has.
pub fn open() {
    ui().global::<Assist>().set_view("setup".into());
    if busy() {
        return;
    }
    let p = prefs();
    LANG.with(|l| *l.borrow_mut() = p.lang.clone());
    ALOUD.with(|a| a.set(p.voice));
    let g = g();
    g.set_again(p.ready);
    g.set_trouble("".into());
    g.set_looking(true);
    LINES.with(|l| l.set_vec(Vec::new()));
    show();
    pool::bg(
        || {
            let own_here = own::here();
            Found {
                computer: models::computer(),
                system: host::system().models().ok(),
                own: if own_here { own::host().and_then(|h| h.models()).unwrap_or_default() } else { Vec::new() },
                own_here,
            }
        },
        |f| {
            let first = suggest(&f, &prefs());
            FOUND.with(|x| *x.borrow_mut() = f);
            MIND.with(|m| *m.borrow_mut() = first);
            ui().global::<Setup>().set_looking(false);
            show();
        },
    );
}

/// The one to begin with: the one in use, else the best of what's here already,
/// else the one that suits the computer.
fn suggest(f: &Found, p: &prefs::Prefs) -> String {
    let here = |list: &[Model]| list.iter().any(|m| m.name == p.model);
    if !p.model.is_empty() {
        if p.own && here(&f.own) {
            return format!("own:{}", p.model);
        }
        if !p.own && f.system.as_deref().is_some_and(here) {
            return format!("sys:{}", p.model);
        }
    }
    let suits = f.computer.suits();
    let room = suits.size + suits.size / 4;
    let best = |list: &[Model]| list.iter().filter(|m| m.tools && m.size >= 1_800_000_000 && m.size <= room).max_by_key(|m| m.size).map(|m| m.name.clone());
    f.system.as_deref().and_then(best).map(|n| format!("sys:{n}")).or_else(|| best(&f.own).map(|n| format!("own:{n}"))).unwrap_or_else(|| format!("get:{}", suits.model))
}

fn minds(f: &Found) -> Vec<Mind> {
    let suits = f.computer.suits().model;
    let mut out = Vec::new();
    for (tag, list) in [("sys", f.system.as_deref().unwrap_or_default()), ("own", f.own.as_slice())] {
        let mut list: Vec<&Model> = list.iter().collect();
        list.sort_by_key(|m| std::cmp::Reverse(m.size));
        for m in list {
            let offer = OFFERS.iter().find(|o| o.model == m.name);
            out.push(Mind {
                id: format!("{tag}:{}", m.name).into(),
                name: name_of(&m.name).into(),
                words: match (offer, m.tools) {
                    (_, false) => "It can talk, but it can't look anything up in your rooms.",
                    (Some(o), _) => o.words,
                    (None, _) if m.size < 1_800_000_000 => "A very small model: quick, and often wrong.",
                    _ => "",
                }
                .into(),
                size: "Here".into(),
                here: true,
                suits: m.name == suits,
                deaf: !m.tools,
            });
        }
    }
    // the one that suits first, and the smallest last
    out.sort_by_key(|m| !m.suits);
    let known = |model: &str| f.system.as_deref().unwrap_or_default().iter().chain(&f.own).any(|m| m.name == model);
    for o in OFFERS.iter().filter(|o| !known(o.model) && f.computer.can(o)) {
        out.push(Mind { id: format!("get:{}", o.model).into(), name: o.name.into(), words: format!("{}{}", o.words, if f.computer.slow(o) { " Slow on this computer." } else { "" }).into(), size: fetch::size_words(o.size).into(), here: false, suits: o.model == suits, deaf: false });
    }
    out
}

/// What will come: names and sizes.
fn needs() -> Vec<(&'static str, u64)> {
    let mind = MIND.with(|m| m.borrow().clone());
    let lang = langs::lang(&LANG.with(|l| l.borrow().clone()));
    let mut out = Vec::new();
    if let Some(model) = mind.strip_prefix("get:") {
        let (system, own) = FOUND.with(|f| (f.borrow().system.is_some(), f.borrow().own_here));
        if !system && !own {
            out.push(("Ollama, which runs the model", own::THING.size));
        }
        out.push(("The model", OFFERS.iter().find(|o| o.model == model).map_or(0, |o| o.size)));
    }
    if ALOUD.with(Cell::get) {
        let left: u64 = speech::needs(lang, prefs().fine).iter().filter(|t| !fetch::here(t, &speech::store())).map(|t| t.size).sum();
        if left > 0 {
            out.push(("Its hearing and its voice", left));
        }
    }
    out
}

fn show() {
    let g = g();
    let lang = langs::lang(&LANG.with(|l| l.borrow().clone()));
    g.set_lang(lang.code.into());
    g.set_lang_name(lang.own.into());
    g.set_lang_note(if ALOUD.with(Cell::get) && lang.ear.moonshine() { "Its speech recognition is powered by Moonshine AI, free for personal use." } else { "" }.into());
    let found = FOUND.with(|f| f.borrow().clone());
    g.set_minds(ModelRc::from(Rc::new(VecModel::from(minds(&found)))));
    g.set_mind(MIND.with(|m| m.borrow().clone()).into());
    g.set_about(
        match (&found.system, found.computer.memory) {
            (_, 0) => String::new(),
            (Some(_), _) => format!("This computer has {}, and Ollama is here already.", found.computer.words()),
            (None, _) if found.own_here => format!("This computer has {}. The models run in Tubcal's own copy of Ollama.", found.computer.words()),
            (None, _) => format!("This computer has {}. There's no Ollama on it, so Tubcal gets a copy for itself, which runs only while Tubcal is open.", found.computer.words()),
        }
        .into(),
    );
    let aloud = ALOUD.with(Cell::get);
    g.set_aloud(aloud);
    let speech: u64 = speech::needs(lang, prefs().fine).iter().filter(|t| !fetch::here(t, &speech::store())).map(|t| t.size).sum();
    g.set_aloud_size(if speech == 0 { "Here".into() } else { fetch::size_words(speech).into() });
    let sum: u64 = needs().iter().map(|n| n.1).sum();
    g.set_total(if sum == 0 { "Everything it needs is here.".into() } else { format!("{} to download.", fetch::size_words(sum)).into() });
    g.set_button(if sum == 0 { "Begin".into() } else { "Download and begin".into() });
    g.set_busy(busy());
}

fn line(i: usize, f: impl FnOnce(&mut Fetching)) {
    LINES.with(|l| {
        if let Some(mut row) = l.row_data(i) {
            f(&mut row);
            l.set_row_data(i, row);
        }
    });
}

/// How far one thing is, told to the page a few times a second.
fn teller(i: usize) -> impl Fn(u64, u64) {
    let last = Mutex::new((Instant::now() - Duration::from_secs(1), 0u64, Instant::now()));
    move |here, all| {
        let Ok(mut l) = last.lock() else { return };
        if l.0.elapsed() < Duration::from_millis(200) && here < all {
            return;
        }
        l.0 = Instant::now();
        let _ = slint::invoke_from_event_loop(move || {
            line(i, |r| {
                r.state = 1;
                r.share = if all == 0 { 0.0 } else { here as f32 / all as f32 };
                r.line = format!("{} of {}", fetch::size_words(here), fetch::size_words(all)).into();
            })
        });
    }
}

fn go() {
    let mind = MIND.with(|m| m.borrow().clone());
    if busy() || mind.is_empty() {
        return;
    }
    let lang = langs::lang(&LANG.with(|l| l.borrow().clone()));
    let (aloud, fine) = (ALOUD.with(Cell::get), prefs().fine);
    let need = needs();
    LINES.with(|l| l.set_vec(need.iter().map(|(n, s)| Fetching { name: (*n).into(), line: fetch::size_words(*s).into(), share: 0.0, state: 0 }).collect::<Vec<_>>()));
    let halt = Arc::new(Halt::default());
    HALT.with(|h| *h.borrow_mut() = Some(halt.clone()));
    let g = g();
    g.set_trouble("".into());
    g.set_busy(true);
    let system = FOUND.with(|f| f.borrow().system.is_some());
    let at = |name: &str| need.iter().position(|n| n.0.starts_with(name));
    let (i_ollama, i_model, i_speech) = (at("Ollama"), at("The model"), at("Its hearing"));
    pool::bg(
        move || {
            let done = |i: usize| {
                let _ = slint::invoke_from_event_loop(move || line(i, |r| (r.state, r.share, r.line) = (2, 1.0, "Here".into())));
            };
            let (from, name) = mind.split_once(':').ok_or("Choose a model first.")?;
            let mut is_own = from == "own";
            if let Some(i) = i_ollama {
                let tell = teller(i);
                own::bring(&halt.flag, &|n| tell(n, own::THING.size))?;
                done(i);
            }
            let host: Host;
            if from == "get" {
                is_own = !system;
                host = if is_own { own::host()? } else { host::system() };
                let i = i_model.unwrap_or(0);
                let stop = Arc::new(Stop::default());
                if let Ok(mut l) = halt.line.lock() {
                    *l = Some(stop.clone());
                }
                if halt.flag.load(Ordering::Relaxed) {
                    return Err(fetch::STOPPED.to_string());
                }
                host.pull(name, &stop, &teller(i))?;
                done(i);
            } else {
                host = if is_own { own::host()? } else { host::system() };
            }
            let model = host.models()?.into_iter().find(|m| m.name == name).ok_or("The model isn't in Ollama any more.")?;
            if let Some(i) = i_speech {
                let left: Vec<_> = speech::needs(lang, fine).into_iter().filter(|t| !fetch::here(t, &speech::store())).collect();
                let all: u64 = left.iter().map(|t| t.size).sum();
                let (tell, mut before) = (teller(i), 0);
                for t in &left {
                    fetch::bring(t, &speech::store(), &|_| true, &halt.flag, &|n| tell(before + n, all))?;
                    before += t.size;
                }
                done(i);
            }
            Ok((model, is_own))
        },
        move |res: Result<(Model, bool), String>| {
            HALT.with(|h| *h.borrow_mut() = None);
            ui().global::<Setup>().set_busy(false);
            match res {
                Ok((m, is_own)) => {
                    let wake = prefs().wake;
                    prefs::change(|p| {
                        p.ready = true;
                        p.lang = lang.code.into();
                        (p.model, p.tools, p.thinks, p.reach) = (m.name.clone(), m.tools, m.thinks, m.reach);
                        p.own = is_own;
                        p.voice = aloud;
                    });
                    if aloud {
                        std::thread::spawn(move || speech::tidy(lang, None, wake));
                    }
                    room::ready();
                }
                Err(e) => {
                    if e != fetch::STOPPED {
                        ui().global::<Setup>().set_trouble(e.into());
                    }
                    LINES.with(|l| l.set_vec(Vec::new()));
                    // part of it may be here now
                    open();
                }
            }
        },
    );
}

pub fn halt() {
    HALT.with(|h| {
        if let Some(h) = h.borrow().as_ref() {
            h.flag.store(true, Ordering::Relaxed);
            if let Some(s) = h.line.lock().ok().and_then(|l| l.clone()) {
                s.stop();
            }
        }
    });
}

pub fn init() {
    let g = g();
    g.set_langs(prefs::langs_list());
    g.set_lines(LINES.with(|l| l.clone()).into());
    g.on_pick_lang(|c| {
        LANG.with(|l| *l.borrow_mut() = c.to_string());
        show();
    });
    g.on_pick_mind(|m| {
        MIND.with(|x| *x.borrow_mut() = m.to_string());
        show();
    });
    g.on_set_aloud(|on| {
        ALOUD.with(|a| a.set(on));
        show();
    });
    g.on_go(go);
    g.on_stop(halt);
    g.on_leave(|| {
        if !busy() {
            room::ready();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(name: &str, gb: f64, tools: bool) -> Model {
        Model { name: name.into(), size: (gb * 1e9) as u64, tools, thinks: false, reach: 8192 }
    }

    #[test]
    fn what_is_here_already_comes_first() {
        let computer = Computer { memory: 32 << 30, card: 8 << 30 };
        let mut f = Found { computer, system: Some(vec![m("qwen3.5:9b", 6.5, true), m("nomic", 0.3, false), m("huge:70b", 40.0, true)]), ..Default::default() };
        let p = prefs::Prefs { model: String::new(), ..Default::default() };
        assert_eq!(suggest(&f, &p), "sys:qwen3.5:9b");
        // nothing fit to look things up: the one that suits is offered
        f.system = Some(vec![m("tiny:1b", 0.9, true), m("old:7b", 4.0, false)]);
        assert_eq!(suggest(&f, &p), "get:qwen3.5:9b");
        // the one in use stays chosen
        let p = prefs::Prefs { model: "old:7b".into(), ..Default::default() };
        assert_eq!(suggest(&f, &p), "sys:old:7b");
        let list = minds(&f);
        assert!(list.iter().any(|x| x.id == "sys:old:7b" && x.deaf) && list.iter().any(|x| x.id == "get:qwen3.5:9b" && x.suits));
        assert_eq!(name_of("llama3:latest"), "llama3");
    }
}

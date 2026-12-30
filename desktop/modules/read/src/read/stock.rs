//! Sources in the window: the ones here and the lists of others (`read-sources`), and the
//! page of a source's own settings (`read-source:<id>`). `shops` does the asking.

use super::shops::{self, Here, Knob, Offer, Shelf};
use super::*;
use crate::{Choice, SourceHere, SourceKnob, SourceList, SourceOffer, SourceShelf};

/// More lines than this take long to draw; the rest is found by its name.
const SHOWN: usize = 60;

#[derive(Default)]
struct State {
    here: Vec<Here>,
    lists: Vec<Shelf>,
    offers: Vec<Offer>,
    languages: Vec<shops::Language>,
    language: String,
    query: String,
    shown: bool,
    /// What's shown was asked for with this; anything else is late.
    token: u64,
    /// The source whose settings are open.
    open: i64,
    knobs: Vec<Knob>,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State::default());
}

fn st<T>(f: impl FnOnce(&mut State) -> T) -> T {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn g() -> SourceShelf<'static> {
    ui().global::<SourceShelf>()
}

pub fn init() {
    let s = g();
    s.on_search(|q| {
        st(|s| s.query = q.trim().to_string());
        look_through();
    });
    s.on_pick_language(|l| {
        st(|s| s.language = l.to_string());
        look_through();
    });
    s.on_add_list(|a| add_list(a.to_string()));
    s.on_drop_list(|id| ask_first(id, |s, id| s.lists.iter().find(|l| l.id == id).map(|l| l.name.clone()), "Remove the list {}? Its sources stay.", shops::drop_list));
    s.on_read_lists(|| work("lists", shops::read_lists, |_| {}));
    s.on_install(|key| {
        let Some(o) = st(|s| s.offers.iter().find(|o| offer_key(o) == key.as_str()).cloned()) else { return };
        let name = o.name.clone();
        work(&key, move || shops::install(o.list, &o.key).map(|_| ()), move |_| toast::say(&format!("{name} is installed")));
    });
    s.on_update(|id| with_id(&id, |id| work(&id.to_string(), move || shops::update(id), |_| {})));
    s.on_remove(|id| ask_first(id, |s, id| s.here.iter().find(|x| x.id == id).map(|x| x.name.clone()), "Remove {}? Its titles, your place in them and its downloads go too.", shops::remove));
    s.on_switch(|id, on| with_id(&id, |id| work(&id.to_string(), move || shops::switch(id, on), |_| {})));
    s.on_set_up(|id| nav::go(&format!("read-source:{id}")));
    s.on_add_folder(add_folder);
    s.on_set(|key, value| {
        let (key, value) = (key.to_string(), value.to_string());
        turn(&key.clone(), move |id| shops::set(id, &key, &value), None);
    });
    s.on_flip(|key, value| flip(&key, &value));
    s.on_step(|key, by| {
        let Some(k) = st(|s| s.knobs.iter().find(|k| k.key == key.as_str()).cloned()) else { return };
        let to = (k.value.parse::<f64>().unwrap_or(k.least) + k.by * by as f64).clamp(k.least, k.most);
        let key = key.to_string();
        turn(&key.clone(), move |id| shops::set(id, &key, &to.to_string()), None);
    });
    s.on_press(|key| {
        let key = key.to_string();
        turn(&key.clone(), move |id| shops::press(id, &key), Some("Done"));
    });
    s.on_open_link(|url| actions::open_web(&url));
    s.on_sign_in(|key, name, secret| {
        let (key, name, secret) = (key.to_string(), name.to_string(), secret.to_string());
        turn(&key.clone(), move |id| shops::sign_in(id, &key, &name, &secret), Some("Signed in"));
    });
    s.on_sign_in_page(|key| {
        let (id, key) = (st(|s| s.open), key.to_string());
        pool::interactive(move || shops::sign_in_page(id, &key), |res| match res {
            Ok(url) => actions::open_web(&url),
            Err(e) => g().set_error(ss(e)),
        });
    });
    s.on_sign_in_with(|key, words| {
        let (key, words) = (key.to_string(), words.to_string());
        let web = st(|s| s.knobs.iter().any(|k| k.key == key && k.kind == "web"));
        turn(&key.clone(), move |id| if web { shops::signed_in_at(id, &key, &words) } else { shops::sign_in_with(id, &key, &words) }, Some("Signed in"));
    });
    s.on_sign_out(|key| {
        let key = key.to_string();
        turn(&key.clone(), move |id| shops::sign_out(id, &key), Some("Signed out"));
    });
}

fn with_id(id: &str, f: impl FnOnce(i64)) {
    if let Ok(id) = id.parse() {
        f(id);
    }
}

/// Something that can't be taken back: asked once more, with its name.
fn ask_first(id: SharedString, name: fn(&State, i64) -> Option<String>, words: &str, job: fn(i64) -> Result<(), String>) {
    with_id(&id, |id| {
        let Some(name) = st(|s| name(s, id)) else { return };
        toast::offer(&words.replace("{}", &name), "Remove", move || work(&id.to_string(), move || job(id), |_| {}));
    });
}

fn offer_key(o: &Offer) -> String {
    format!("{}/{}", o.list, o.key)
}

/// Do something with the sources, then show how they are now.
fn work(what: &str, job: impl FnOnce() -> Result<(), String> + Send + 'static, done: impl FnOnce(()) + 'static) {
    if !g().get_working().is_empty() {
        return;
    }
    g().set_working(ss(what));
    g().set_error(ss(""));
    pool::interactive(job, move |res| {
        g().set_working(ss(""));
        match res {
            Ok(()) => {
                done(());
                super::sources_changed();
                load();
            }
            Err(e) => g().set_error(ss(e)),
        }
    });
}

pub(super) fn add_list(address: String) {
    work("list", move || shops::add_list(&address), |_| g().set_typed_list(ss("")));
}

fn add_folder() {
    std::thread::spawn(|| {
        let Some(path) = rfd::FileDialog::new().set_title("A folder of manga or comics").pick_folder() else { return };
        let path = path.to_string_lossy().into_owned();
        let _ = slint::invoke_from_event_loop(move || add(path));
    });
}

pub(super) fn add(path: String) {
    work("folder", move || shops::add_folder(&path), |_| toast::say("The folder is added. Reading it can take a while."));
}

// ── the page ────────────────────────────────────────────────────────────────

pub fn show(again: bool) {
    if again || !st(|s| std::mem::replace(&mut s.shown, true)) {
        load();
    }
    fill();
}

fn load() {
    let (token, q, l) = st(|s| {
        s.token += 1;
        (s.token, s.query.clone(), s.language.clone())
    });
    g().set_busy(true);
    pool::interactive(
        move || {
            let lists = shops::lists()?;
            let (offers, languages) = if lists.is_empty() { Default::default() } else { (shops::offers(&q, &l)?, shops::languages_offered()?) };
            Ok::<_, String>((shops::installed()?, lists, offers, languages))
        },
        move |res| {
            if st(|s| s.token) != token {
                return;
            }
            g().set_busy(false);
            match res {
                Ok(all) => {
                    st(|s| (s.here, s.lists, s.offers, s.languages) = all);
                    fill();
                }
                Err(e) => g().set_error(ss(e)),
            }
        },
    );
}

fn look_through() {
    let (token, q, l) = st(|s| {
        s.token += 1;
        (s.token, s.query.clone(), s.language.clone())
    });
    pool::interactive(
        move || shops::offers(&q, &l),
        move |res| {
            if st(|s| s.token) != token {
                return;
            }
            match res {
                Ok(all) => {
                    st(|s| s.offers = all);
                    fill();
                }
                Err(e) => g().set_error(ss(e)),
            }
        },
    );
}

fn fill() {
    let adult = prefs().adult;
    let s = g();
    st(|d| {
        s.set_here(vm(d.here.iter().map(|x| SourceHere { id: ss(x.id.to_string()), name: ss(&x.name), line: ss(&x.line), on: x.on, newer: x.newer }).collect()));
        s.set_lists(vm(d.lists.iter().map(|x| SourceList { id: ss(x.id.to_string()), name: ss(&x.name), line: ss(&x.line), failed: x.failed }).collect()));
        let fit: Vec<&Offer> = d.offers.iter().filter(|o| adult || !o.adult).collect();
        s.set_offers(vm(fit.iter().take(SHOWN).map(|o| SourceOffer { key: ss(offer_key(o)), name: ss(&o.name), line: ss(&o.line), here: o.id > 0 }).collect()));
        let mut note = Vec::new();
        if fit.len() > SHOWN {
            note.push(format!("The first {SHOWN} of {}. Search for the others.", fit.len()));
        }
        match d.offers.len() - fit.len() {
            0 => {}
            1 => note.push("One source for adults is left out (Settings → Read).".into()),
            n => note.push(format!("{n} sources for adults are left out (Settings → Read).")),
        }
        s.set_offers_note(ss(note.join(" ")));
        let mut all = vec![Choice { label: ss("Every language"), ..Default::default() }];
        all.extend(d.languages.iter().map(|l| Choice { key: ss(&l.code), label: ss(&l.name), ..Default::default() }));
        s.set_languages(vm(all));
        s.set_language(ss(&d.language));
        s.set_language_name(ss(d.languages.iter().find(|l| l.code == d.language).map_or("Every language", |l| &l.name)));
        s.set_searching(!d.query.is_empty() || !d.language.is_empty());
    });
}

// ── a source's settings ─────────────────────────────────────────────────────

pub fn show_source(id: &str, again: bool) {
    let id: i64 = id.parse().unwrap_or(0);
    if !again && st(|s| s.open) == id && !st(|s| s.knobs.is_empty()) {
        return;
    }
    st(|s| (s.open, s.knobs) = (id, Vec::new()));
    let s = g();
    s.set_name(ss(st(|s| s.here.iter().find(|x| x.id == id).map(|x| x.name.clone()).unwrap_or_default())));
    s.set_knobs(vm(Vec::new()));
    s.set_error(ss(""));
    s.set_loaded(false);
    read_knobs(id);
}

fn read_knobs(id: i64) {
    pool::interactive(
        move || {
            let name = shops::installed().ok().and_then(|all| all.into_iter().find(|x| x.id == id)).map(|x| x.name);
            shops::settings(id).map(|k| (name, k))
        },
        move |res| {
            if st(|s| s.open) != id {
                return;
            }
            g().set_loaded(true);
            match res {
                Ok((name, all)) => {
                    if let Some(n) = name {
                        g().set_name(ss(n));
                    }
                    show_knobs(all);
                }
                Err(e) => g().set_error(ss(e)),
            }
        },
    );
}

/// The rows that are the same stay as they are, so that one you're typing in keeps its words.
fn show_knobs(all: Vec<Knob>) {
    let row = |k: &Knob| SourceKnob {
        key: ss(&k.key),
        kind: ss(k.kind),
        label: ss(&k.label),
        hint: ss(&k.hint),
        about: ss(&k.about),
        value: ss(&k.value),
        on: k.value == "true",
        named: ss(match k.kind {
            "many" => match k.choices.iter().filter(|c| c.on).count() {
                0 => "None".to_string(),
                1 => k.choices.iter().find(|c| c.on).map(|c| c.name.clone()).unwrap_or_default(),
                n => format!("{n} chosen"),
            },
            _ => k.choices.iter().find(|c| c.on).map(|c| c.name.clone()).unwrap_or_else(|| "Choose".into()),
        }),
        choices: vm(k.choices.iter().map(|c| Choice { key: ss(&c.value), label: ss(&c.name), note: ss(if k.kind == "many" && c.on { "✓" } else { "" }), ..Default::default() }).collect()),
        least: k.value.parse::<f64>().is_ok_and(|v| v <= k.least),
        most: k.value.parse::<f64>().is_ok_and(|v| v >= k.most),
    };
    let same = st(|s| s.knobs.len() == all.len() && s.knobs.iter().zip(&all).all(|(a, b)| a.key == b.key && a.kind == b.kind));
    let now = g().get_knobs();
    if same && now.row_count() == all.len() {
        for (i, k) in all.iter().enumerate() {
            if st(|s| s.knobs[i] != *k) {
                now.set_row_data(i, row(k));
            }
        }
    } else {
        g().set_knobs(vm(all.iter().map(row).collect()));
    }
    st(|s| s.knobs = all);
}

/// Several can be on: this one is turned.
fn flip(key: &str, value: &str) {
    let Some(k) = st(|s| s.knobs.iter().find(|k| k.key == key).cloned()) else { return };
    let now: Vec<String> = k.choices.iter().filter(|c| c.on != (c.value == value)).map(|c| c.value.clone()).collect();
    let key = key.to_string();
    turn(&key.clone(), move |id| shops::set(id, &key, &now.join("\n")), None);
}

/// Change something in the open source, and show its settings as they are after it.
fn turn(key: &str, job: impl FnOnce(i64) -> Result<(), String> + Send + 'static, said: Option<&'static str>) {
    let id = st(|s| s.open);
    if id == 0 || !g().get_working().is_empty() {
        return;
    }
    g().set_working(ss(key));
    g().set_error(ss(""));
    pool::interactive(
        move || job(id).and_then(|()| shops::settings(id)),
        move |res| {
            g().set_working(ss(""));
            match res {
                Ok(all) => {
                    if let Some(s) = said {
                        toast::say(s);
                    }
                    // what it offers may be another list now
                    super::sources_changed();
                    if st(|s| s.open) == id {
                        show_knobs(all);
                    }
                }
                Err(e) => {
                    g().set_error(ss(e));
                    // a switch that didn't take goes back
                    read_knobs(id);
                }
            }
        },
    );
}

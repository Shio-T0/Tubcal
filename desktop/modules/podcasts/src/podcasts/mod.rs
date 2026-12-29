//! Podcasts: the shows you follow, listened to by a night sea.
//!
//! The embedded backend (`backend`) reads the feeds and keeps
//! everything in Tubcal's database: shows, episodes, your place in each, the
//! queue, the moments you mark, and which episodes are on this computer. Here
//! is what's on screen: `lists` (your shows and episodes), `page` (a show, an
//! episode), `find` (Apple's directory, a feed's address, OPML), `sound` (the
//! player) and `sea` (what it's all set against).
//!
//! Routes: `podcasts` (where you stopped, what's new, up next),
//! `podcasts-shows`, `podcasts-moments`, `podcasts-kept`, `podcasts-find`,
//! `podcast:<id>` (a show), `listening:<episode id>` (an episode, which fills
//! the window).

pub mod knows;
pub mod find;
pub mod lists;
pub mod page;
pub mod sea;
pub mod sound;

use crate::{Choice as Pick, Podcasts, PodPrefs, Sound, api::api, fmt, local, nav, pool, toast, ui};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;
use crate::backend::{Choice, Show};

pub(crate) const VIEWS: [&str; 5] = ["podcasts", "podcasts-shows", "podcasts-moments", "podcasts-kept", "podcasts-find"];

pub(crate) fn g() -> Podcasts<'static> {
    ui().global::<Podcasts>()
}

pub(crate) fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

pub(crate) fn vm<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(v)))
}

/// Put `rows` in a model that's on screen, touching only what changed: a list
/// that's set anew is built anew, and what you had focused in it is gone.
pub(crate) fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    let (had, has) = (model.row_count(), rows.len());
    if had == 0 || has == 0 {
        if had != has {
            model.set_vec(rows);
        }
        return;
    }
    for (i, row) in rows.into_iter().enumerate() {
        if i >= had {
            model.push(row);
        } else if model.row_data(i).as_ref() != Some(&row) {
            model.set_row_data(i, row);
        }
    }
    for i in (has..had).rev() {
        model.remove(i);
    }
}

/// Artwork that's listed with an http address is nearly always there over
/// https too, and pictures are only fetched that way.
pub(crate) fn art(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    }
}

/// "1:02:44", and "0:00" at the start.
pub(crate) fn clock(secs: f64) -> String {
    let t = fmt::length(secs.floor());
    if t.is_empty() { "0:00".into() } else { t }
}

/// "45 s", "2 min 10 s", "1 h 3 min".
pub(crate) fn minutes(secs: f64) -> String {
    let s = secs.round() as i64;
    match s {
        ..60 => format!("{s} s"),
        60..3600 if s % 60 == 0 => format!("{} min", s / 60),
        60..3600 => format!("{} min {} s", s / 60, s % 60),
        _ => fmt::span(secs),
    }
}

/// "1×", "1.25×".
pub(crate) fn speed_text(v: f64) -> String {
    let t = format!("{v:.2}");
    format!("{}×", t.trim_end_matches('0').trim_end_matches('.'))
}

pub(crate) fn speed_step(v: f64) -> f64 {
    ((v * 20.0).round() / 20.0).clamp(0.5, 3.0)
}

/// "48 MB", "1.2 GB".
pub(crate) fn size_text(bytes: i64) -> String {
    let mb = bytes as f64 / 1e6;
    match mb {
        ..=0.0 => String::new(),
        ..1.0 => "under 1 MB".into(),
        ..1000.0 => format!("{} MB", mb.round() as i64),
        _ => format!("{:.1} GB", mb / 1000.0),
    }
}

pub(crate) fn apply(show: &mut Show, c: &Choice) {
    match *c {
        Choice::Speed(v) => show.speed = v,
        Choice::TrimSilence(v) => show.trim_silence = v,
        Choice::EvenVoice(v) => show.even_voice = v,
        Choice::SkipStart(v) => show.skip_start = v,
        Choice::SkipEnd(v) => show.skip_end = v,
        Choice::KeepNewest(v) => show.keep_newest = v,
        Choice::OldestFirst(v) => show.oldest_first = v,
    }
}

// ── your choices ────────────────────────────────────────────────────────────

pub(crate) struct Prefs {
    pub speed: f64,
    pub trim: bool,
    pub even: bool,
    pub back: i32,
    pub ahead: i32,
    /// stop | queue | show
    pub after: String,
    /// Minutes between looks at the feeds, or never.
    pub every: String,
    pub drop_heard: bool,
    pub moving: bool,
    pub country: String,
    pub volume: f64,
    /// any | 20 | 40 | 60: only what's this short, in what's new.
    pub longest: String,
    /// recent | name
    pub order: String,
}

pub(crate) fn prefs() -> Prefs {
    let v = local::get("podcasts");
    let s = |k: &str, ok: &[&str], d: &str| v.get(k).and_then(Value::as_str).filter(|x| ok.contains(x)).unwrap_or(d).to_string();
    let b = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
    let f = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
    let country = v.get("country").and_then(Value::as_str).filter(|c| c.len() == 2).map(str::to_uppercase);
    Prefs {
        speed: f("speed").map(speed_step).unwrap_or(1.0),
        trim: b("trim", false),
        even: b("even", false),
        back: s("back", &["10", "15", "30"], "15").parse().unwrap_or(15),
        ahead: s("ahead", &["15", "30", "45", "60"], "30").parse().unwrap_or(30),
        after: s("after", &["stop", "queue", "show"], "queue"),
        every: s("every", &["30", "60", "180", "720", "never"], "60"),
        drop_heard: b("drop_heard", false),
        moving: b("moving", true),
        country: country.unwrap_or_else(crate::regions::here),
        volume: f("volume").map(|x| x.clamp(0.0, 1.0)).unwrap_or(1.0),
        longest: s("longest", &["any", "20", "40", "60"], "any"),
        order: s("order", &["recent", "name"], "recent"),
    }
}

pub(crate) fn set_pref(key: &str, value: Value) {
    let mut v = local::get("podcasts");
    if !v.is_object() {
        v = json!({});
    }
    v[key] = value;
    local::set("podcasts", v);
}

pub fn settings_shown() {
    let p = prefs();
    let pp = ui().global::<PodPrefs>();
    pp.set_speed(p.speed as f32);
    pp.set_speed_text(ss(speed_text(p.speed)));
    pp.set_trim(p.trim && sound::can_clean());
    pp.set_even(p.even && sound::can_clean());
    pp.set_back(p.back);
    pp.set_ahead(p.ahead);
    pp.set_after(ss(&p.after));
    pp.set_every(ss(&p.every));
    pp.set_drop_heard(p.drop_heard);
    pp.set_moving(p.moving);
    let folder = api().podcasts_folder().to_string_lossy().replace(&*local::home().to_string_lossy(), "~");
    pp.set_folder(ss(folder));
    let countries = crate::regions::regions();
    pp.set_country_name(ss(countries.iter().find(|c| c.0 == p.country).map(|c| c.1.clone()).unwrap_or_else(|| p.country.clone())));
    pp.set_country(ss(&p.country));
    if pp.get_countries().row_count() == 0 {
        pp.set_countries(vm(countries.into_iter().map(|(c, n)| Pick { key: ss(c), label: ss(n), ..Default::default() }).collect()));
    }
}

/// How everything usually plays changed: what's playing follows.
pub(crate) fn settings_changed() {
    settings_shown();
    sound::ways_changed(None);
    page::ways_shown();
}

fn init_settings() {
    let pp = ui().global::<PodPrefs>();
    let keep = |key: &'static str, v: Value| {
        set_pref(key, v);
        settings_changed();
    };
    pp.on_set_speed(move |v| keep("speed", json!(speed_step(v as f64))));
    pp.on_set_trim(move |on| keep("trim", json!(on)));
    pp.on_set_even(move |on| keep("even", json!(on)));
    pp.on_set_back(move |k| keep("back", json!(k.as_str())));
    pp.on_set_ahead(move |k| keep("ahead", json!(k.as_str())));
    pp.on_set_after(move |k| keep("after", json!(k.as_str())));
    pp.on_set_every(move |k| keep("every", json!(k.as_str())));
    pp.on_set_drop_heard(move |on| keep("drop_heard", json!(on)));
    pp.on_set_moving(move |on| {
        keep("moving", json!(on));
        sea::set_moving(on);
    });
    pp.on_forget(|| {
        pool::bg(
            || api().podcasts_forget(),
            |r| match r {
                Ok(n) => {
                    lists::forgotten();
                    toast::say(&match n {
                        0 => "There was nothing to forget.".into(),
                        n => format!("Where you were in {} is forgotten", fmt::plural_of(n, "episode", "episodes")),
                    });
                }
                Err(e) => toast::bad(&e),
            },
        );
    });
}

// ── the room ────────────────────────────────────────────────────────────────

pub fn init() {
    let p = prefs();
    sea::set_moving(p.moving);
    settings_defaults(&p);
    lists::init();
    page::init();
    find::init();
    sound::init();
    init_settings();
}

/// The few settings the pages read before Settings is opened.
fn settings_defaults(p: &Prefs) {
    let pp = ui().global::<PodPrefs>();
    pp.set_back(p.back);
    pp.set_ahead(p.ahead);
    pp.set_moving(p.moving);
}

/// The database is open.
pub fn start() {
    settings_shown();
    lists::start();
}

pub fn show(route: &str, again: bool) {
    let (page, arg) = route.split_once(':').unwrap_or((route, ""));
    let id = arg.parse::<i64>().unwrap_or(0);
    // a field that had the focus may have gone with the page before
    crate::take_keys();
    match page {
        "podcast" => page::show_podcast(id, again),
        "listening" => page::show_episode(id),
        "podcasts-find" => find::show(again),
        "podcasts-moments" => lists::load_marks(),
        _ => lists::reload(),
    }
    sea::show();
}

pub fn left() {
    crate::take_keys();
    sea::hide();
}

pub fn minute() {
    lists::minute();
}

pub fn shutdown() {
    sound::shutdown();
}

pub fn saved_changed(id: &str) {
    lists::saved_changed(id);
}

pub fn open_saved(item: &Value) -> bool {
    lists::open_saved(item)
}

/// A line of a development script: play <id> [seconds], seek, find, panel, probe.
#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
    let n = |i: usize| rest.split_whitespace().nth(i).and_then(|n| n.parse::<f64>().ok());
    let pods = ui().global::<crate::Podcasts>();
    match what {
        "play" => sound::play(n(0).unwrap_or(0.0) as i64, n(1)),
        "seek" => sound::seek_to(n(0).unwrap_or(0.0)),
        "find" => pods.invoke_find(rest.into(), true),
        "address" => pods.invoke_open_address(),
        "panel" => pods.invoke_open_panel(rest.into()),
        "volume" => sound::set_volume(n(0).unwrap_or(0.0)),
        _ => {
            eprintln!("tubcal-drive: {}", sound::probe());
            eprintln!("tubcal-drive: {}", sea::probe());
        }
    }
}

// ── keys ────────────────────────────────────────────────────────────────────

fn is(text: &str, k: slint::platform::Key) -> bool {
    let c: char = k.into();
    text.chars().eq(std::iter::once(c))
}

/// Keys that work wherever you are, while a podcast is in the player.
pub fn sound_key(text: &str) -> bool {
    let sound = ui().global::<Sound>();
    if !sound.get_active() {
        return false;
    }
    match text {
        " " => sound::toggle(),
        "p" => sound.invoke_open(),
        _ => return false,
    }
    true
}

pub fn key(text: &str) -> bool {
    use slint::platform::Key;
    let page = ui().global::<crate::Nav>().get_page().to_string();
    let sound = ui().global::<Sound>();
    let on = sound.get_active();
    let listening = page == "listening";
    let p = prefs();
    match text {
        "1" | "2" | "3" | "4" | "5" => {
            let n = text.parse::<usize>().unwrap_or(1) - 1;
            if listening {
                let panel = page::PANELS[n];
                let now = g().get_panel();
                page::open_panel(if now == panel { "" } else { panel });
            } else {
                nav::go(VIEWS[n]);
            }
        }
        "/" if listening => {
            page::open_panel("transcript");
            slint::Timer::single_shot(std::time::Duration::from_millis(60), || {
                g().set_focus_episodes(g().get_focus_episodes() + 1);
            });
        }
        // once this key is over, or the page takes the focus back
        "/" if page == "podcast" => slint::Timer::single_shot(std::time::Duration::from_millis(10), || {
            g().set_focus_episodes(g().get_focus_episodes() + 1);
        }),
        "/" => {
            let here = page == "podcasts-find";
            if !here {
                nav::go("podcasts-find");
            }
            // the field has to be there first
            slint::Timer::single_shot(std::time::Duration::from_millis(if here { 0 } else { 60 }), || {
                g().set_focus_find(g().get_focus_find() + 1);
            });
        }
        "r" => lists::look(true),
        " " if listening => page::toggle_open(),
        " " if page == "podcasts" && !on && g().get_has_hero() => sound::play(g().get_hero().id as i64, None),
        " " if on => sound::toggle(),
        t if on && is(t, Key::LeftArrow) => sound::seek_by(-p.back as f64),
        t if on && is(t, Key::RightArrow) => sound::seek_by(p.ahead as f64),
        t if listening && is(t, Key::UpArrow) => sound::set_volume((sound.get_volume() + 0.05) as f64),
        t if listening && is(t, Key::DownArrow) => sound::set_volume((sound.get_volume() - 0.05) as f64),
        "<" if on => sound.invoke_set_speed(sound.get_speed() - 0.1),
        ">" if on => sound.invoke_set_speed(sound.get_speed() + 0.1),
        "[" if on => sound::step_chapter(-1),
        "]" if on => sound::step_chapter(1),
        "m" if on => page::mark_here(),
        "N" if on => sound::next(),
        "x" if on => sound::close(),
        "z" if on => {
            let now = sound.get_sleep_key().to_string();
            let steps = ["off", "15", "30", "60", "end"];
            let at = steps.iter().position(|k| *k == now).unwrap_or(4);
            sound::set_sleep(steps[(at + 1) % steps.len()]);
            let said = sound.get_sleep();
            toast::say(if said.is_empty() { "Sleep timer off" } else { &said });
        }
        "p" if on && !listening => sound.invoke_open(),
        "s" if listening => lists::save(g().get_open().id as i64),
        "a" if listening => lists::enqueue(g().get_open().id as i64),
        _ => return false,
    }
    true
}

/// What a phone is kept in step with.
pub static SHARED: crate::share::Shared = crate::share::Shared {
    kinds: &crate::backend::Shelf::SHARES,
    all: |kind| api().shares(kind),
    take: |kind, changes| api().take(kind, changes),
    taken: |kind| {
        lists::reload();
        if kind == "podcasts.marks" {
            lists::load_marks();
        }
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_speeds_and_sizes_read_well() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(59.9), "0:59");
        assert_eq!(clock(3764.0), "1:02:44");
        assert_eq!(minutes(42.0), "42 s");
        assert_eq!(minutes(120.0), "2 min");
        assert_eq!(minutes(130.0), "2 min 10 s");
        assert_eq!(speed_text(1.0), "1×");
        assert_eq!(speed_text(1.25), "1.25×");
        assert_eq!(speed_text(1.5), "1.5×");
        assert_eq!(speed_step(1.2300001), 1.25);
        assert_eq!(speed_step(9.0), 3.0);
        assert_eq!(size_text(0), "");
        assert_eq!(size_text(48_200_000), "48 MB");
        assert_eq!(size_text(1_240_000_000), "1.2 GB");
        assert_eq!(art("http://x.org/a.jpg"), "https://x.org/a.jpg");
        assert_eq!(art("https://x.org/a.jpg"), "https://x.org/a.jpg");
    }

    #[test]
    fn a_list_on_screen_is_changed_row_by_row() {
        let m = VecModel::from(vec![1, 2, 3]);
        sync(&m, vec![1, 5]);
        assert_eq!(m.iter().collect::<Vec<_>>(), [1, 5]);
        sync(&m, vec![1, 5, 6, 7]);
        assert_eq!(m.iter().collect::<Vec<_>>(), [1, 5, 6, 7]);
        sync(&m, vec![]);
        assert_eq!(m.row_count(), 0);
        sync(&m, vec![9]);
        assert_eq!(m.iter().collect::<Vec<_>>(), [9]);
    }
}

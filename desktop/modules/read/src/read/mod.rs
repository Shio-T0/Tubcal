//! Read: manga and webtoons, read in the app.
//!
//! What there is to read, and what it's about, is AniList (`anilist`, `title`). The chapters
//! come from sources: a small Sumidoku server is part of the room (`built_in`, `sumidoku`),
//! with the sources somebody adds and folders of their own files (`shops`). A title that's
//! opened is looked for in all of them (`seek`), and read from the best one (`works`). Your
//! desk is on this computer (`store`).
//!
//! The window's part is here and in `desk` (your desk, your list, your files), `find`,
//! `page` (a title), `reader`, `loads` (downloads) and `stock` (sources).
//!
//! Routes: `read` (your desk), `read-find`, `read-list` (your AniList list),
//! `read-downloads`, `read-sources`, `read-source:<id>` (the settings of one), `read-files`,
//! `book:<key>` (a title: `anilist:<id>`, or `sumi:…` for a book of your own files),
//! `reading:<key>:<chapter>` (the reader, which fills the window).

pub mod anilist;
pub mod built_in;
pub mod cache;
mod desk;
mod find;
pub mod gather;
pub mod kept_pages;
pub mod knows;
mod loads;
pub mod model;
mod page;
pub mod pages;
mod reader;
pub mod seek;
pub mod share;
pub mod shops;
mod stock;
pub mod store;
pub mod sumidoku;
pub mod text;
pub mod title;
pub mod works;

use crate::images::{self, Size};
use crate::{BookSheet, Choice, ReadBook, ReadPrefs, actions, fmt, local, nav, pool, toast, ui};
use gather::*;
use model::{Block, Book, Card, Chapter, Content, Kind};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

pub use reader::reader_left;

fn r() -> crate::Read<'static> {
    ui().global::<crate::Read>()
}

fn sh() -> BookSheet<'static> {
    ui().global::<BookSheet>()
}

fn rp() -> ReadPrefs<'static> {
    ui().global::<ReadPrefs>()
}

fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

fn vm<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(v)))
}

fn choice(key: impl AsRef<str>, label: impl AsRef<str>, note: impl AsRef<str>) -> Choice {
    Choice { key: ss(key), label: ss(label), note: ss(note), ..Default::default() }
}

fn choices(list: &[(&str, &str)]) -> ModelRc<Choice> {
    vm(list.iter().map(|(k, l)| choice(k, l, "")).collect())
}

// ── your choices ────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Prefs {
    rtl: bool,
    layout: String,
    webtoon_width: String,
    text_size: i32,
    tone: String,
    sync: bool,
    adult: bool,
    every: String,
}

fn prefs() -> Prefs {
    let v = local::get("read");
    let s = |k: &str, ok: &[&str], d: &str| v.get(k).and_then(Value::as_str).filter(|x| ok.contains(x)).unwrap_or(d).to_string();
    let b = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
    Prefs {
        rtl: b("rtl", true),
        layout: s("layout", &["auto", "single", "double"], "auto"),
        webtoon_width: s("webtoon_width", &["narrow", "medium", "wide"], "medium"),
        text_size: v.get("text_size").and_then(Value::as_i64).map_or(1, |x| x.clamp(0, 3)) as i32,
        tone: s("tone", &["auto", "paper", "sepia", "night"], "auto"),
        sync: b("sync", true),
        adult: b("adult", false),
        every: s("every", &["60", "180", "360", "1440", "never"], "180"),
    }
}

fn set_pref(key: &str, value: Value) {
    let mut v = local::get("read");
    if !v.is_object() {
        v = json!({});
    }
    v[key] = value;
    local::set("read", v);
}

// ── what's kept for the interface ───────────────────────────────────────────

#[derive(Default)]
struct Data {
    view: String,
    /// What's shown was asked for with this; an answer to anything else is late.
    token: u64,
    lists: Vec<anilist::List>,
    linked: Option<bool>,
    list_error: String,
    list_at: i64,
    list_loading: bool,
    shelf: String,
    /// AniList titles met so far, by id.
    media: HashMap<i64, anilist::Media>,
    /// The title whose page is open (or that's being read), with its chapters.
    book: Option<Book>,
    book_key: String,
    checking: bool,
    /// Whether there's a source at all, once that's known.
    sources: Option<usize>,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data { view: "desk".into(), shelf: "CURRENT".into(), ..Default::default() });
    static TIMER: slint::Timer = slint::Timer::default();
}

fn with<T>(f: impl FnOnce(&mut Data) -> T) -> T {
    D.with(|d| f(&mut d.borrow_mut()))
}

fn next_token() -> u64 {
    with(|d| {
        d.token += 1;
        d.token
    })
}

fn current_token() -> u64 {
    with(|d| d.token)
}

// ── titles as rows ──────────────────────────────────────────────────────────

fn hue_of(key: &str) -> i32 {
    (key.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) % 6) as i32
}

fn base_row(c: &Card) -> ReadBook {
    ReadBook {
        key: ss(&c.key),
        title: ss(&c.title),
        native: ss(if c.native == c.title { "" } else { &c.native }),
        author: ss(&c.author),
        cover: images::get(&c.cover, Size::Thumb),
        cover_url: ss(&c.cover),
        line: ss(&c.line),
        adult: c.adult,
        hue: hue_of(&c.key),
        ..Default::default()
    }
}

fn kept_row(k: &store::Kept) -> ReadBook {
    ReadBook {
        note: ss(place_note(k)),
        progress: if k.chapters > 0 { (k.read.len() as f32 / k.chapters as f32).min(1.0) } else { 0.0 },
        fresh: k.fresh as i32,
        kept: true,
        done: k.done,
        ..base_row(&Card { key: k.key.clone(), title: k.title.clone(), native: k.native.clone(), author: k.author.clone(), cover: k.cover.clone(), kind: k.kind, line: String::new(), adult: k.adult })
    }
}

/// A title of a list. Where you are in it is the desk's to say, else AniList's.
fn media_row(m: &anilist::Media) -> ReadBook {
    let kept = store::read(|s| s.get(&m.key()).cloned());
    let mut b = ReadBook { line: ss(title::line(m)), ..base_row(&m.card()) };
    if let Some(k) = &kept {
        let k = kept_row(k);
        (b.kept, b.fresh, b.progress, b.note) = (true, k.fresh, k.progress, k.note);
    }
    if let Some(e) = &m.entry {
        b.status = ss(anilist::status_word(&e.status));
        if kept.as_ref().is_none_or(|k| k.place.is_none()) {
            b.note = ss(read_of(e.progress, m.chapters.unwrap_or(0)));
            b.progress = if m.chapters.unwrap_or(0) > 0 { (e.progress as f32 / m.chapters.unwrap_or(1) as f32).min(1.0) } else { 0.0 };
        }
    }
    b
}

/// "Chapter 12 of 120".
fn read_of(progress: i64, total: i64) -> String {
    match (progress, total) {
        (0, _) => String::new(),
        (p, 0) => format!("Chapter {p}"),
        (p, t) => format!("Chapter {p} of {t}"),
    }
}

fn set_cover(b: &mut ReadBook, url: &str, img: &Image) -> bool {
    let mine = b.cover_url == url && !url.is_empty();
    if mine {
        b.cover = img.clone();
    }
    mine
}

fn books_model(rows: Vec<ReadBook>) -> ModelRc<ReadBook> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_cover);
    ModelRc::from(m)
}

// ── the room ────────────────────────────────────────────────────────────────

const VIEWS: [(&str, &str); 6] = [("desk", "read"), ("find", "read-find"), ("list", "read-list"), ("downloads", "read-downloads"), ("sources", "read-sources"), ("files", "read-files")];

pub fn init() {
    let g = r();
    g.on_pick_view(|k| nav::go(VIEWS.iter().find(|v| v.0 == k.as_str()).map_or("read", |v| v.1)));
    g.on_open(|k| nav::go(&format!("book:{k}")));
    g.on_resume(|k| resume(&k));
    g.on_refresh(refresh);
    g.on_link_account(link_account);
    desk::init();
    find::init();
    page::init();
    reader::init();
    loads::init();
    stock::init();
    init_prefs();
    cache::prune();
    kept_pages::prune();
    desk::side();
}

/// Once the window is there: your AniList list, and a look for new chapters.
pub fn start() {
    load_lists(false);
    count_sources();
    slint::Timer::single_shot(Duration::from_secs(8), move_in);
    slint::Timer::single_shot(Duration::from_secs(20), || look(false));
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_secs(300), || look(false)));
}

pub fn show(route: &str, again: bool) {
    let (page, arg) = route.split_once(':').unwrap_or((route, ""));
    match page {
        "book" => return page::show(arg, again),
        "reading" => {
            return match arg.rsplit_once(':') {
                Some((key, ch)) => reader::show(key, ch),
                None => nav::go("read"),
            };
        }
        _ => {}
    }
    let view = if page == "read-source" { "source" } else { VIEWS.iter().find(|v| v.1 == page).map_or("desk", |v| v.0) };
    with(|d| d.view = view.to_string());
    let g = r();
    g.set_view(ss(view));
    match view {
        "find" => {
            find::show();
            if again {
                g.set_focus_search(g.get_focus_search() + 1);
            }
        }
        "list" => {
            if again {
                load_lists(true);
            }
            desk::build_list();
        }
        "downloads" => loads::show(),
        "sources" => stock::show(again),
        "source" => stock::show_source(arg, again),
        "files" => desk::show_files(again),
        _ => {
            desk::build();
            if again {
                look(true);
            }
        }
    }
}

/// The page that's shown, by its route's first word.
fn page_now() -> String {
    ui().global::<crate::Nav>().get_page().to_string()
}

/// "Check again", for whatever is shown.
fn refresh() {
    if page_now() == "book" {
        return page::again();
    }
    match with(|d| d.view.clone()).as_str() {
        "find" => find::again(),
        "downloads" => loads::show(),
        "sources" => stock::show(true),
        "files" => desk::show_files(true),
        _ => {
            look(true);
            load_lists(true);
        }
    }
}

fn refresh_room() {
    desk::side();
    match page_now().as_str() {
        "read" => desk::build(),
        "read-list" => desk::build_list(),
        "book" => page::fill_yours(),
        _ => {}
    }
}

/// A title from your desk: straight back to where you stopped.
fn resume(key: &str) {
    let kept = store::read(|s| s.get(key).cloned());
    match kept.and_then(|k| k.place.map(|p| (k.read.contains(&p.chapter), p.chapter))) {
        Some((false, ch)) => reader::open(key, &ch),
        // that chapter is finished: its page, to go on from the next
        _ => nav::go(&format!("book:{key}")),
    }
}

/// Sources were added, taken out, switched or set up.
fn sources_changed() {
    sumidoku::forget_names();
    count_sources();
    desk::files_changed();
}

fn count_sources() {
    pool::bg(
        || sumidoku::sources().map(|s| s.len()),
        |res| {
            let Ok(n) = res else { return };
            let had = with(|d| d.sources.replace(n));
            r().set_bare(n == 0);
            if had != Some(n) {
                desk::files_changed();
                refresh_room();
            }
        },
    );
}

/// Books from the sites Read once had, found again by their names on AniList.
fn move_in() {
    if works::moving().is_none() && works::undressed().is_empty() {
        return;
    }
    pool::spawn(|| {
        works::finish_moving();
        let _ = slint::invoke_from_event_loop(refresh_room);
    });
}

// ── AniList ─────────────────────────────────────────────────────────────────

fn load_lists(force: bool) {
    let fresh_enough = with(|d| d.list_loading || (!force && d.list_at > 0 && fmt::now() - d.list_at < 600));
    if fresh_enough {
        return;
    }
    with(|d| d.list_loading = true);
    r().set_list_busy(true);
    pool::bg(
        || {
            let lists = anilist::lists();
            if let Ok(l) = &lists {
                l.iter().for_each(|l| works::glimpse(&l.entries));
            }
            lists
        },
        |res| {
            r().set_list_busy(false);
            with(|d| {
                d.list_loading = false;
                d.list_at = fmt::now();
            });
            match res {
                Ok(lists) => {
                    with(|d| {
                        for m in lists.iter().flat_map(|l| l.entries.iter()) {
                            // a title whose page was open is known better than from a list
                            match d.media.get_mut(&m.id) {
                                Some(had) => had.entry = m.entry.clone(),
                                None => {
                                    d.media.insert(m.id, m.clone());
                                }
                            }
                        }
                        d.lists = lists;
                        d.linked = Some(true);
                        d.list_error.clear();
                    });
                    rp().set_linked(ss("linked"));
                }
                Err(anilist::Trouble::NotLinked) => {
                    with(|d| {
                        d.linked = Some(false);
                        d.lists.clear();
                    });
                    rp().set_linked(ss("not"));
                }
                Err(anilist::Trouble::Other(e)) => with(|d| d.list_error = e),
            }
            refresh_room();
        },
    );
}

// ── Saved ───────────────────────────────────────────────────────────────────

fn saved_id(key: &str) -> String {
    format!("read:{key}")
}

/// Saved changed somewhere (here or in another room).
pub fn saved_changed(id: &str) {
    if id.starts_with("read:") {
        let key = with(|d| d.book_key.clone());
        sh().set_saved(crate::store::is_saved(&saved_id(&key)));
    }
}

/// A saved title: its page here. One saved from a site Read once had is looked for by name.
pub fn open_saved(item: &Value) -> bool {
    let key = item.get("extra").and_then(|e| e.get("key")).and_then(Value::as_str).unwrap_or("");
    if store::is_gone(key) {
        nav::go("read-find");
        find::search(item["title"].as_str().unwrap_or(""));
        return true;
    }
    let ours = store::media_of(key) > 0 || sumidoku::is_here(key);
    if ours {
        nav::go(&format!("book:{key}"));
    }
    ours
}

// ── new chapters ────────────────────────────────────────────────────────────

/// Look at the titles on your desk for new chapters, the ones whose turn it is (or all).
pub fn look(force: bool) {
    let every = prefs().every.parse::<i64>().map_or(0, |m| m * 60);
    if with(|d| d.checking) || (!force && every == 0) {
        return;
    }
    with(|d| d.checking = true);
    if force {
        r().set_busy(true);
    }
    pool::bg(
        move || {
            let keys = works::due(every, force);
            works::look(keys, if force { 120 } else { every - 120 })
        },
        |newly| {
            with(|d| d.checking = false);
            r().set_busy(false);
            if newly > 0 {
                toast::say(&if newly == 1 { "A new chapter on your desk".to_string() } else { format!("{newly} new chapters on your desk") });
            }
            refresh_room();
        },
    );
}

// ── keys ────────────────────────────────────────────────────────────────────

fn is(text: &str, k: slint::platform::Key) -> bool {
    text.chars().next() == Some(char::from(k)) && text.chars().count() == 1
}

/// The room's keys; true when the key was the room's.
pub fn key(text: &str) -> bool {
    use slint::platform::Key;
    let page = page_now();
    if page == "reading" {
        return reader::key(text);
    }
    let book = page == "book";
    match text {
        "1" => nav::go("read"),
        "2" => nav::go("read-find"),
        "3" => nav::go("read-list"),
        "4" => nav::go("read-downloads"),
        "5" => nav::go("read-sources"),
        "/" => {
            if page != "read-find" {
                nav::go("read-find");
            }
            r().set_focus_search(r().get_focus_search() + 1);
        }
        "r" => refresh(),
        t if book && (matches!(t, " " | "\n" | "\r") || is(t, Key::Return)) && sh().get_can_start() => page::start(),
        "s" if book => sh().invoke_toggle_save(),
        "]" if book => sh().invoke_step(1),
        "[" if book => sh().invoke_step(-1),
        "o" if book => page::open_site(),
        _ => return false,
    }
    true
}

// ── Settings → Read ─────────────────────────────────────────────────────────

fn init_prefs() {
    let s = rp();
    s.set_every_options(choices(&[("60", "Every hour"), ("180", "Every three hours"), ("360", "Every six hours"), ("1440", "Once a day"), ("never", "Manually")]));
    s.set_layout_options(choices(&[("auto", "Two side by side when the window is wide"), ("single", "One page at a time"), ("double", "Always two side by side")]));
    s.set_width_options(choices(&[("narrow", "Narrow"), ("medium", "Medium"), ("wide", "Wide")]));
    s.set_tone_options(choices(&[("auto", "Like the app"), ("paper", "Paper"), ("sepia", "Sepia"), ("night", "Night")]));
    s.on_set_rtl(|v| set_and_show("rtl", json!(v)));
    s.on_set_layout(|k| set_and_show("layout", json!(k.as_str())));
    s.on_set_webtoon_width(|k| set_and_show("webtoon_width", json!(k.as_str())));
    s.on_set_tone(|k| set_and_show("tone", json!(k.as_str())));
    s.on_set_sync(|v| set_and_show("sync", json!(v)));
    s.on_set_every(|k| set_and_show("every", json!(k.as_str())));
    s.on_set_adult(|v| {
        set_and_show("adult", json!(v));
        refresh_room();
    });
    s.on_link_account(link_account);
    show_prefs();
}

fn set_and_show(key: &str, value: Value) {
    set_pref(key, value);
    show_prefs();
}

fn show_prefs() {
    let p = prefs();
    let s = rp();
    s.set_rtl(p.rtl);
    s.set_layout(ss(&p.layout));
    s.set_webtoon_width(ss(&p.webtoon_width));
    s.set_tone(ss(&p.tone));
    s.set_sync(p.sync);
    s.set_adult(p.adult);
    s.set_every(ss(&p.every));
    reader::prefs_changed(&p);
}

/// AniList is linked in Settings → Anime, or in Read's without that room.
fn link_account() {
    nav::go(if crate::shell::has("anime") { "settings:anime" } else { "settings:read" });
}

pub fn settings_shown() {
    ui().global::<crate::Prefs>().invoke_ask_anilist();
    show_prefs();
    rp().set_linked(ss(match with(|d| d.linked) {
        Some(true) => "linked",
        Some(false) => "not",
        None => "",
    }));
}

/// What a phone is kept in step with.
pub static SHARED: crate::share::Shared = crate::share::Shared {
    kinds: &["read.books", "read.places"],
    all: |kind| Ok(store::read(|s| if kind == "read.books" { share::books(s) } else { share::places(s) })),
    take: |kind, changes| {
        store::change(|s| if kind == "read.books" { share::take_books(s, changes) } else { share::take_places(s, changes) });
        Ok(())
    },
    taken: |_| refresh_room(),
};

/// `read folder <path>` in a development script (a folder without the window that asks for
/// one), and `read say`, which prints what the open title's page says.
#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    match arg.split_once(' ').unwrap_or((arg, "")) {
        ("folder", path) => stock::add(path.to_string()),
        ("list", address) => stock::add_list(address.to_string()),
        ("tab", t) => sh().set_tab(ss(t)),
        ("search", q) => find::search(q),
        ("say", _) => page::say(),
        _ => eprintln!("read: folder <path> | list <address> | search <words> | tab <name> | say"),
    }
}

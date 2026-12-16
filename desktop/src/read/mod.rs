//! Read: manga, webtoons, light novels and web novels, read in the app.
//!
//! Like News and Films, the room's backend is here in the app: it reads the
//! sites itself (`mangaplus`, `webtoon`, `royalroad`, `ao3`, `narou`,
//! `kakuyomu`, through `net`), and keeps your desk on this computer
//! (`store`). Only legal, free sources: each is the publisher's own site, or
//! a site where authors post their own work. The Tubcal server is asked for
//! what every room shares: pictures it hasn't a door for, Saved, and AniList
//! (your list, and progress), since the account and AniList's limit live there.
//!
//! Routes: `read` (your desk), `read-find`, `read-list` (your AniList list),
//! `book:<key>` (a book's contents; `book:anilist:<id>` for an AniList title
//! not matched to a site), `reading:<key>:<chapter id>` (the reader, which
//! fills the window).

pub mod anilist;
pub mod ao3;
pub mod kakuyomu;
pub mod mangaplus;
pub mod model;
pub mod narou;
pub mod net;
pub mod pages;
pub mod proto;
pub mod royalroad;
pub mod source;
pub mod store;
pub mod text;
pub mod webtoon;

use crate::images::{self, Size};
use crate::{Choice, ReadBlock, ReadBook, ReadChapter, ReadPage, ReadPrefs, ReadShelf, ReadSource, actions, fmt, local, nav, pool, toast, ui};
use model::{Block, Book, Card, Chapter, Content, Kind};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// Lines of a book's contents to a page.
const PER_PAGE: usize = 100;

fn r() -> crate::Read<'static> {
    ui().global::<crate::Read>()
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

fn choices(list: &[(&str, &str)]) -> ModelRc<Choice> {
    vm(list.iter().map(|(k, l)| Choice { key: ss(k), label: ss(l), ..Default::default() }).collect())
}

// ── your choices ────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Prefs {
    rtl: bool,
    layout: String,
    webtoon_width: String,
    text_size: i32,
    text_width: i32,
    serif: bool,
    tone: String,
    ruby: String,
    sync: bool,
    adult: bool,
    every: String,
    off: Vec<String>,
}

fn prefs() -> Prefs {
    let v = local::get("read");
    let s = |k: &str, ok: &[&str], d: &str| v.get(k).and_then(Value::as_str).filter(|x| ok.contains(x)).unwrap_or(d).to_string();
    let b = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
    let n = |k: &str, max: i64, d: i64| v.get(k).and_then(Value::as_i64).map(|x| x.clamp(0, max)).unwrap_or(d) as i32;
    Prefs {
        rtl: b("rtl", true),
        layout: s("layout", &["auto", "single", "double"], "auto"),
        webtoon_width: s("webtoon_width", &["narrow", "medium", "wide"], "medium"),
        text_size: n("text_size", 3, 1),
        text_width: n("text_width", 2, 1),
        serif: b("serif", true),
        tone: s("tone", &["auto", "paper", "sepia", "night"], "auto"),
        ruby: s("ruby", &["after", "hide"], "after"),
        sync: b("sync", true),
        adult: b("adult", false),
        every: s("every", &["60", "180", "360", "1440", "never"], "180"),
        off: v.get("off").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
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


fn strip_px(p: &Prefs) -> f32 {
    match p.webtoon_width.as_str() {
        "narrow" => 600.0,
        "wide" => 960.0,
        _ => 760.0,
    }
}

fn on(p: &Prefs, src: &str) -> bool {
    !p.off.iter().any(|x| x == src)
}

// ── what's kept for the interface ───────────────────────────────────────────

#[derive(Default)]
struct Reading {
    key: String,
    chapter: String,
    content: Option<Content>,
    /// Pages: what's shown together (one page, or a spread).
    groups: Vec<(usize, Option<usize>)>,
    group: usize,
    /// The strip: each piece's top, in widths (its height = width × ratio).
    tops: Vec<f32>,
    /// The strip's rows that have their pictures set.
    shown: (usize, usize),
    fraction: f32,
    marked: bool,
}

#[derive(Default)]
struct Data {
    view: String,
    source: String,
    list: String,
    searching: bool,
    found: Vec<Card>,
    results: Vec<(String, Vec<Card>)>,
    pending: usize,
    token: u64,
    lists: Vec<anilist::List>,
    linked: Option<bool>,
    list_error: String,
    list_at: i64,
    list_loading: bool,
    shelf: String,
    /// AniList titles met so far, by id.
    media: HashMap<i64, anilist::Media>,
    /// The book whose page is open (or is being read).
    book: Option<Book>,
    book_key: String,
    /// When you'd last opened it, before this visit (for "new").
    seen_before: i64,
    contents_page: usize,
    newest_first: bool,
    page_media: Option<anilist::Media>,
    elsewhere: Vec<Card>,
    rd: Reading,
    checking: bool,
    last_check: i64,
    here: bool,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data { view: "desk".into(), source: "mplus".into(), list: "hottest".into(), shelf: "CURRENT".into(), ..Default::default() });
    static TIMER: slint::Timer = slint::Timer::default();
    static CHROME: slint::Timer = slint::Timer::default();
    static PLACE: slint::Timer = slint::Timer::default();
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

// ── books as rows ───────────────────────────────────────────────────────────

fn hue_of(key: &str) -> i32 {
    (key.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) % 6) as i32
}

fn chapter_word(kind: Kind) -> &'static str {
    if kind == Kind::Webtoon { "Episode" } else { "Chapter" }
}

fn number_text(n: f64) -> String {
    if n <= 0.0 {
        String::new()
    } else if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// "Chapter 12", or the chapter's own title when it has no number.
fn chapter_name(kind: Kind, number: f64, title: &str) -> String {
    let t = title.trim();
    let lower = t.to_lowercase();
    // a title that names itself ("Chapter 12", "[Season 1] Ep. 0", "第一話",
    // "1. Good Morning Brother") stays as it is
    let says_so = ["chapter", "episode", "ep.", "ch."].iter().any(|w| lower.contains(w)) || t.starts_with('#') || t.starts_with('第');
    if says_so || (number > 0.0 && model::number_in(t) == number) {
        return t.to_string();
    }
    match number_text(number) {
        n if n.is_empty() => t.to_string(),
        n if t.is_empty() => format!("{} {n}", chapter_word(kind)),
        n => format!("{} {n}: {t}", chapter_word(kind)),
    }
}

fn site_of(key: &str) -> (&'static str, &'static str) {
    match source::split(key) {
        Some((s, _)) => (s.seal, s.name),
        None => ("AL", "AniList"),
    }
}

fn base_row(key: &str, title: &str, native: &str, author: &str, cover: &str, kind: Kind) -> ReadBook {
    let (seal, name) = site_of(key);
    ReadBook {
        key: ss(key),
        title: ss(title),
        native: ss(if native == title { "" } else { native }),
        author: ss(author),
        cover: images::get(cover, Size::Thumb),
        cover_url: ss(cover),
        kind: ss(kind.key()),
        kind_word: ss(kind.word()),
        seal: ss(seal),
        source: ss(name),
        hue: hue_of(key),
        ..Default::default()
    }
}

fn place_note(k: &store::Kept) -> String {
    let Some(p) = &k.place else {
        return if k.fresh > 0 { String::new() } else { "Not started".into() };
    };
    let name = chapter_name(k.kind, p.number, if p.number > 0.0 { "" } else { &p.title });
    if k.read.contains(&p.chapter) {
        format!("{name} · finished")
    } else if p.pages > 0 {
        format!("{name} · page {} of {}", p.page + 1, p.pages)
    } else if p.fraction >= 0.98 {
        format!("{name} · finished")
    } else if p.fraction > 0.02 {
        format!("{name} · {}% through", (p.fraction * 100.0).round() as i32)
    } else {
        name
    }
}

fn kept_row(k: &store::Kept) -> ReadBook {
    let mut b = base_row(&k.key, &k.title, &k.native, &k.author, &k.cover, k.kind);
    b.note = ss(place_note(k));
    b.progress = if k.chapters > 0 { (k.read.len() as f32 / k.chapters as f32).min(1.0) } else { 0.0 };
    b.fresh = k.fresh as i32;
    b.adult = k.adult;
    b.kept = true;
    b.done = k.done;
    b
}

fn card_row(c: &Card) -> ReadBook {
    let kept = store::read(|s| s.get(&c.key).cloned());
    let mut b = match &kept {
        Some(k) => kept_row(k),
        None => base_row(&c.key, &c.title, &c.native, &c.author, &c.cover, c.kind),
    };
    if kept.is_none() {
        b.note = ss("");
    }
    if b.cover_url.is_empty() && !c.cover.is_empty() {
        b.cover = images::get(&c.cover, Size::Thumb);
        b.cover_url = ss(&c.cover);
    }
    b.line = ss(&c.line);
    b.summary = ss(c.summary.chars().take(400).collect::<String>());
    b.adult = c.adult;
    b
}

fn media_row(m: &anilist::Media) -> ReadBook {
    let key = book_key_for(m);
    let mut b = base_row(&key, &m.title, &m.native(), &m.author_line(), &m.cover(), m.kind());
    if let Some(e) = &m.entry {
        b.status = ss(anilist::status_word(&e.status));
        let total = m.chapters.unwrap_or(0);
        b.note = ss(match (e.progress, total) {
            (0, _) => String::new(),
            (p, 0) => format!("{p} chapters read"),
            (p, t) => format!("Chapter {p} of {t}"),
        });
        if total > 0 {
            b.progress = (e.progress as f32 / total as f32).min(1.0);
        }
    }
    let genres = m.genres.iter().take(3).cloned().collect::<Vec<_>>().join(" · ");
    b.line = ss(genres);
    b.summary = ss(clean_description(m.description.as_deref().unwrap_or("")).chars().take(400).collect::<String>());
    b.adult = m.adult;
    if let Some(k) = store::read(|s| s.get(&key).cloned()) {
        b.kept = true;
        b.fresh = k.fresh as i32;
    }
    b
}

/// The book a title on AniList is: a site's (by AniList's links, or as
/// matched before), else the title itself.
fn book_key_for(m: &anilist::Media) -> String {
    store::read(|s| s.book_for(m.id)).or_else(|| m.book_key()).unwrap_or_else(|| format!("anilist:{}", m.id))
}

/// AniList's descriptions carry a little HTML (`<br>`, `<i>`).
fn clean_description(s: &str) -> String {
    let s = s.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n");
    let mut out = String::with_capacity(s.len());
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&quot;", "\"").replace("&amp;", "&").replace("&#039;", "'").replace("&lt;", "<").replace("&gt;", ">");
    let mut lines: Vec<&str> = out.lines().map(str::trim).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

fn set_cover(b: &mut ReadBook, url: &str, img: &Image) -> bool {
    if b.cover_url == url && !url.is_empty() {
        b.cover = img.clone();
        true
    } else {
        false
    }
}

fn books_model(rows: Vec<ReadBook>) -> ModelRc<ReadBook> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_cover);
    ModelRc::from(m)
}

// ── the room ────────────────────────────────────────────────────────────────

pub fn init() {
    let g = r();
    g.set_views(vm(vec![
        Choice { key: ss("desk"), label: ss("Your desk"), ..Default::default() },
        Choice { key: ss("find"), label: ss("Find"), ..Default::default() },
        Choice { key: ss("list"), label: ss("Your list"), ..Default::default() },
    ]));
    g.on_pick_view(|k| match k.as_str() {
        "find" => nav::go("read-find"),
        "list" => nav::go("read-list"),
        _ => nav::go("read"),
    });
    g.on_open(|k| open_book(&k));
    g.on_resume(|k| resume(&k));
    g.on_refresh(|| {
        look(true);
        load_lists(true);
        if with(|d| d.view == "find") {
            with(|d| d.found.clear());
            show_find();
        }
    });
    g.on_pick_source(|s| {
        let first = source::get(&s).and_then(|x| x.lists.first()).map(|(k, _)| k.to_string()).unwrap_or_default();
        with(|d| {
            d.source = s.to_string();
            d.list = first;
            d.searching = false;
        });
        local::set("read_source", json!(s.as_str()));
        show_find();
    });
    g.on_pick_list(|l| {
        with(|d| {
            d.list = l.to_string();
            d.found.clear();
        });
        show_find();
    });
    g.on_search(|q| search(q.to_string()));
    g.on_clear_search(|| {
        r().set_query(ss(""));
        with(|d| d.searching = false);
        show_find();
    });
    g.on_pick_shelf(|s| {
        with(|d| d.shelf = s.to_string());
        build_list();
    });
    g.on_link_account(|| nav::go("settings:anime"));

    // a book's page
    g.on_start(start_book);
    g.on_read_chapter(|id| {
        let key = with(|d| d.book_key.clone());
        open_reader(&key, &id);
    });
    g.on_toggle_read(|id| toggle_read(&id));
    g.on_contents_step(|by| {
        with(|d| {
            let pages = d.book.as_ref().map(|b| b.chapters.len().div_ceil(PER_PAGE)).unwrap_or(1).max(1);
            d.contents_page = (d.contents_page as i32 + by).clamp(0, pages as i32 - 1) as usize;
        });
        build_contents();
    });
    g.on_set_newest_first(|v| {
        with(|d| {
            d.newest_first = v;
            d.contents_page = 0;
        });
        build_contents();
    });
    g.on_toggle_keep(toggle_keep);
    g.on_toggle_save(toggle_save);
    g.on_open_site(|| {
        let url = r().get_book_url().to_string();
        if !url.is_empty() {
            actions::open_web(&url);
        }
    });
    g.on_anilist_unlink(|| {
        let key = with(|d| d.book_key.clone());
        store::change(|s| {
            s.linked.retain(|(_, k)| *k != key);
            if let Some(k) = s.get_mut(&key) {
                k.anilist = -1;
            }
        });
        with(|d| d.page_media = None);
        r().set_anilist_state(ss("none"));
        r().set_anilist_line(ss("Not matched to a title on AniList: chapters you read here don't move your progress there."));
    });
    g.on_anilist_plan(|| {
        let Some(m) = with(|d| d.page_media.clone()) else { return };
        pool::bg(
            move || anilist::set_status(m.id, "PLANNING"),
            |res| match res {
                Ok(()) => {
                    toast::say("On your AniList list: Planning");
                    load_lists(true);
                    let key = with(|d| d.book_key.clone());
                    anilist_for_page(&key);
                }
                Err(e) => toast::bad(&e),
            },
        );
    });
    g.on_look_elsewhere(look_elsewhere);

    // the reader
    g.on_chrome_poke(poke);
    g.on_turn(turn);
    g.on_chapter_step(chapter_step);
    g.on_strip_moved(|y, w, h| strip_moved(y, w, h));
    g.on_text_moved(|y, span| text_moved(y, span));
    g.on_close_reader(close_reader);
    g.on_toggle_spread(|| {
        let p = prefs();
        let now_double = r().get_spread();
        set_pref("layout", json!(if now_double { "single" } else { "double" }));
        let _ = p;
        show_prefs();
        relayout_pages();
    });
    g.on_toggle_rtl(|| {
        let p = prefs();
        set_pref("rtl", json!(!p.rtl));
        show_prefs();
        toast::say(if p.rtl { "Left to right" } else { "Right to left, as printed in Japan" });
        relayout_pages();
    });
    g.on_set_text_size(|n| {
        set_pref("text_size", json!(n.clamp(0, 3)));
        show_prefs();
    });
    g.on_set_tone(|t| {
        set_pref("tone", json!(t.as_str()));
        show_prefs();
    });
    g.on_reader_settings(|| nav::go("settings:read"));

    pages::on_arrive(page_arrived);
    init_prefs();
    if let Some(s) = local::get("read_source").as_str().filter(|s| source::get(s).is_some()) {
        let first = source::get(s).and_then(|x| x.lists.first()).map(|(k, _)| k.to_string()).unwrap_or_default();
        with(|d| {
            d.source = s.to_string();
            d.list = first;
        });
    }
    net::prune();
    pages::prune();
    side();
}

/// Once the server answers: your AniList list, and a look for new chapters.
pub fn start() {
    load_lists(false);
    slint::Timer::single_shot(Duration::from_secs(20), || look(false));
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_secs(300), || look(false)));
}

/// Every minute (nothing yet: the page's colour follows the app's by itself).
pub fn minute() {}

pub fn show(route: &str, again: bool) {
    let (page, arg) = route.split_once(':').map(|(a, b)| (a, b.to_string())).unwrap_or((route, String::new()));
    with(|d| d.here = true);
    match page {
        "book" => show_book(&arg, again),
        "reading" => match arg.rsplit_once(':') {
            Some((key, ch)) => show_reader(key, ch),
            None => nav::go("read"),
        },
        _ => {
            let view = match page {
                "read-find" => "find",
                "read-list" => "list",
                _ => "desk",
            };
            with(|d| d.view = view.to_string());
            r().set_view(ss(view));
            match view {
                "find" => {
                    show_find();
                    if again {
                        r().set_focus_search(r().get_focus_search() + 1);
                    }
                }
                "list" => {
                    if again {
                        load_lists(true);
                    }
                    build_list();
                }
                _ => {
                    build_desk();
                    if again {
                        look(true);
                    }
                }
            }
        }
    }
}

/// The room was left for another.
pub fn left() {
    with(|d| d.here = false);
}

// ── the sidebar and the desk ────────────────────────────────────────────────

fn side() {
    let mut going: Vec<store::Kept> = store::read(|s| s.books.iter().filter(|k| k.place.is_some() && !k.done).cloned().collect());
    going.sort_by_key(|k| -k.place.as_ref().map(|p| p.at).unwrap_or(0));
    let fresh = store::read(|s| s.books.iter().filter(|k| k.fresh > 0).count());
    let g = r();
    g.set_fresh_count(fresh as i32);
    g.set_side(books_model(going.iter().take(14).map(kept_row).collect()));
}

fn build_desk() {
    side();
    let p = prefs();
    let books: Vec<store::Kept> = store::read(|s| s.books.clone());
    let mut going: Vec<&store::Kept> = books.iter().filter(|k| k.place.is_some() && !k.done).collect();
    going.sort_by_key(|k| -k.place.as_ref().map(|p| p.at).unwrap_or(0));
    let fresh: Vec<&store::Kept> = books.iter().filter(|k| k.place.is_none() && k.fresh > 0).collect();
    // shelves by kind: your books here, and what you're reading on AniList
    let reading_on_anilist: Vec<anilist::Media> = with(|d| {
        d.lists.iter().filter(|l| l.status.as_deref() == Some("CURRENT") || l.status.as_deref() == Some("REPEATING")).flat_map(|l| l.entries.iter().cloned()).collect()
    });
    let mut shelves = Vec::new();
    for (kind, title) in [(Kind::Manga, "Manga"), (Kind::Webtoon, "Webtoons"), (Kind::Novel, "Light novels"), (Kind::WebNovel, "Web novels")] {
        let mut rows: Vec<ReadBook> = books.iter().filter(|k| k.kind == kind && (p.adult || !k.adult)).map(kept_row).collect();
        let mut keys: Vec<String> = rows.iter().map(|b| b.key.to_string()).collect();
        for m in reading_on_anilist.iter().filter(|m| m.kind() == kind && (p.adult || !m.adult)) {
            let key = book_key_for(m);
            if !keys.contains(&key) {
                keys.push(key);
                rows.push(media_row(m));
            }
        }
        if rows.is_empty() {
            continue;
        }
        let n = rows.len();
        shelves.push(ReadShelf { key: ss(kind.key()), title: ss(title), note: ss(n.to_string()), books: books_model(rows) });
    }
    let g = r();
    g.set_going(books_model(going.iter().map(|k| kept_row(k)).collect()));
    g.set_fresh(books_model(fresh.iter().map(|k| kept_row(k)).collect()));
    g.set_shelves(vm(shelves));
    let with_new = books.iter().filter(|k| k.fresh > 0).count();
    let line = match (going.len(), with_new) {
        (0, 0) if books.is_empty() => "Manga, webtoons and novels, read here".to_string(),
        (0, 0) => fmt::plural_of(books.len(), "book on your desk", "books on your desk"),
        (n, 0) => format!("{} on the go", fmt::plural_of(n, "book", "books")),
        (n, w) => format!("{} on the go · {} with new chapters", fmt::plural_of(n, "book", "books"), w),
    };
    g.set_desk_line(ss(line));
    let (linked, err) = with(|d| (d.linked, d.list_error.clone()));
    g.set_linked(linked == Some(true));
    g.set_list_note(ss(if err.is_empty() { String::new() } else { format!("Your AniList list couldn't be read: {err}") }));
}

fn refresh_room() {
    side();
    let page = ui().global::<crate::Nav>().get_page().to_string();
    match page.as_str() {
        "read" => build_desk(),
        "read-list" => build_list(),
        "book" => build_book_head(),
        _ => {}
    }
}

// ── AniList ─────────────────────────────────────────────────────────────────

fn load_lists(force: bool) {
    let fresh_enough = with(|d| d.list_loading || (!force && d.list_at > 0 && fmt::now() - d.list_at < 600));
    if fresh_enough {
        return;
    }
    with(|d| d.list_loading = true);
    r().set_list_busy(true);
    pool::bg(anilist::lists, |res| {
        r().set_list_busy(false);
        with(|d| {
            d.list_loading = false;
            d.list_at = fmt::now();
        });
        match res {
            Ok(lists) => {
                // AniList's own links to a site match a title to its book
                let links: Vec<(i64, String)> = lists.iter().flat_map(|l| l.entries.iter()).filter_map(|m| m.book_key().map(|k| (m.id, k))).collect();
                store::change(|s| {
                    for (id, key) in links {
                        if s.book_for(id).is_none() && s.media_for(&key) == 0 {
                            s.link(id, &key);
                        }
                    }
                });
                with(|d| {
                    for m in lists.iter().flat_map(|l| l.entries.iter()) {
                        d.media.insert(m.id, m.clone());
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
    });
}

const SHELVES: [(&str, &str); 6] = [("CURRENT", "Reading"), ("PLANNING", "Planning"), ("COMPLETED", "Finished"), ("PAUSED", "Paused"), ("DROPPED", "Dropped"), ("REPEATING", "Rereading")];

fn build_list() {
    let p = prefs();
    let (lists, shelf, linked, err) = with(|d| (d.lists.clone(), d.shelf.clone(), d.linked, d.list_error.clone()));
    let g = r();
    g.set_linked(linked == Some(true));
    g.set_error(ss(if linked == Some(true) { String::new() } else { err }));
    let count = |st: &str| lists.iter().filter(|l| l.status.as_deref() == Some(st)).map(|l| l.entries.len()).sum::<usize>();
    g.set_list_shelves(vm(SHELVES
        .iter()
        .filter(|(k, _)| count(k) > 0 || *k == "CURRENT")
        .map(|(k, l)| Choice { key: ss(k), label: ss(l), note: ss(count(k).to_string()), ..Default::default() })
        .collect()));
    let mut entries: Vec<anilist::Media> = lists.iter().filter(|l| l.status.as_deref() == Some(shelf.as_str())).flat_map(|l| l.entries.iter().cloned()).filter(|m| p.adult || !m.adult).collect();
    entries.sort_by_key(|m| -m.entry.as_ref().map(|e| e.updated_at).unwrap_or(0));
    let kinds = |k: Kind| entries.iter().filter(|m| m.kind() == k).count();
    let mut parts = Vec::new();
    for (k, one, many) in [(Kind::Manga, "manga", "manga"), (Kind::Webtoon, "webtoon", "webtoons"), (Kind::Novel, "light novel", "light novels")] {
        let n = kinds(k);
        if n > 0 {
            parts.push(fmt::plural_of(n, one, many));
        }
    }
    g.set_listed_line(ss(parts.join(" · ")));
    g.set_listed(books_model(entries.iter().map(media_row).collect()));
}

/// The AniList title of the book whose page is open: matched before, or
/// looked for now by its title.
fn anilist_for_page(key: &str) {
    let g = r();
    if with(|d| d.linked) != Some(true) {
        g.set_anilist_state(ss("off"));
        g.set_anilist_line(ss(""));
        return;
    }
    let known = store::read(|s| s.media_for(key));
    let Some(book) = with(|d| d.book.clone()) else { return };
    if known < 0 {
        g.set_anilist_state(ss("none"));
        g.set_anilist_line(ss("Not matched to a title on AniList: chapters you read here don't move your progress there."));
        return;
    }
    g.set_anilist_state(ss("looking"));
    g.set_anilist_line(ss("Looking for it on AniList…"));
    let key = key.to_string();
    let token = current_token();
    pool::bg(
        move || -> Result<Option<anilist::Media>, String> {
            let id = if known > 0 {
                known
            } else {
                match anilist::find(&book.title, &book.native, book.kind)? {
                    Some(m) => m.id,
                    None => return Ok(None),
                }
            };
            anilist::media(id).map(Some)
        },
        move |res| {
            if current_token() != token {
                return;
            }
            match res {
                Ok(Some(m)) => {
                    store::change(|s| s.link(m.id, &key));
                    with(|d| {
                        d.media.insert(m.id, m.clone());
                        d.page_media = Some(m.clone());
                    });
                    say_anilist(&m);
                }
                Ok(None) => {
                    store::change(|s| {
                        if let Some(k) = s.get_mut(&key) {
                            k.anilist = -1;
                        }
                    });
                    r().set_anilist_state(ss("none"));
                    r().set_anilist_line(ss("Not found on AniList under this title."));
                }
                Err(_) => {
                    r().set_anilist_state(ss(""));
                    r().set_anilist_line(ss(""));
                }
            }
        },
    );
}

fn say_anilist(m: &anilist::Media) {
    let g = r();
    match &m.entry {
        Some(e) => {
            let of = m.chapters.map(|t| format!(" of {t}")).unwrap_or_default();
            let at = if e.progress > 0 { format!(" · chapter {}{of}", e.progress) } else { String::new() };
            g.set_anilist_state(ss("linked"));
            g.set_anilist_line(ss(format!("On your AniList list: {}{at}", anilist::status_word(&e.status))));
        }
        None => {
            g.set_anilist_state(ss("plan"));
            g.set_anilist_line(ss(format!("On AniList as {}; not on your list.", m.title)));
        }
    }
}

// ── find ────────────────────────────────────────────────────────────────────

fn sources_model(p: &Prefs) -> ModelRc<ReadSource> {
    vm(source::SOURCES
        .iter()
        .filter(|s| on(p, s.id))
        .map(|s| ReadSource { id: ss(s.id), name: ss(s.name), seal: ss(s.seal), about: ss(s.about), on: true, lists: choices(s.lists) })
        .collect())
}

fn show_find() {
    let p = prefs();
    let g = r();
    g.set_sources(sources_model(&p));
    let (mut src, mut list, searching) = with(|d| (d.source.clone(), d.list.clone(), d.searching));
    if !on(&p, &src) {
        if let Some(s) = source::SOURCES.iter().find(|s| on(&p, s.id)) {
            src = s.id.to_string();
            list = s.lists[0].0.to_string();
            with(|d| {
                d.source = src.clone();
                d.list = list.clone();
            });
        }
    }
    let Some(s) = source::get(&src) else { return };
    if !s.lists.iter().any(|(k, _)| *k == list) {
        list = s.lists[0].0.to_string();
        with(|d| d.list = list.clone());
    }
    g.set_source(ss(&src));
    g.set_list(ss(&list));
    g.set_lists(choices(s.lists));
    g.set_source_name(ss(s.name));
    g.set_source_about(ss(s.about));
    g.set_searching(searching);
    if searching {
        show_results();
        return;
    }
    let have = with(|d| !d.found.is_empty());
    if have {
        show_found();
        return;
    }
    g.set_found(books_model(Vec::new()));
    g.set_found_error(ss(""));
    g.set_found_busy(true);
    g.set_hidden_note(ss(""));
    let token = next_token();
    pool::bg(
        move || source::browse(&src, &list),
        move |res| {
            if current_token() != token {
                return;
            }
            r().set_found_busy(false);
            match res {
                Ok(cards) => {
                    with(|d| d.found = cards);
                    show_found();
                }
                Err(e) => r().set_found_error(ss(e)),
            }
        },
    );
}

fn visible(cards: &[Card], p: &Prefs) -> (Vec<ReadBook>, usize) {
    let shown: Vec<ReadBook> = cards.iter().filter(|c| p.adult || !c.adult).map(card_row).collect();
    let hidden = cards.len() - shown.len();
    (shown, hidden)
}

fn hidden_words(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "One work marked for adults is left out (Settings → Read).".into(),
        n => format!("{n} works marked for adults are left out (Settings → Read)."),
    }
}

fn show_found() {
    let p = prefs();
    let cards = with(|d| d.found.clone());
    let (rows, hidden) = visible(&cards, &p);
    r().set_found(books_model(rows));
    r().set_hidden_note(ss(hidden_words(hidden)));
}

fn search(q: String) {
    let q = q.trim().to_string();
    if q.is_empty() {
        with(|d| d.searching = false);
        show_find();
        return;
    }
    let p = prefs();
    let srcs: Vec<&'static str> = source::SOURCES.iter().filter(|s| on(&p, s.id)).map(|s| s.id).collect();
    let token = next_token();
    with(|d| {
        d.searching = true;
        d.results.clear();
        d.pending = srcs.len();
    });
    let g = r();
    g.set_searching(true);
    g.set_found_busy(true);
    g.set_results(vm(Vec::new()));
    g.set_hidden_note(ss(""));
    for src in srcs {
        let q = q.clone();
        pool::bg(
            move || source::search(src, &q),
            move |res| {
                if current_token() != token {
                    return;
                }
                with(|d| {
                    d.pending = d.pending.saturating_sub(1);
                    if let Ok(cards) = res {
                        if !cards.is_empty() {
                            d.results.push((src.to_string(), cards));
                        }
                    }
                    // in the sites' own order, whichever answered first
                    d.results.sort_by_key(|(s, _)| source::SOURCES.iter().position(|x| x.id == s).unwrap_or(9));
                });
                show_results();
            },
        );
    }
}

fn show_results() {
    let p = prefs();
    let (results, pending) = with(|d| (d.results.clone(), d.pending));
    let mut hidden = 0;
    let rows: Vec<ReadShelf> = results
        .iter()
        .filter_map(|(src, cards)| {
            let (books, h) = visible(cards, &p);
            hidden += h;
            if books.is_empty() {
                return None;
            }
            let s = source::get(src)?;
            let n = books.len();
            let books: Vec<ReadBook> = books.into_iter().take(8).collect();
            let note = if n > 8 { format!("the first 8 of {n}") } else { fmt::plural_of(n, "book", "books") };
            Some(ReadShelf { key: ss(src), title: ss(s.name), note: ss(note), books: books_model(books) })
        })
        .collect();
    let g = r();
    g.set_results(vm(rows));
    g.set_found_busy(pending > 0);
    g.set_hidden_note(ss(hidden_words(hidden)));
}

// ── a book's page ───────────────────────────────────────────────────────────

fn open_book(key: &str) {
    // an AniList title opened from "where to read it" is that book
    let page_media = with(|d| if d.book_key.starts_with("anilist:") { d.page_media.clone() } else { None });
    if let Some(m) = page_media {
        if with(|d| d.elsewhere.iter().any(|c| c.key == key)) {
            store::change(|s| s.link(m.id, key));
        }
    }
    nav::go(&format!("book:{key}"));
}

fn show_book(key: &str, again: bool) {
    let same = with(|d| d.book_key == key && d.book.is_some());
    let token = next_token();
    let before = store::read(|s| s.get(key).map(|k| k.opened).unwrap_or(0));
    with(|d| {
        if !same {
            d.book = None;
            d.page_media = None;
            d.elsewhere.clear();
            d.contents_page = usize::MAX;
            d.seen_before = before;
        }
        d.book_key = key.to_string();
    });
    let g = r();
    g.set_saved(crate::store::is_saved(&saved_id(key)));
    if let Some(id) = key.strip_prefix("anilist:").and_then(|x| x.parse::<i64>().ok()) {
        show_anilist_title(id, token);
        return;
    }
    if !same {
        // what's known already, while the page loads
        let row = store::read(|s| s.get(key).map(kept_row)).unwrap_or_else(|| {
            let (seal, name) = site_of(key);
            ReadBook { key: ss(key), seal: ss(seal), source: ss(name), hue: hue_of(key), ..Default::default() }
        });
        g.set_book(row);
        g.set_book_state(ss("loading"));
        g.set_book_summary(ss(""));
        g.set_book_tags(vm(Vec::new()));
        g.set_book_stats(ss(""));
        g.set_book_note(ss(""));
        g.set_book_status(ss(""));
        g.set_chapters(vm(Vec::new()));
        g.set_anilist_line(ss(""));
        g.set_anilist_state(ss(""));
        g.set_locked_note(ss(""));
        g.set_can_start(false);
        g.set_start_note(ss(""));
    }
    let ttl = if again { 60 } else { 30 * 60 };
    let key = key.to_string();
    pool::bg(
        {
            let key = key.clone();
            move || source::book(&key, ttl)
        },
        move |res| {
            if current_token() != token {
                return;
            }
            match res {
                Ok(b) => {
                    store::change(|s| {
                        if let Some(k) = s.get_mut(&b.key) {
                            k.refresh(&b);
                            k.opened = fmt::now();
                            k.fresh = 0;
                        }
                    });
                    with(|d| d.book = Some(b));
                    build_book_head();
                    build_contents();
                    anilist_for_page(&key);
                    side();
                }
                Err(e) => {
                    let g = r();
                    g.set_book_state(ss("failed"));
                    g.set_book_error(ss(e));
                    if let Some((s, id)) = source::split(&key) {
                        let _ = (s, id);
                    }
                }
            }
        },
    );
}

fn build_book_head() {
    let Some(b) = with(|d| d.book.clone()) else { return };
    let kept = store::read(|s| s.get(&b.key).cloned());
    let mut row = base_row(&b.key, &b.title, &b.native, &b.author, &b.cover, b.kind);
    if row.cover_url.is_empty() {
        row.cover = Image::default();
    } else {
        let url = b.cover.clone();
        row.cover = images::get(&url, Size::Large);
        let wanted = url.clone();
        images::when(&wanted, Size::Large, move |img| {
            let mut cur = r().get_book();
            if cur.cover_url == url {
                cur.cover = img;
                r().set_book(cur);
            }
        });
    }
    row.kept = kept.is_some();
    row.adult = b.adult;
    let g = r();
    g.set_book(row);
    g.set_book_state(ss("ready"));
    g.set_book_summary(ss(story_part(&b.summary)));
    g.set_book_status(ss(&b.status));
    let mut stats = vec![];
    let open = b.open_chapters().count();
    if !b.stats.is_empty() {
        stats.push(b.stats.clone());
    }
    if let Some(latest) = b.open_chapters().map(|c| c.at).max().filter(|t| *t > 0) {
        stats.push(format!("latest {}", fmt::ago(latest)));
    }
    g.set_book_stats(ss(stats.join(" · ")));
    g.set_book_tags(vm(b.tags.iter().take(12).map(ss).collect()));
    g.set_book_note(ss(&b.note));
    g.set_book_url(ss(&b.url));
    g.set_saved(crate::store::is_saved(&saved_id(&b.key)));
    let where_ = source::split(&b.key).map(|(s, _)| s.name).unwrap_or("");
    g.set_book_where(ss(where_));
    g.set_chapter_count(open as i32);
    // the way in: your place, the next chapter after it, or the first
    let (label, note, can) = match start_point(&b, kept.as_ref()) {
        Some((c, again)) => {
            let name = chapter_name(b.kind, c.number, &c.title);
            // the button names the chapter by its number; its title goes under
            let brief = if c.number > 0.0 { chapter_name(b.kind, c.number, "") } else { short(&name, 20) };
            match (&kept.as_ref().and_then(|k| k.place.clone()), again) {
                (_, true) => ("Read it again".to_string(), String::new(), true),
                (Some(p), _) if p.chapter == c.id => (format!("Go on: {brief}"), place_note(kept.as_ref().unwrap()), true),
                (Some(_), _) => (format!("Next: {brief}"), if brief == name { String::new() } else { name }, true),
                (None, _) => ("Start reading".to_string(), name, true),
            }
        }
        None => ("Start reading".to_string(), String::new(), false),
    };
    g.set_start_label(ss(label));
    g.set_start_note(ss(note));
    g.set_can_start(can);
    let locked_note = locked_words(&b);
    // MANGA Plus says the same in its own words under the summary
    if b.key.starts_with("mplus:") && !locked_note.is_empty() {
        g.set_book_note(ss(""));
    }
    g.set_locked_note(ss(locked_note));
}

/// A summary up to the first line that's only a row of `*`, `-`, `=` or `~`:
/// what follows is usually the author's notices (a store link, a schedule).
fn story_part(s: &str) -> &str {
    let mut at = 0;
    for line in s.split_inclusive('\n') {
        let t = line.trim();
        let rule = t.chars().count() >= 5 && t.chars().all(|c| matches!(c, '*' | '-' | '=' | '~' | '_' | '＊' | '―' | '－' | '◇' | '◆'));
        if rule && at >= 200 {
            return s[..at].trim_end();
        }
        at += line.len();
    }
    s
}

/// What can't be read here, in a sentence. MANGA Plus lists only the
/// chapters it has free (and a few locked ones), so what's missing is the gap
/// in the numbers.
fn locked_words(b: &Book) -> String {
    let locked = b.chapters.iter().filter(|c| c.locked).count();
    if b.key.starts_with("mplus:") {
        let mut open: Vec<i64> = b.open_chapters().map(|c| c.number.floor() as i64).filter(|n| *n > 0).collect();
        open.sort_unstable();
        open.dedup();
        let gap = open.windows(2).map(|w| (w[0], w[1])).max_by_key(|(a, b)| b - a).filter(|(a, b)| b - a > 1);
        return match gap {
            Some((a, b)) if b - a == 2 => format!("Chapter {} isn't free on MANGA Plus. It keeps the first chapters and the latest three free to read; the rest need its paid membership.", a + 1),
            Some((a, b)) => format!("Chapters {} to {} aren't free on MANGA Plus. It keeps the first chapters and the latest three free to read; the rest need its paid membership.", a + 1, b - 1),
            None if locked > 0 => format!("{} aren't free on MANGA Plus. They need its paid membership.", fmt::plural_of(locked, "chapter", "chapters")),
            None => String::new(),
        };
    }
    match locked {
        0 => String::new(),
        n => format!("{} {} kept for the author's supporters for now.", fmt::plural_of(n, "chapter", "chapters"), if n == 1 { "is" } else { "are" }),
    }
}

/// At most `n` characters, cut at a word.
fn clip_words(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let cut: String = s.chars().take(n).collect();
    let at = cut.rfind(char::is_whitespace).filter(|i| *i > n / 2).unwrap_or(cut.len());
    format!("{}…", cut[..at].trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == ';'))
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n - 1).collect::<String>().trim_end()) }
}

/// Where reading a book starts: the chapter you stopped in (if you hadn't
/// finished it), else the first unread one after it, else the first. `true`
/// when everything's been read.
fn start_point<'a>(b: &'a Book, kept: Option<&store::Kept>) -> Option<(&'a Chapter, bool)> {
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let first = *open.first()?;
    let Some(k) = kept else { return Some((first, false)) };
    if let Some(p) = &k.place {
        if let Some(i) = open.iter().position(|c| c.id == p.chapter) {
            if !k.read.contains(&p.chapter) {
                return Some((open[i], false));
            }
            if let Some(c) = open[i + 1..].iter().find(|c| !k.read.contains(&c.id)) {
                return Some((c, false));
            }
        }
    }
    match open.iter().find(|c| !k.read.contains(&c.id)) {
        Some(c) => Some((c, false)),
        None => Some((first, true)),
    }
}

fn build_contents() {
    let Some(b) = with(|d| d.book.clone()) else { return };
    let kept = store::read(|s| s.get(&b.key).cloned());
    let (mut page, newest, before) = with(|d| (d.contents_page, d.newest_first, d.seen_before));
    let mut order: Vec<&Chapter> = b.chapters.iter().collect();
    if newest {
        order.reverse();
    }
    let pages = order.len().div_ceil(PER_PAGE).max(1);
    if page == usize::MAX {
        // open on the stretch where you are
        let at = start_point(&b, kept.as_ref()).and_then(|(c, _)| order.iter().position(|x| x.id == c.id)).unwrap_or(0);
        page = at / PER_PAGE;
        with(|d| d.contents_page = page);
    }
    let page = page.min(pages - 1);
    let here = kept.as_ref().and_then(|k| k.place.as_ref()).map(|p| p.chapter.clone()).unwrap_or_default();
    let mut last_part = String::new();
    let rows: Vec<ReadChapter> = order
        .iter()
        .skip(page * PER_PAGE)
        .take(PER_PAGE)
        .map(|c| {
            let part = if c.part != last_part {
                last_part = c.part.clone();
                c.part.clone()
            } else {
                String::new()
            };
            let read = kept.as_ref().is_some_and(|k| k.read.contains(&c.id));
            ReadChapter {
                id: ss(&c.id),
                title: ss(if c.title.is_empty() { chapter_name(b.kind, c.number, "") } else { c.title.clone() }),
                number: ss(number_text(c.number)),
                when: ss(if c.at > 0 && fmt::now() - c.at < 30 * 86400 { fmt::ago(c.at) } else if c.at > 0 { fmt::date(c.at) } else { String::new() }),
                part: ss(part),
                read,
                here: c.id == here,
                locked: c.locked,
                fresh: before > 0 && c.at > before && !read && !c.locked,
            }
        })
        .collect();
    let g = r();
    g.set_chapters(vm(rows));
    g.set_contents_page(page as i32);
    g.set_contents_pages(pages as i32);
    g.set_newest_first(newest);
}

fn show_anilist_title(id: i64, token: u64) {
    let g = r();
    let known = with(|d| d.media.get(&id).cloned());
    if let Some(m) = &known {
        fill_anilist_title(m);
    } else {
        g.set_book(ReadBook { key: ss(format!("anilist:{id}")), seal: ss("AL"), source: ss("AniList"), hue: hue_of(&id.to_string()), ..Default::default() });
        g.set_book_state(ss("loading"));
    }
    pool::bg(
        move || anilist::media(id),
        move |res| {
            if current_token() != token {
                return;
            }
            match res {
                Ok(m) => {
                    with(|d| d.media.insert(m.id, m.clone()));
                    fill_anilist_title(&m);
                }
                Err(e) if known.is_none() => {
                    r().set_book_state(ss("failed"));
                    r().set_book_error(ss(e));
                }
                Err(_) => {}
            }
        },
    );
}

fn fill_anilist_title(m: &anilist::Media) {
    with(|d| {
        d.page_media = Some(m.clone());
        d.book = None;
    });
    let g = r();
    let mut row = media_row(m);
    row.cover = images::get(&m.cover(), Size::Large);
    let url = m.cover();
    let wanted = url.clone();
    images::when(&wanted, Size::Large, move |img| {
        let mut cur = r().get_book();
        if cur.cover_url == url {
            cur.cover = img;
            r().set_book(cur);
        }
    });
    g.set_book(row);
    g.set_book_state(ss("ready"));
    g.set_book_summary(ss(clean_description(m.description.as_deref().unwrap_or(""))));
    g.set_book_status(ss(match m.status.as_deref() {
        Some("FINISHED") => "Complete",
        Some("RELEASING") => "Ongoing",
        Some("HIATUS") => "On hiatus",
        Some("NOT_YET_RELEASED") => "Not out yet",
        _ => "",
    }));
    let mut stats = Vec::new();
    if let Some(n) = m.chapters {
        stats.push(fmt::plural_of(n as usize, "chapter", "chapters"));
    }
    if let Some(v) = m.volumes {
        stats.push(fmt::plural_of(v as usize, "volume", "volumes"));
    }
    if let Some(y) = m.year {
        stats.push(format!("from {y}"));
    }
    if let Some(sc) = m.score.filter(|s| *s > 0) {
        stats.push(format!("{sc}% on AniList"));
    }
    g.set_book_stats(ss(stats.join(" · ")));
    g.set_book_tags(vm(m.genres.iter().map(ss).collect()));
    let official: Vec<String> = m.links.iter().filter(|l| !l.site.is_empty()).map(|l| l.site.clone()).collect();
    g.set_book_note(ss(if official.is_empty() { String::new() } else { format!("AniList lists it on {}.", official.join(", ")) }));
    g.set_book_url(ss(""));
    g.set_can_start(false);
    g.set_start_note(ss(""));
    g.set_chapters(vm(Vec::new()));
    say_anilist(m);
    if m.entry.is_some() {
        g.set_anilist_state(ss("on"));
    }
    look_elsewhere();
}

/// Where an AniList title can be read: the sites searched by its names.
fn look_elsewhere() {
    let Some(m) = with(|d| d.page_media.clone()) else { return };
    let p = prefs();
    let jp = anilist::japanese_title(&m);
    let novel = m.kind() == Kind::Novel;
    let mut asks: Vec<(&'static str, String)> = Vec::new();
    if novel {
        if let Some(t) = &jp {
            asks.push(("narou", t.clone()));
            asks.push(("kakuyomu", t.clone()));
        }
        asks.push(("rr", m.title.clone()));
    } else {
        asks.push(("mplus", m.title.clone()));
        asks.push(("webtoon", m.title.clone()));
    }
    asks.retain(|(s, _)| on(&p, s));
    let names: Vec<String> = m.names().iter().map(|n| anilist::squash(n)).collect();
    let direct = m.book_key();
    r().set_elsewhere_busy(true);
    r().set_elsewhere(books_model(Vec::new()));
    let token = current_token();
    pool::bg(
        move || {
            let mut out: Vec<Card> = Vec::new();
            if let Some(k) = &direct {
                if let Ok(b) = source::book(k, 6 * 3600) {
                    out.push(Card::from(&b));
                }
            }
            for (src, q) in asks {
                if let Ok(cards) = source::search(src, &q) {
                    for c in cards {
                        let t = anilist::squash(&c.title);
                        let close = names.iter().any(|n| !n.is_empty() && (*n == t || (t.len() > 6 && n.starts_with(&t)) || (n.len() > 6 && t.starts_with(n.as_str()))));
                        if close && !out.iter().any(|x| x.key == c.key) {
                            out.push(c);
                        }
                    }
                }
            }
            out
        },
        move |cards| {
            if current_token() != token {
                return;
            }
            r().set_elsewhere_busy(false);
            r().set_elsewhere(books_model(cards.iter().map(card_row).collect()));
            with(|d| d.elsewhere = cards);
        },
    );
}

fn start_book() {
    let Some(b) = with(|d| d.book.clone()) else { return };
    let kept = store::read(|s| s.get(&b.key).cloned());
    if let Some((c, _)) = start_point(&b, kept.as_ref()) {
        open_reader(&b.key, &c.id);
    }
}

/// A book from your desk: straight back to where you stopped.
fn resume(key: &str) {
    let kept = store::read(|s| s.get(key).cloned());
    match kept.and_then(|k| k.place.map(|p| (k.read.contains(&p.chapter), p.chapter))) {
        // finished that chapter: the contents, to pick up from the next
        Some((false, ch)) => open_reader(key, &ch),
        _ => nav::go(&format!("book:{key}")),
    }
}

fn toggle_read(id: &str) {
    let Some(b) = with(|d| d.book.clone()) else { return };
    let was = store::read(|s| s.get(&b.key).is_some_and(|k| k.read.contains(id)));
    store::change(|s| {
        let k = s.keep(&b);
        if was {
            k.read.remove(id);
        } else {
            k.read.insert(id.to_string());
        }
        k.refresh(&b);
    });
    build_contents();
    build_book_head();
    side();
}

fn toggle_keep() {
    let Some(b) = with(|d| d.book.clone()) else { return };
    let kept = store::read(|s| s.get(&b.key).is_some());
    if kept {
        let back = store::read(|s| s.get(&b.key).cloned());
        store::change(|s| s.books.retain(|k| k.key != b.key));
        toast::offer("Taken off your desk", "Undo", move || {
            if let Some(k) = back.clone() {
                store::change(|s| s.books.push(k));
                refresh_room();
            }
        });
    } else {
        store::change(|s| {
            let k = s.keep(&b);
            k.opened = fmt::now();
        });
        toast::say("On your desk");
    }
    build_book_head();
    side();
}

// ── Saved ───────────────────────────────────────────────────────────────────

fn saved_id(key: &str) -> String {
    format!("read:{key}")
}

fn item_of_page() -> Option<Value> {
    let g = r();
    let b = g.get_book();
    if b.key.is_empty() {
        return None;
    }
    let url = g.get_book_url().to_string();
    let url = if url.is_empty() {
        b.key.strip_prefix("anilist:").map(|id| format!("https://anilist.co/manga/{id}")).unwrap_or_default()
    } else {
        url
    };
    Some(json!({
        "id": saved_id(&b.key),
        "platform": "read",
        "title": b.title.as_str(),
        "url": url,
        "thumbnail": if b.cover_url.is_empty() { Value::Null } else { json!(b.cover_url.as_str()) },
        "source": if b.author.is_empty() { b.source.to_string() } else { b.author.to_string() },
        "summary": clip_words(&g.get_book_summary(), 300),
        "extra": {
            "kind": "book",
            "key": b.key.as_str(),
            "book_kind": b.kind.as_str(),
            "site": b.source.as_str(),
            "author": b.author.as_str(),
            "native": b.native.as_str(),
        },
    }))
}

fn toggle_save() {
    let Some(item) = item_of_page() else { return };
    let id = item["id"].as_str().unwrap_or("").to_string();
    crate::store::remember(&item);
    actions::toggle_save(&id);
}

/// Saved changed somewhere (here or in another room).
pub fn saved_changed(id: &str) {
    if id.starts_with("read:") {
        let key = with(|d| d.book_key.clone());
        r().set_saved(crate::store::is_saved(&saved_id(&key)));
    }
}

/// A saved book: its page here.
pub fn open_saved(item: &Value) -> bool {
    let key = item.get("extra").and_then(|e| e.get("key")).and_then(Value::as_str).unwrap_or("");
    if key.is_empty() || (source::split(key).is_none() && !key.starts_with("anilist:")) {
        return false;
    }
    nav::go(&format!("book:{key}"));
    true
}

// ── new chapters ────────────────────────────────────────────────────────────

/// Look at the books on your desk for new chapters, when it's time (or now).
pub fn look(force: bool) {
    let p = prefs();
    let every = p.every.parse::<i64>().ok().map(|m| m * 60);
    let (checking, last) = with(|d| (d.checking, d.last_check));
    if checking || (!force && (every.is_none() || fmt::now() - last < every.unwrap_or(0))) {
        return;
    }
    let keys: Vec<String> = store::read(|s| s.books.iter().filter(|k| !k.done && on(&p, k.key.split(':').next().unwrap_or(""))).map(|k| k.key.clone()).collect());
    with(|d| {
        d.last_check = fmt::now();
        d.checking = !keys.is_empty();
    });
    if keys.is_empty() {
        return;
    }
    r().set_busy(true);
    let ttl = if force { 120 } else { every.unwrap_or(3 * 3600) - 120 };
    pool::bg(
        move || keys.iter().map(|k| (k.clone(), source::book(k, ttl))).collect::<Vec<_>>(),
        |res| {
            let now = fmt::now();
            let mut newly = 0;
            store::change(|s| {
                for (key, b) in res {
                    if let (Ok(b), Some(k)) = (b, s.get_mut(&key)) {
                        let before = k.fresh;
                        k.refresh(&b);
                        k.looked = now;
                        if k.fresh > before {
                            newly += k.fresh - before;
                        }
                    }
                }
            });
            with(|d| d.checking = false);
            r().set_busy(false);
            if newly > 0 {
                toast::say(&if newly == 1 { "A new chapter on your desk".to_string() } else { format!("{newly} new chapters on your desk") });
            }
            refresh_room();
        },
    );
}

// ── the reader ──────────────────────────────────────────────────────────────

fn open_reader(key: &str, chapter: &str) {
    if nav::current().starts_with("reading:") {
        nav::replace(&format!("reading:{key}:{chapter}"));
    } else {
        nav::go(&format!("reading:{key}:{chapter}"));
    }
}

fn poke() {
    let g = r();
    if !g.get_chrome() {
        g.set_chrome(true);
    }
    CHROME.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(2600), || {
            if r().get_reader_state() == "ready" {
                r().set_chrome(false);
            }
        })
    });
}

fn reading_book() -> Option<Book> {
    let key = with(|d| d.rd.key.clone());
    with(|d| d.book.clone().filter(|b| b.key == key))
}

fn show_reader(key: &str, chapter: &str) {
    let token = next_token();
    let p = prefs();
    let g = r();
    // leaving a chapter half-read keeps your place in it
    save_place_now();
    with(|d| {
        d.rd = Reading { key: key.to_string(), chapter: chapter.to_string(), ..Default::default() };
        if d.book_key != key {
            d.book = None;
            d.book_key = key.to_string();
        }
    });
    g.set_reader_state(ss("loading"));
    g.set_reader_error(ss(""));
    g.set_at_end(false);
    g.set_through(0.0);
    g.set_end_note(ss(""));
    g.set_tone(ss(&p.tone));
    g.set_rtl(p.rtl);
    g.set_text_size(p.text_size);
    g.set_text_width(p.text_width);
    g.set_text_serif(p.serif);
    g.set_strip_width(strip_px(&p));
    g.set_blocks(vm(Vec::new()));
    g.set_strip(vm(Vec::new()));
    g.set_page_a(Image::default());
    g.set_page_b(Image::default());
    g.set_chrome(true);
    poke();
    let have = with(|d| d.book.clone());
    if let Some(b) = &have {
        fill_reader_titles(b, chapter);
    } else {
        let kept = store::read(|s| s.get(key).cloned());
        g.set_chapter_title(ss(kept.as_ref().and_then(|k| k.place.as_ref().filter(|p| p.chapter == chapter).map(|p| p.title.clone())).unwrap_or_default()));
        g.set_chapter_line(ss(kept.map(|k| k.title).unwrap_or_default()));
    }
    let key = key.to_string();
    let chapter = chapter.to_string();
    pool::bg(
        move || -> Result<(Book, Content), String> {
            let b = match have {
                Some(b) => b,
                None => source::book(&key, 6 * 3600)?,
            };
            let c = source::chapter(&b, &chapter)?;
            Ok((b, c))
        },
        move |res| {
            if current_token() != token {
                return;
            }
            match res {
                Ok((b, c)) => {
                    let chapter = with(|d| d.rd.chapter.clone());
                    with(|d| d.book = Some(b.clone()));
                    store::change(|s| {
                        let k = s.keep(&b);
                        k.opened = fmt::now();
                        k.fresh = 0;
                    });
                    fill_reader_titles(&b, &chapter);
                    lay_out(&b, c);
                    side();
                }
                Err(e) => {
                    r().set_reader_state(ss("failed"));
                    r().set_reader_error(ss(e));
                    if let Some(b) = with(|d| d.book.clone()) {
                        let ch = with(|d| d.rd.chapter.clone());
                        fill_reader_titles(&b, &ch);
                    }
                }
            }
        },
    );
}

fn fill_reader_titles(b: &Book, chapter: &str) {
    let g = r();
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let at = open.iter().position(|c| c.id == chapter);
    let this = b.chapter(chapter).map(|(_, c)| c.clone()).unwrap_or_default();
    g.set_chapter_title(ss(chapter_name(b.kind, this.number, &this.title)));
    let of = match at {
        Some(i) => format!("{} of {}", i + 1, open.len()),
        None => String::new(),
    };
    g.set_chapter_line(ss([b.title.clone(), of].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")));
    let next = at.and_then(|i| open.get(i + 1));
    let prev = at.and_then(|i| i.checked_sub(1)).and_then(|i| open.get(i));
    g.set_has_next(next.is_some());
    g.set_has_prev(prev.is_some());
    g.set_next_title(ss(next.map(|c| chapter_name(b.kind, c.number, &c.title)).unwrap_or_default()));
    // chapters skipped on the way (locked ones between)
    let skipped = match (b.chapter(chapter), next) {
        (Some((i, _)), Some(n)) => b.chapters[i + 1..].iter().take_while(|c| c.id != n.id).filter(|c| c.locked).count(),
        _ => 0,
    };
    g.set_next_note(ss(match skipped {
        0 => String::new(),
        n => format!("{} between aren't free to read here.", fmt::plural_of(n, "chapter", "chapters")),
    }));
}

fn lay_out(b: &Book, c: Content) {
    let p = prefs();
    let g = r();
    let place = store::read(|s| s.get(&b.key).and_then(|k| k.place.clone()));
    let chapter = with(|d| d.rd.chapter.clone());
    let place = place.filter(|pl| pl.chapter == chapter);
    with(|d| d.rd.content = Some(c.clone()));
    let urls: Vec<String> = match &c {
        Content::Pages { pages } => pages.iter().map(|p| p.url.clone()).collect(),
        Content::Text { blocks } => blocks.iter().filter_map(|b| if let Block::Picture { url } = b { Some(url.clone()) } else { None }).collect(),
    };
    pages::chapter(&urls);
    match &c {
        Content::Pages { pages } if b.kind == Kind::Webtoon => {
            let mut tops = Vec::with_capacity(pages.len() + 1);
            let mut y = 0.0f32;
            let rows: Vec<ReadPage> = pages
                .iter()
                .map(|pg| {
                    tops.push(y);
                    let ratio = if pg.w > 0 && pg.h > 0 { pg.h as f32 / pg.w as f32 } else { 1.5 };
                    y += ratio;
                    ReadPage { url: ss(&pg.url), image: pages::get(&pg.url).unwrap_or_default(), ratio }
                })
                .collect();
            tops.push(y);
            with(|d| {
                d.rd.tops = tops;
                d.rd.shown = (0, 0);
            });
            g.set_mode(ss("strip"));
            g.set_strip(vm(rows));
            g.set_reader_state(ss("ready"));
            let frac = place.map(|p| p.fraction).unwrap_or(0.0);
            with(|d| d.rd.fraction = frac);
            // where you were, once the strip is laid out
            let w = (window_width()).min(strip_px(&p));
            let h = window_height();
            strip_moved(0.0, w, h);
            if frac > 0.01 {
                jump_to(frac);
            }
        }
        Content::Pages { pages } => {
            g.set_mode(ss("pages"));
            g.set_pages(pages.len() as i32);
            let groups = group_pages(pages, use_spread(&p, pages));
            let start = place.as_ref().map(|pl| pl.page.max(0) as usize).unwrap_or(0);
            let gi = groups.iter().position(|(a, b)| *a == start || *b == Some(start)).unwrap_or(0);
            with(|d| {
                d.rd.groups = groups;
                d.rd.group = gi;
            });
            g.set_reader_state(ss("ready"));
            show_group();
        }
        Content::Text { blocks } => {
            let japanese = b.lang == "ja";
            let minutes = (c.words() as f64 / 250.0).round() as i64;
            if minutes >= 1 {
                let line = r().get_chapter_line().to_string();
                let about = if minutes == 1 { "about a minute".to_string() } else { format!("about {minutes} minutes") };
                r().set_chapter_line(ss(if line.is_empty() { about } else { format!("{line} · {about}") }));
            }
            let rows: Vec<ReadBlock> = blocks.iter().map(|bl| block_row(bl, &p)).collect();
            g.set_japanese(japanese);
            g.set_mode(ss("text"));
            g.set_blocks(vm(rows));
            g.set_reader_state(ss("ready"));
            let pics: Vec<String> = blocks.iter().filter_map(|bl| if let Block::Picture { url } = bl { Some(url.clone()) } else { None }).collect();
            pages::want(&pics);
            let frac = place.map(|p| p.fraction).unwrap_or(0.0);
            with(|d| d.rd.fraction = frac);
            if frac > 0.01 {
                jump_to(frac);
            }
        }
    }
    // opening a chapter is a place to come back to, before any scrolling
    if g.get_mode() != "pages" {
        remember_place(0, 0);
    }
}

/// Scroll the strip or the text to a fraction of the way down, once laid out.
fn jump_to(frac: f32) {
    slint::Timer::single_shot(Duration::from_millis(160), move || {
        let g = r();
        g.set_jump_fraction(frac);
        if g.get_mode() == "strip" {
            g.set_strip_jump(g.get_strip_jump() + 1);
        } else {
            g.set_text_jump(g.get_text_jump() + 1);
        }
    });
}

fn window_width() -> f32 {
    let w = ui().window();
    w.size().width as f32 / w.scale_factor()
}

fn window_height() -> f32 {
    let w = ui().window();
    w.size().height as f32 / w.scale_factor()
}

fn block_row(b: &Block, p: &Prefs) -> ReadBlock {
    let styled = |md: &str, plain: &str| slint::StyledText::from_markdown(md).unwrap_or_else(|_| slint::StyledText::from_plain_text(plain));
    let show = p.ruby == "after";
    match b {
        Block::P { md, plain } if !md.is_empty() => ReadBlock { kind: ss("p"), text: styled(&text::ruby(md, show), &text::ruby(plain, show)), ..Default::default() },
        Block::P { plain, .. } => ReadBlock { kind: ss("p"), plain: ss(text::ruby(plain, show)), ..Default::default() },
        Block::Gap => ReadBlock { kind: ss("gap"), ..Default::default() },
        Block::Head { text: t } => ReadBlock { kind: ss("head"), plain: ss(text::ruby(t, show)), ..Default::default() },
        Block::Rule => ReadBlock { kind: ss("rule"), ..Default::default() },
        Block::Note { plain, .. } => ReadBlock { kind: ss("note"), plain: ss(text::ruby(plain, show)), ..Default::default() },
        Block::Picture { url } => ReadBlock { kind: ss("picture"), picture: pages::get(url).unwrap_or_default(), picture_url: ss(url), ratio: 1.4, ..Default::default() },
    }
}

/// Whether pages go two by two: by choice, or (auto) when the window is wide
/// enough for two portrait pages.
fn use_spread(p: &Prefs, pages: &[model::Page]) -> bool {
    match p.layout.as_str() {
        "double" => true,
        "single" => false,
        _ => {
            let portrait = pages.iter().filter(|pg| pg.h > pg.w).count() * 2 > pages.len();
            portrait && window_width() > window_height() * 1.25
        }
    }
}

/// Pages shown together: the first alone (the cover), then two by two; a
/// wide page (a spread printed as one) alone.
fn group_pages(pages: &[model::Page], spread: bool) -> Vec<(usize, Option<usize>)> {
    let wide = |i: usize| pages.get(i).is_some_and(|p| p.w > p.h && p.w > 0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        if !spread || i == 0 || wide(i) || i + 1 >= pages.len() || wide(i + 1) {
            out.push((i, None));
            i += 1;
        } else {
            out.push((i, Some(i + 1)));
            i += 2;
        }
    }
    out
}

fn relayout_pages() {
    let p = prefs();
    let g = r();
    g.set_rtl(p.rtl);
    let pages = with(|d| match &d.rd.content {
        Some(Content::Pages { pages }) => Some(pages.clone()),
        _ => None,
    });
    let Some(pages) = pages else { return };
    if g.get_mode() != "pages" {
        return;
    }
    let first = with(|d| d.rd.groups.get(d.rd.group).map(|g| g.0).unwrap_or(0));
    let groups = group_pages(&pages, use_spread(&p, &pages));
    let gi = groups.iter().position(|(a, b)| *a == first || *b == Some(first)).unwrap_or(0);
    with(|d| {
        d.rd.groups = groups;
        d.rd.group = gi;
    });
    show_group();
}

fn show_group() {
    let (pages, group, groups) = with(|d| {
        let pages = match &d.rd.content {
            Some(Content::Pages { pages }) => pages.clone(),
            _ => Vec::new(),
        };
        (pages, d.rd.group, d.rd.groups.clone())
    });
    let Some(&(a, b)) = groups.get(group) else { return };
    let g = r();
    let ratio = |i: usize| pages.get(i).filter(|p| p.w > 0 && p.h > 0).map(|p| p.h as f32 / p.w as f32).unwrap_or(1.45);
    g.set_page_a(pages::get(&pages[a].url).unwrap_or_default());
    g.set_ratio_a(ratio(a));
    g.set_has_b(b.is_some());
    if let Some(b) = b {
        g.set_page_b(pages::get(&pages[b].url).unwrap_or_default());
        g.set_ratio_b(ratio(b));
    }
    g.set_spread(groups.iter().any(|(_, b)| b.is_some()));
    g.set_page(a as i32 + 1);
    g.set_at_end(false);
    let last = b.unwrap_or(a);
    g.set_through((last + 1) as f32 / pages.len().max(1) as f32);
    // this spread first, then what comes next, then one back
    let mut want: Vec<String> = Vec::new();
    for gi in [group, group + 1, group + 2, group + 3, group.saturating_sub(1)] {
        if let Some(&(x, y)) = groups.get(gi) {
            want.push(pages[x].url.clone());
            if let Some(y) = y {
                want.push(pages[y].url.clone());
            }
        }
    }
    pages::touch(&want);
    pages::want(&want);
    with(|d| d.rd.fraction = (last + 1) as f32 / pages.len().max(1) as f32);
    remember_place(a as i32, pages.len() as i32);
}

fn page_arrived(url: &str, img: &Image) {
    let g = r();
    match g.get_mode().as_str() {
        "pages" => {
            let (pages, group) = with(|d| {
                let pages = match &d.rd.content {
                    Some(Content::Pages { pages }) => pages.clone(),
                    _ => Vec::new(),
                };
                (pages, d.rd.groups.get(d.rd.group).cloned())
            });
            if let Some((a, b)) = group {
                if pages.get(a).is_some_and(|p| p.url == url) {
                    g.set_page_a(img.clone());
                }
                if let Some(b) = b {
                    if pages.get(b).is_some_and(|p| p.url == url) {
                        g.set_page_b(img.clone());
                    }
                }
            }
        }
        "strip" => {
            let (lo, hi) = with(|d| d.rd.shown);
            let m = g.get_strip();
            for i in lo..hi.min(m.row_count()) {
                if let Some(mut row) = m.row_data(i) {
                    if row.url == url {
                        row.image = img.clone();
                        m.set_row_data(i, row);
                    }
                }
            }
        }
        _ => {
            let m = g.get_blocks();
            for i in 0..m.row_count() {
                if let Some(mut row) = m.row_data(i) {
                    if row.picture_url == url {
                        row.picture = img.clone();
                        m.set_row_data(i, row);
                    }
                }
            }
        }
    }
}

/// A page on (+1) or back (−1); past the last, the chapter's end.
fn turn(by: i32) {
    poke();
    let g = r();
    // a chapter still on its way has no pages to turn (a press then would
    // count as its end, and the next would skip it)
    if g.get_reader_state() != "ready" {
        return;
    }
    if g.get_mode() != "pages" {
        let h = window_height() * 0.85;
        nav::scroll_by(h * by as f32);
        return;
    }
    let (group, count) = with(|d| (d.rd.group, d.rd.groups.len()));
    if g.get_at_end() {
        if by > 0 {
            chapter_step(1);
        } else {
            g.set_at_end(false);
            show_group();
        }
        return;
    }
    let next = group as i32 + by;
    if next < 0 {
        if g.get_has_prev() {
            toast::say("The first page. [ goes to the chapter before.");
        }
        return;
    }
    if next as usize >= count {
        g.set_at_end(true);
        g.set_through(1.0);
        with(|d| d.rd.fraction = 1.0);
        finished_chapter();
        return;
    }
    with(|d| d.rd.group = next as usize);
    show_group();
}

fn strip_moved(y: f32, w: f32, h: f32) {
    let (tops, shown) = with(|d| (d.rd.tops.clone(), d.rd.shown));
    if tops.len() < 2 || w <= 0.0 {
        return;
    }
    let total = tops.last().copied().unwrap_or(0.0) * w;
    let g = r();
    // the pieces within three screens of the window
    let lo_y = (y - 3.0 * h) / w;
    let hi_y = (y + 4.0 * h) / w;
    let lo = tops.partition_point(|t| *t < lo_y).saturating_sub(1);
    let hi = tops.partition_point(|t| *t < hi_y).min(tops.len() - 1);
    if (lo, hi) != shown {
        let m = g.get_strip();
        let mut want = Vec::new();
        for i in 0..m.row_count() {
            let inside = i >= lo && i < hi;
            let was = i >= shown.0 && i < shown.1;
            if inside == was {
                continue;
            }
            if let Some(mut row) = m.row_data(i) {
                if inside {
                    match pages::get(&row.url) {
                        Some(img) => row.image = img,
                        None => want.push(row.url.to_string()),
                    }
                } else {
                    row.image = Image::default();
                }
                m.set_row_data(i, row);
            }
        }
        // nearest the window first
        let first_visible = tops.partition_point(|t| *t < y / w).saturating_sub(1);
        want.sort_by_key(|u| {
            (0..m.row_count()).find(|i| m.row_data(*i).is_some_and(|r| r.url == u.as_str())).map(|i| (i as i64 - first_visible as i64).abs()).unwrap_or(999)
        });
        pages::want(&want);
        let near: Vec<String> = (lo..hi).filter_map(|i| m.row_data(i).map(|r| r.url.to_string())).collect();
        pages::touch(&near);
        with(|d| d.rd.shown = (lo, hi));
    }
    let span = (total - h).max(1.0);
    let frac = (y / span).clamp(0.0, 1.0);
    progressed(frac, y + h >= total - 4.0);
}

fn text_moved(y: f32, span: f32) {
    let frac = if span <= 1.0 { 1.0 } else { (y / span).clamp(0.0, 1.0) };
    progressed(frac, frac >= 0.995);
}

fn progressed(frac: f32, end: bool) {
    let g = r();
    g.set_through(frac);
    with(|d| d.rd.fraction = frac);
    if end && !g.get_at_end() {
        g.set_at_end(true);
        finished_chapter();
    } else if !end && g.get_at_end() {
        g.set_at_end(false);
    }
    remember_place(0, 0);
}

/// Note where you are (written a moment later, not on every scroll).
fn remember_place(page: i32, pages: i32) {
    let Some(b) = reading_book() else { return };
    let (chapter, fraction) = with(|d| (d.rd.chapter.clone(), d.rd.fraction));
    let Some((_, c)) = b.chapter(&chapter) else { return };
    let place = store::Place { chapter: chapter.clone(), title: c.title.clone(), number: c.number, page, pages, fraction, at: fmt::now() };
    PENDING_PLACE.with(|p| *p.borrow_mut() = Some((b.key.clone(), place)));
    PLACE.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(1500), save_place_now));
}

thread_local! {
    static PENDING_PLACE: RefCell<Option<(String, store::Place)>> = const { RefCell::new(None) };
}

fn save_place_now() {
    let Some((key, place)) = PENDING_PLACE.with(|p| p.borrow_mut().take()) else { return };
    let Some(b) = with(|d| d.book.clone()).filter(|b| b.key == key) else { return };
    store::change(|s| {
        let k = s.keep(&b);
        k.place = Some(place);
    });
}

/// The end of a chapter: it's read, and AniList hears (never back).
fn finished_chapter() {
    if r().get_reader_state() != "ready" || with(|d| d.rd.content.is_none()) {
        return;
    }
    let marked = with(|d| std::mem::replace(&mut d.rd.marked, true));
    if marked {
        return;
    }
    let Some(b) = reading_book() else { return };
    let chapter = with(|d| d.rd.chapter.clone());
    let Some((_, c)) = b.chapter(&chapter).map(|(i, c)| (i, c.clone())) else { return };
    store::change(|s| {
        let k = s.keep(&b);
        k.read.insert(chapter.clone());
        k.refresh(&b);
    });
    save_place_now();
    let p = prefs();
    let media = store::read(|s| s.media_for(&b.key));
    let linked = with(|d| d.linked) == Some(true);
    let name = chapter_name(b.kind, c.number, "");
    let g = r();
    if !(p.sync && linked && media > 0 && c.number >= 1.0) || local::private() {
        g.set_end_note(ss(""));
        return;
    }
    let known = with(|d| d.media.get(&media).and_then(|m| m.entry.clone()));
    let n = c.number.floor() as i64;
    pool::bg(
        move || anilist::advance(media, n, known.as_ref()),
        move |res| match res {
            Ok(Some(e)) => {
                with(|d| {
                    if let Some(m) = d.media.get_mut(&media) {
                        m.entry = Some(e.clone());
                    }
                });
                r().set_end_note(ss(format!("Your AniList progress is now {name}.")));
                with(|d| d.list_at = 0);
            }
            Ok(None) => {}
            Err(e) => r().set_end_note(ss(format!("AniList couldn't be told: {e}"))),
        },
    );
}

fn chapter_step(by: i32) {
    let Some(b) = reading_book() else { return };
    let chapter = with(|d| d.rd.chapter.clone());
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let Some(i) = open.iter().position(|c| c.id == chapter) else { return };
    let j = i as i32 + by;
    if j < 0 || j as usize >= open.len() {
        toast::say(if by > 0 { "That's the last chapter out." } else { "That's the first chapter." });
        return;
    }
    let next = open[j as usize].id.clone();
    // moving on from the end of one marks it read
    if by > 0 && r().get_at_end() {
        finished_chapter();
    }
    save_place_now();
    open_reader(&b.key, &next);
}

fn close_reader() {
    save_place_now();
    if ui().window().is_fullscreen() {
        ui().window().set_fullscreen(false);
    }
    let key = with(|d| d.rd.key.clone());
    // back where you came from, unless that was another chapter
    if !nav::back() {
        nav::go(&format!("book:{key}"));
    }
}

/// The reader was left (Back, a jump elsewhere).
pub fn reader_left() {
    save_place_now();
    if ui().window().is_fullscreen() && !ui().global::<crate::Player>().get_fullscreen() {
        ui().window().set_fullscreen(false);
    }
    // the strip's pictures can go, and what was still coming
    pages::chapter(&[]);
    r().set_strip(vm(Vec::new()));
    r().set_page_a(Image::default());
    r().set_page_b(Image::default());
    side();
}

// ── keys ────────────────────────────────────────────────────────────────────

fn is(text: &str, k: slint::platform::Key) -> bool {
    text.chars().next() == Some(char::from(k)) && text.chars().count() == 1
}

/// The room's keys; true when the key was the room's.
pub fn key(text: &str) -> bool {
    use slint::platform::Key;
    let page = ui().global::<crate::Nav>().get_page().to_string();
    if page == "reading" {
        return reader_key(text);
    }
    let g = r();
    match text {
        "1" => nav::go("read"),
        "2" => nav::go("read-find"),
        "3" => nav::go("read-list"),
        "/" => {
            if page != "read-find" {
                nav::go("read-find");
            }
            g.set_focus_search(g.get_focus_search() + 1);
        }
        "r" => g.invoke_refresh(),
        " " | "\n" | "\r" if page == "book" && g.get_can_start() => start_book(),
        "s" if page == "book" => toggle_save(),
        "]" if page == "book" => g.invoke_contents_step(1),
        "[" if page == "book" => g.invoke_contents_step(-1),
        "o" if page == "book" => g.invoke_open_site(),
        t if page == "book" && is(t, Key::Return) && g.get_can_start() => start_book(),
        _ => return false,
    }
    true
}

fn reader_key(text: &str) -> bool {
    use slint::platform::Key;
    let g = r();
    poke();
    let mode = g.get_mode().to_string();
    let rtl = g.get_rtl();
    let pages = mode == "pages";
    match text {
        t if is(t, Key::Escape) || is(t, Key::Backspace) => {
            if ui().window().is_fullscreen() {
                ui().window().set_fullscreen(false);
            } else {
                close_reader();
            }
        }
        "q" => close_reader(),
        "f" => {
            let on = !ui().window().is_fullscreen();
            ui().window().set_fullscreen(on);
        }
        "n" | "]" => chapter_step(1),
        "p" | "[" => chapter_step(-1),
        "t" => {
            let now = match g.get_tone().as_str() {
                "auto" if ui().global::<crate::Theme>().get_dark() => "night".to_string(),
                "auto" => "paper".to_string(),
                t => t.to_string(),
            };
            let next = match now.as_str() {
                "paper" => "sepia",
                "sepia" => "night",
                _ => "paper",
            };
            g.invoke_set_tone(ss(next));
        }
        "+" | "=" if mode == "text" => g.invoke_set_text_size((g.get_text_size() + 1).min(3)),
        "-" if mode == "text" => g.invoke_set_text_size((g.get_text_size() - 1).max(0)),
        "d" if pages => g.invoke_toggle_spread(),
        "R" if pages => g.invoke_toggle_rtl(),
        " " if g.get_at_end() && g.get_reader_state() == "ready" => chapter_step(1),
        t if is(t, Key::Return) && g.get_at_end() && g.get_reader_state() == "ready" => chapter_step(1),
        // pages: the arrows go the way the pages do
        t if pages && is(t, Key::LeftArrow) => turn(if rtl { 1 } else { -1 }),
        t if pages && is(t, Key::RightArrow) => turn(if rtl { -1 } else { 1 }),
        " " | "j" | "l" if pages => turn(1),
        "k" | "h" if pages => turn(-1),
        t if pages && (is(t, Key::DownArrow) || is(t, Key::PageDown)) => turn(1),
        t if pages && (is(t, Key::UpArrow) || is(t, Key::PageUp)) => turn(-1),
        t if pages && is(t, Key::Home) => {
            with(|d| d.rd.group = 0);
            show_group();
        }
        t if pages && is(t, Key::End) => {
            with(|d| d.rd.group = d.rd.groups.len().saturating_sub(1));
            show_group();
        }
        // a strip or text: a screen at a time, or a little
        " " => turn(1),
        "j" => nav::scroll_by(110.0),
        "k" => nav::scroll_by(-110.0),
        "d" => nav::scroll_by(window_height() * 0.5),
        "u" => nav::scroll_by(-window_height() * 0.5),
        "G" => nav::scroll_by(1e7),
        "g" => nav::scroll_by(-1e7),
        t if is(t, Key::DownArrow) => nav::scroll_by(110.0),
        t if is(t, Key::UpArrow) => nav::scroll_by(-110.0),
        t if is(t, Key::PageDown) => turn(1),
        t if is(t, Key::PageUp) => turn(-1),
        t if is(t, Key::Home) => nav::scroll_by(-1e7),
        t if is(t, Key::End) => nav::scroll_by(1e7),
        _ => return false,
    }
    true
}

// ── Settings → Read ─────────────────────────────────────────────────────────

fn init_prefs() {
    let s = rp();
    s.set_every_options(choices(&[("60", "Every hour"), ("180", "Every three hours"), ("360", "Every six hours"), ("1440", "Once a day"), ("never", "Only when I ask")]));
    s.set_layout_options(choices(&[("auto", "Two side by side when the window is wide"), ("single", "One page at a time"), ("double", "Always two side by side")]));
    s.set_width_options(choices(&[("narrow", "Narrow"), ("medium", "Medium"), ("wide", "Wide")]));
    s.set_tone_options(choices(&[("auto", "Like the app"), ("paper", "Paper"), ("sepia", "Sepia"), ("night", "Night")]));
    s.set_ruby_options(choices(&[("after", "After the word, in brackets"), ("hide", "Left out")]));
    s.set_size_options(choices(&[("0", "Small"), ("1", "Medium"), ("2", "Large"), ("3", "Larger")]));
    s.set_measure_options(choices(&[("0", "Narrow"), ("1", "Medium"), ("2", "Wide")]));
    s.on_set_rtl(|v| {
        set_pref("rtl", json!(v));
        show_prefs();
        relayout_pages();
    });
    s.on_set_layout(|k| {
        set_pref("layout", json!(k.as_str()));
        show_prefs();
        relayout_pages();
    });
    s.on_set_webtoon_width(|k| {
        set_pref("webtoon_width", json!(k.as_str()));
        show_prefs();
    });
    s.on_set_text_size(|n| {
        set_pref("text_size", json!(n.clamp(0, 3)));
        show_prefs();
    });
    s.on_set_text_width(|n| {
        set_pref("text_width", json!(n.clamp(0, 2)));
        show_prefs();
    });
    s.on_set_serif(|v| {
        set_pref("serif", json!(v));
        show_prefs();
    });
    s.on_set_tone(|k| {
        set_pref("tone", json!(k.as_str()));
        show_prefs();
    });
    s.on_set_ruby(|k| {
        set_pref("ruby", json!(k.as_str()));
        show_prefs();
        restyle_text();
    });
    s.on_set_sync(|v| {
        set_pref("sync", json!(v));
        show_prefs();
    });
    s.on_set_adult(|v| {
        set_pref("adult", json!(v));
        show_prefs();
        with(|d| d.found.clear());
        refresh_room();
    });
    s.on_set_every(|k| {
        set_pref("every", json!(k.as_str()));
        show_prefs();
    });
    s.on_set_source(|id, v| {
        let mut p = prefs();
        p.off.retain(|x| x != id.as_str());
        if !v {
            p.off.push(id.to_string());
        }
        if p.off.len() >= source::SOURCES.len() {
            toast::say("At least one site stays on.");
            show_prefs();
            return;
        }
        set_pref("off", json!(p.off));
        show_prefs();
    });
    s.on_link_account(|| nav::go("settings:anime"));
    show_prefs();
}

fn show_prefs() {
    let p = prefs();
    let s = rp();
    s.set_rtl(p.rtl);
    s.set_layout(ss(&p.layout));
    s.set_webtoon_width(ss(&p.webtoon_width));
    s.set_text_size(p.text_size);
    s.set_text_width(p.text_width);
    s.set_serif(p.serif);
    s.set_tone(ss(&p.tone));
    s.set_ruby(ss(&p.ruby));
    s.set_sync(p.sync);
    s.set_adult(p.adult);
    s.set_every(ss(&p.every));
    s.set_sources(vm(source::SOURCES
        .iter()
        .map(|x| ReadSource { id: ss(x.id), name: ss(x.name), seal: ss(x.seal), about: ss(x.about), on: on(&p, x.id), lists: choices(&[]) })
        .collect()));
    // the reader follows at once
    let g = r();
    g.set_tone(ss(&p.tone));
    g.set_rtl(p.rtl);
    g.set_text_size(p.text_size);
    g.set_text_width(p.text_width);
    g.set_text_serif(p.serif);
    g.set_strip_width(strip_px(&p));
}

/// Readings shown or left out: the chapter's text again.
fn restyle_text() {
    let p = prefs();
    let blocks = with(|d| match &d.rd.content {
        Some(Content::Text { blocks }) => Some(blocks.clone()),
        _ => None,
    });
    if let Some(blocks) = blocks {
        r().set_blocks(vm(blocks.iter().map(|b| block_row(b, &p)).collect()));
    }
}

pub fn settings_shown() {
    show_prefs();
    let linked = with(|d| d.linked);
    rp().set_linked(ss(match linked {
        Some(true) => "linked",
        Some(false) => "not",
        None => "",
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pg(w: u32, h: u32) -> model::Page {
        model::Page { url: String::new(), w, h }
    }

    #[test]
    fn spreads_keep_the_cover_and_wide_pages_alone() {
        let pages = vec![pg(800, 1200), pg(800, 1200), pg(800, 1200), pg(1600, 1200), pg(800, 1200), pg(800, 1200)];
        assert_eq!(group_pages(&pages, true), vec![(0, None), (1, Some(2)), (3, None), (4, Some(5))]);
        assert_eq!(group_pages(&pages, false).len(), 6);
    }

    #[test]
    fn chapter_names() {
        assert_eq!(chapter_name(Kind::Manga, 1201.0, "Chapter 1201: Shuri"), "Chapter 1201: Shuri");
        assert_eq!(chapter_name(Kind::WebNovel, 3.0, "Disconnected."), "Chapter 3: Disconnected.");
        assert_eq!(chapter_name(Kind::Webtoon, 12.0, ""), "Episode 12");
        assert_eq!(chapter_name(Kind::WebNovel, 0.0, "Prologue"), "Prologue");
        assert_eq!(chapter_name(Kind::WebNovel, 1.0, "1. Good Morning Brother"), "1. Good Morning Brother");
        assert_eq!(chapter_name(Kind::Webtoon, 1.0, "[Season 1] Ep. 0"), "[Season 1] Ep. 0");
        let blurb = format!("{}\n\n*************\n\nOn sale now.", "A story. ".repeat(30));
        assert!(story_part(&blurb).ends_with("A story."));
        assert_eq!(story_part("Short.\n*****\nMore."), "Short.\n*****\nMore.");
        assert_eq!(clean_description("A <i>story</i>.<br><br><br>Two &amp; three"), "A story.\n\nTwo & three");
    }

    #[test]
    fn what_manga_plus_keeps() {
        let ch = |n: f64, locked: bool| Chapter { id: n.to_string(), number: n, locked, ..Default::default() };
        let b = Book { key: "mplus:100020".into(), chapters: vec![ch(1.0, false), ch(2.0, false), ch(3.0, false), ch(4.0, true), ch(1198.0, true), ch(1199.0, false), ch(1200.0, false), ch(1201.0, false)], ..Default::default() };
        assert!(locked_words(&b).starts_with("Chapters 4 to 1198 aren't free"));
        let rr = Book { key: "rr:1".into(), chapters: vec![ch(1.0, false), ch(2.0, true)], ..Default::default() };
        assert_eq!(locked_words(&rr), "1 chapter is kept for the author's supporters for now.");
    }

    #[test]
    fn where_reading_starts() {
        let b = Book {
            key: "rr:1".into(),
            chapters: (1..=4).map(|i| Chapter { id: i.to_string(), number: i as f64, locked: i == 2, ..Default::default() }).collect(),
            ..Default::default()
        };
        assert_eq!(start_point(&b, None).map(|(c, _)| c.id.as_str()), Some("1"));
        let mut k = store::Kept::of(&b);
        k.read.insert("1".into());
        k.place = Some(store::Place { chapter: "1".into(), ..Default::default() });
        // 2 is locked: on to 3
        assert_eq!(start_point(&b, Some(&k)).map(|(c, _)| c.id.as_str()), Some("3"));
        k.read.extend(["3".to_string(), "4".to_string()]);
        assert_eq!(start_point(&b, Some(&k)).map(|(c, again)| (c.id.as_str(), again)), Some(("1", true)));
    }
}

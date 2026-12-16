//! News: any feeds you like (RSS, Atom, JSON Feed), read by the app itself and
//! laid out as a morning paper, with a reader that shows each article as clean
//! text and pictures.
//!
//! Unlike the rest of the app, this room doesn't go through the Tubcal server:
//! the feeds, the article pages and what you've read are all handled here, in
//! Rust (`net`, `feeds`, `store`, `article`, `blocks`). The server is asked
//! only for what every room shares: pictures (through its guarded `/api/img`)
//! and Saved.
//!
//! Routes: `news` (the front page), `news-latest` (every story by day),
//! `feed:<id>` (one feed), `story:<id>` (the reader).
//!
//! The front page is laid out once and then kept: reading a story dims it
//! where it is instead of moving everything up. It's laid out again when a
//! look at the feeds brings something new, when you ask for new stories, and
//! when you come back to the room from elsewhere.

pub mod article;
pub mod blocks;
pub mod feeds;
pub mod net;
pub mod season;
pub mod store;

use crate::images::{self, Size};
use crate::{Choice, News, NewsBlock, NewsFeed, NewsLine, NewsSection, NewsStory, actions, fmt, local, nav, pool, toast, ui};
use article::{Article, Whole};
use blocks::Block;
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Stories per part of the front page.
const PICTURED: usize = 5;
const WIRE: usize = 9;
const BRIEF: usize = 5;
/// The reader's rail shows this many stories around the one you're on.
const RAIL: usize = 48;
/// Read ahead at most this many pages per look.
const AHEAD_MAX: usize = 18;

// ── what's kept for the interface ───────────────────────────────────────────

#[derive(Default, Clone)]
struct Front {
    lede: Option<String>,
    brief: Vec<String>,
    /// (feed, its lead with a picture, the column beside it, numbered columns under)
    parts: Vec<(String, Option<String>, Vec<String>, Vec<String>)>,
}

#[derive(Default)]
struct Data {
    view: String,
    feed: String,
    unread_only: bool,
    front: Option<Front>,
    /// The list on screen (Latest, a feed): what it was made for, and its stories.
    list_for: (String, String, bool),
    list: Vec<String>,
    /// The page's stories in reading order, for the keys.
    order: Vec<String>,
    /// Where each part of the front page starts in `order`.
    part_starts: Vec<usize>,
    cursor: String,
    /// The reader: the story, and the stories it was opened among.
    reading: String,
    context: Vec<String>,
    token: u64,
    /// A saved story that isn't among the feeds' any more.
    loose: Option<store::Story>,
    /// Whether the room was on screen at the last `show`.
    here: bool,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data { view: "front".into(), ..Default::default() });
    static TIMER: slint::Timer = slint::Timer::default();
}

static LOOKING: AtomicBool = AtomicBool::new(false);

fn nw() -> News<'static> {
    ui().global::<News>()
}

fn with<T>(f: impl FnOnce(&mut Data) -> T) -> T {
    D.with(|d| f(&mut d.borrow_mut()))
}

fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

// ── your choices ────────────────────────────────────────────────────────────

struct Prefs {
    every: String,
    whole: Whole,
    whole_key: String,
    ahead: bool,
    keep: i64,
    size: i32,
}

fn prefs() -> Prefs {
    let v = local::get("news");
    let every = v.get("every").and_then(Value::as_str).filter(|s| ["15", "30", "60", "180", "never"].contains(s)).unwrap_or("30").to_string();
    let whole_key = v.get("whole").and_then(Value::as_str).filter(|s| ["short", "always", "never"].contains(s)).unwrap_or("short").to_string();
    Prefs {
        every,
        whole: Whole::from_key(&whole_key),
        whole_key,
        ahead: v.get("ahead").and_then(Value::as_bool).unwrap_or(true),
        keep: v.get("keep").and_then(Value::as_str).and_then(|s| s.parse().ok()).filter(|d| [7, 30, 90].contains(d)).unwrap_or(30),
        size: v.get("size").and_then(Value::as_i64).map(|n| n.clamp(0, 2) as i32).unwrap_or(1),
    }
}

fn set_pref(key: &str, value: Value) {
    let mut v = local::get("news");
    if !v.is_object() {
        v = json!({});
    }
    v[key] = value;
    local::set("news", v);
}

fn every_secs(p: &Prefs) -> Option<i64> {
    p.every.parse::<i64>().ok().map(|m| m * 60)
}

// ── how things read ─────────────────────────────────────────────────────────

fn seal_of(name: &str) -> String {
    name.trim()
        .trim_start_matches("The ")
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "·".into())
}

fn tint_of(id: &str) -> i32 {
    (id.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 5) as i32
}

fn host_of(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

fn nameplate() -> &'static str {
    match fmt::part_of_day() {
        "Morning" => "The Morning Paper",
        "Afternoon" => "The Afternoon Paper",
        "Evening" => "The Evening Paper",
        _ => "The Late Paper",
    }
}

thread_local! {
    /// The paper has one feed: its name isn't said on every line.
    static ONE_FEED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn row(s: &store::Story, feed: Option<&store::Feed>, read: bool, number: usize, big: bool) -> NewsStory {
    let name = if ONE_FEED.with(|o| o.get()) { String::new() } else { feed.map(store::Feed::shown).unwrap_or_default() };
    let fid = feed.map(|f| f.id.clone()).unwrap_or_default();
    NewsStory {
        id: ss(&s.id),
        feed: ss(&fid),
        seal: ss(seal_of(&name)),
        tint: tint_of(&fid),
        source: ss(&name),
        title: ss(&s.title),
        dek: ss(&s.summary),
        site: ss(host_of(&s.link)),
        when: ss(fmt::ago(s.at)),
        counts: ss(&s.counts),
        picture: images::get(&s.image, if big { Size::Large } else { Size::Thumb }),
        picture_url: ss(&s.image),
        read,
        saved: crate::store::is_saved(&s.id),
        number: number as i32,
    }
}

fn set_pic(s: &mut NewsStory, url: &str, img: &Image) -> bool {
    if s.picture_url == url && !url.is_empty() {
        s.picture = img.clone();
        true
    } else {
        false
    }
}

fn set_lead_pic(p: &mut NewsSection, url: &str, img: &Image) -> bool {
    set_pic(&mut p.lead, url, img)
}

fn set_line_pic(l: &mut NewsLine, url: &str, img: &Image) -> bool {
    set_pic(&mut l.story, url, img)
}

fn set_block_pic(b: &mut NewsBlock, url: &str, img: &Image) -> bool {
    if b.picture_url == url && !url.is_empty() {
        b.picture = img.clone();
        true
    } else {
        false
    }
}

fn stories_model(rows: Vec<NewsStory>) -> ModelRc<NewsStory> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_pic);
    ModelRc::from(m)
}

// ── the room ────────────────────────────────────────────────────────────────

pub fn init() {
    let n = nw();
    n.set_every_options(ModelRc::from(Rc::new(VecModel::from(
        [("15", "Every 15 minutes"), ("30", "Every half hour"), ("60", "Every hour"), ("180", "Every three hours"), ("never", "Only when I ask")]
            .iter()
            .map(|(k, l)| Choice { key: ss(k), label: ss(l), ..Default::default() })
            .collect::<Vec<_>>(),
    ))));
    n.set_whole_options(ModelRc::from(Rc::new(VecModel::from(
        [("short", "When the feed is short"), ("always", "Always"), ("never", "Never")]
            .iter()
            .map(|(k, l)| Choice { key: ss(k), label: ss(l), ..Default::default() })
            .collect::<Vec<_>>(),
    ))));
    n.set_keep_options(ModelRc::from(Rc::new(VecModel::from(
        [("7", "A week"), ("30", "A month"), ("90", "Three months")]
            .iter()
            .map(|(k, l)| Choice { key: ss(k), label: ss(l), ..Default::default() })
            .collect::<Vec<_>>(),
    ))));
    show_prefs();

    n.on_refresh(|| look(true));
    n.on_open(|id| open(&id));
    n.on_open_feed(|id| nav::go(&format!("feed:{id}")));
    n.on_pick_view(|k| match k.as_str() {
        "front" => nav::go("news"),
        "latest" => nav::go("news-latest"),
        _ => {}
    });
    n.on_toggle_read(|id| toggle_read(&id));
    n.on_toggle_save(|id| toggle_save(&id));
    n.on_mark_all_read(mark_all_read);
    n.on_toggle_unread_only(toggle_unread_only);
    n.on_step(step);
    n.on_open_original(|| {
        if let Some(s) = reading_story() {
            actions::open_web(&s.link);
        }
    });
    n.on_open_comments(|| {
        if let Some(s) = reading_story() {
            actions::open_web(&s.comments);
        }
    });
    n.on_link(|l| follow_link(&l));
    n.on_play_video(|id| crate::player::open_video(&id, None));
    n.on_copy_link(|| {
        if let Some(s) = reading_story().filter(|s| !s.link.is_empty()) {
            actions::copy(&s.link);
            toast::say("Link copied");
        }
    });
    n.on_set_text_size(|n| {
        let n = n.clamp(0, 2);
        set_pref("size", json!(n));
        nw().set_text_size(n);
    });
    n.on_close_reader(|| {
        if !nav::back() {
            nav::go("news");
        }
    });
    // Settings
    n.on_add(|t| add(t.to_string()));
    n.on_add_idea(|u| add(u.to_string()));
    n.on_remove(|id| remove(&id));
    n.on_rename(|id| {
        let name = store::lock().feed(&id).map(store::Feed::shown).unwrap_or_default();
        nw().set_rename_text(ss(name));
        nw().set_renaming(id);
    });
    n.on_renamed(|id, name| {
        {
            let mut st = store::lock();
            let own = st.feed(&id).map(|f| f.title.clone()).unwrap_or_default();
            let name = feeds::squash(&name);
            if let Some(f) = st.feeds.iter_mut().find(|f| f.id == id.as_str()) {
                f.name = if name == own { String::new() } else { name };
            }
        }
        store::save_kept();
        nw().set_renaming(ss(""));
        changed(true);
    });
    n.on_move(|id, by| {
        {
            let mut st = store::lock();
            if let Some(i) = st.feeds.iter().position(|f| f.id == id.as_str()) {
                let j = (i as i32 + by).clamp(0, st.feeds.len() as i32 - 1) as usize;
                let f = st.feeds.remove(i);
                st.feeds.insert(j, f);
            }
        }
        store::save_kept();
        with(|d| d.front = None);
        changed(true);
    });
    n.on_set_every(|k| {
        set_pref("every", json!(k.as_str()));
        show_prefs();
        side();
    });
    n.on_set_whole(|k| {
        set_pref("whole", json!(k.as_str()));
        show_prefs();
    });
    n.on_set_ahead(|v| {
        set_pref("ahead", json!(v));
        show_prefs();
    });
    n.on_set_keep(|k| {
        set_pref("keep", json!(k.as_str()));
        show_prefs();
    });
    n.on_export_opml(export_opml);

    article::prune();
    side();
}

/// Once the window is up: the first look, and a look whenever one is due.
pub fn start() {
    slint::Timer::single_shot(Duration::from_secs(2), || look(false));
    TIMER.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_secs(60), || look(false)));
}

fn show_prefs() {
    let p = prefs();
    let n = nw();
    n.set_every(ss(&p.every));
    n.set_whole(ss(&p.whole_key));
    n.set_ahead(p.ahead);
    n.set_keep(ss(p.keep.to_string()));
    n.set_text_size(p.size);
}

pub fn show(route: &str, again: bool) {
    let (page, arg) = route.split_once(':').map(|(a, b)| (a, b.to_string())).unwrap_or((route, String::new()));
    let was_here = with(|d| std::mem::replace(&mut d.here, true));
    match page {
        "story" => show_story(&arg),
        _ => {
            let view = match page {
                "news-latest" => "latest",
                "feed" => "feed",
                _ => "front",
            };
            with(|d| {
                d.view = view.to_string();
                d.feed = arg.clone();
                d.reading.clear();
                if again || !was_here {
                    d.front = None;
                    d.list_for = Default::default();
                    d.cursor.clear();
                }
            });
            nw().set_rail_open(false);
            build();
            if again {
                look(true);
            }
        }
    }
}

/// The room was left for another.
pub fn left() {
    with(|d| d.here = false);
}

/// Something happened to the stories or the feeds: draw it again. `relayout`
/// lets the front page and the lists be made afresh.
fn changed(relayout: bool) {
    if relayout {
        with(|d| {
            d.front = None;
            d.list_for = Default::default();
        });
    }
    side();
    let page = ui().global::<crate::Nav>().get_page();
    if page == "story" {
        restyle_reader();
    } else if ui().global::<crate::Nav>().get_section() == "news" {
        build();
    }
}

/// The sidebar's feeds, Settings' list, the counts.
fn side() {
    let p = prefs();
    let st = store::lock();
    let mut unread_all = 0;
    let rows: Vec<NewsFeed> = st
        .feeds
        .iter()
        .map(|f| {
            let unread = st.unread_in(&f.id);
            unread_all += unread;
            let count = st.stories.iter().filter(|s| s.feed == f.id && s.current).count();
            let note = if !f.error.is_empty() {
                f.error.clone()
            } else if f.fetched == 0 {
                "Not read yet".to_string()
            } else {
                format!("Read {} · {}", fmt::ago(f.fetched), fmt::plural_of(count, "story", "stories"))
            };
            let name = f.shown();
            NewsFeed {
                id: ss(&f.id),
                seal: ss(seal_of(&name)),
                tint: tint_of(&f.id),
                name: ss(&name),
                unread: unread as i32,
                site: ss(host_of(if f.site.is_empty() { &f.url } else { &f.site })),
                url: ss(&f.url),
                note: ss(note),
                bad: !f.error.is_empty(),
            }
        })
        .collect();
    ONE_FEED.with(|o| o.set(st.feeds.len() == 1));
    let added: HashSet<String> = st.feeds.iter().map(|f| f.url.clone()).collect();
    let failing = st.feeds.iter().filter(|f| !f.error.is_empty()).count();
    let last = st.feeds.iter().map(|f| f.checked).max().unwrap_or(0);
    let feeds_n = st.feeds.len();
    drop(st);
    let n = nw();
    n.set_no_feeds(feeds_n == 0);
    n.set_unread(unread_all as i32);
    n.set_feeds(ModelRc::from(Rc::new(VecModel::from(rows))));
    n.set_ideas(ModelRc::from(Rc::new(VecModel::from(
        IDEAS
            .iter()
            .filter(|(u, _, _)| !added.contains(*u))
            .map(|(u, name, note)| NewsFeed { url: ss(u), name: ss(name), note: ss(note), ..Default::default() })
            .collect::<Vec<_>>(),
    ))));
    n.set_trouble(ss(match failing {
        0 => String::new(),
        1 => "One feed couldn't be read".to_string(),
        k => format!("{k} feeds couldn't be read"),
    }));
    let next = every_secs(&p).map(|s| last + s).filter(|_| last > 0);
    n.set_state_line(ss(match (last, next) {
        (0, _) => "Not read yet".to_string(),
        (l, Some(nx)) => format!("Read {} · next at {}", fmt::ago(l), fmt::clock_at(nx.max(fmt::now() + 60))),
        (l, None) => format!("Read {}", fmt::ago(l)),
    }));
    n.set_next_look(ss(match next {
        Some(nx) => format!("Tubcal looks again at {}.", fmt::clock_at(nx.max(fmt::now() + 60))),
        None => "Press r to look for new stories.".to_string(),
    }));
    n.set_nameplate(ss(nameplate()));
    n.set_date_line(ss(chrono::Local::now().format("%A %-d %B %Y").to_string()));
    let (season, note) = season::today();
    n.set_season(ss(season));
    n.set_season_note(ss(note));
}

// ── the front page ──────────────────────────────────────────────────────────

/// Which stories go where. The lead is an unread story near the top of its
/// feed, one with a picture if there is one; "In brief" takes the next few,
/// a feed at a time; each feed's part takes its own, unread first.
fn lay_out(st: &store::Store) -> Front {
    let now = fmt::now();
    let unread = |s: &&store::Story| !st.is_read(&s.id);
    let feed_rank: HashMap<&str, usize> = st.feeds.iter().enumerate().map(|(i, f)| (f.id.as_str(), i)).collect();
    let mut taken: HashSet<String> = HashSet::new();

    // the lead
    let mut cands: Vec<&store::Story> = st.stories.iter().filter(unread).filter(|s| s.current || now - s.at < 2 * 86400).collect();
    cands.sort_by_key(|s| (s.image.is_empty() || small(s), s.rank.min(8), feed_rank.get(s.feed.as_str()).copied().unwrap_or(99), -s.at));
    let mut lede = cands.first().map(|s| s.id.clone());
    if lede.is_none() {
        // all read: today's top story, dimmed
        let mut all: Vec<&store::Story> = st.stories.iter().filter(|s| s.current).collect();
        all.sort_by_key(|s| (s.image.is_empty(), s.rank, -s.at));
        lede = all.first().map(|s| s.id.clone());
    }
    if let Some(l) = &lede {
        taken.insert(l.clone());
    }

    // in brief: the next few, taking turns between the feeds
    let mut by_feed: Vec<Vec<&store::Story>> = st
        .feeds
        .iter()
        .map(|f| {
            let mut v: Vec<&store::Story> = st.stories.iter().filter(|s| s.feed == f.id && s.current && !taken.contains(&s.id)).filter(unread).collect();
            v.sort_by_key(|s| (s.rank, -s.at));
            v
        })
        .collect();
    let mut brief = Vec::new();
    let mut turn = 0;
    while brief.len() < BRIEF && by_feed.iter().any(|v| !v.is_empty()) {
        let k = turn % by_feed.len();
        if !by_feed[k].is_empty() {
            let s = by_feed[k].remove(0);
            brief.push(s.id.clone());
            taken.insert(s.id.clone());
        }
        turn += 1;
    }

    // each feed's part: a paper of one feed shows more of it
    let more = match st.feeds.len() {
        1 => 12,
        2 => 6,
        _ => 0,
    };
    let wire = if st.feeds.len() == 1 { 18 } else { WIRE };
    let mut parts = Vec::new();
    for f in &st.feeds {
        let mut mine: Vec<&store::Story> = st.stories.iter().filter(|s| s.feed == f.id && !taken.contains(&s.id)).collect();
        // unread first, in the feed's own order; then what you read today
        mine.sort_by_key(|s| (st.is_read(&s.id), !s.current, s.rank, -s.at));
        mine.retain(|s| !st.is_read(&s.id) || (s.current && now - st.read.get(&s.id).copied().unwrap_or(0) < 18 * 3600));
        if mine.is_empty() {
            continue;
        }
        let pictured = mine.iter().take(PICTURED).filter(|s| !s.image.is_empty()).count() >= 2;
        if pictured {
            let lead_at = mine.iter().position(|s| !s.image.is_empty()).unwrap_or(0);
            let lead = mine.remove(lead_at);
            let side: Vec<String> = mine.iter().take(PICTURED - 1).map(|s| s.id.clone()).collect();
            let under: Vec<String> = mine.iter().skip(PICTURED - 1).take(more).map(|s| s.id.clone()).collect();
            parts.push((f.id.clone(), Some(lead.id.clone()), side, under));
        } else {
            let rest: Vec<String> = mine.iter().take(wire).map(|s| s.id.clone()).collect();
            parts.push((f.id.clone(), None, rest, Vec::new()));
        }
    }
    Front { lede, brief, parts }
}

fn build() {
    let (view, feed, unread_only) = with(|d| (d.view.clone(), d.feed.clone(), d.unread_only));
    let n = nw();
    n.set_view(ss(&view));
    n.set_unread_only(unread_only);
    n.set_loaded(true);
    side();
    match view.as_str() {
        "front" => build_front(),
        _ => build_list(&view, &feed, unread_only),
    }
    let cursor = with(|d| d.cursor.clone());
    n.set_cursor(ss(cursor));
}

fn build_front() {
    let n = nw();
    let st = store::lock();
    let front = match with(|d| d.front.clone()) {
        Some(f) => f,
        None => {
            let f = lay_out(&st);
            with(|d| d.front = Some(f.clone()));
            f
        }
    };
    let feed_of = |s: &store::Story| st.feed(&s.feed);
    let mut order = Vec::new();
    let mut starts = Vec::new();
    let story = |id: &str| st.story(id);

    // the lead
    match front.lede.as_deref().and_then(story) {
        Some(s) => {
            n.set_has_lede(true);
            n.set_lede(row(s, feed_of(s), st.is_read(&s.id), 0, true));
            order.push(s.id.clone());
            let url = s.image.clone();
            let want = url.clone();
            images::when(&want, Size::Large, move |img| {
                let n = nw();
                let mut l = n.get_lede();
                if l.picture_url == url.as_str() {
                    l.picture = img;
                    n.set_lede(l);
                }
            });
        }
        None => {
            n.set_has_lede(false);
            n.set_lede(NewsStory::default());
        }
    }
    starts.push(0);
    let brief: Vec<NewsStory> = front
        .brief
        .iter()
        .filter_map(|id| story(id))
        .enumerate()
        .map(|(i, s)| {
            order.push(s.id.clone());
            row(s, feed_of(s), st.is_read(&s.id), i + 1, false)
        })
        .collect();
    n.set_brief(stories_model(brief));

    let mut parts = Vec::new();
    for (fid, lead, rest, under) in &front.parts {
        let Some(f) = st.feed(fid) else { continue };
        starts.push(order.len());
        let lead_row = lead.as_deref().and_then(story).map(|s| {
            order.push(s.id.clone());
            row(s, Some(f), st.is_read(&s.id), 0, true)
        });
        let rows: Vec<NewsStory> = rest
            .iter()
            .filter_map(|id| story(id))
            .enumerate()
            .map(|(i, s)| {
                order.push(s.id.clone());
                row(s, Some(f), st.is_read(&s.id), i + 1, false)
            })
            .collect();
        let under_rows: Vec<NewsStory> = under
            .iter()
            .filter_map(|id| story(id))
            .enumerate()
            .map(|(i, s)| {
                order.push(s.id.clone());
                row(s, Some(f), st.is_read(&s.id), i + 1, false)
            })
            .collect();
        let unread = st.unread_in(fid);
        let total = st.stories.iter().filter(|s| s.feed == *fid).count();
        let name = f.shown();
        parts.push(NewsSection {
            feed: ss(fid),
            seal: ss(seal_of(&name)),
            tint: tint_of(fid),
            note: ss(if unread == 0 { "Nothing new".to_string() } else { format!("{unread} new") }),
            pictured: lead_row.is_some(),
            lead: lead_row.unwrap_or_default(),
            stories: stories_model(rows),
            more_stories: stories_model(under_rows),
            more: ss(format!("All {total} from {name}")),
            name: ss(&name),
        });
    }
    let parts_model = Rc::new(VecModel::from(parts));
    images::watch_model(&parts_model, set_lead_pic);
    n.set_sections(ModelRc::from(parts_model));
    let all_unread: usize = st.feeds.iter().map(|f| st.unread_in(&f.id)).sum();
    n.set_all_read(all_unread == 0 && !st.stories.is_empty());
    let feeds_n = st.feeds.len();
    drop(st);
    ears(all_unread, &format!("from {}", fmt::plural_of(feeds_n, "feed", "feeds")));
    n.set_nameplate(ss(nameplate()));
    with(|d| {
        d.order = order;
        d.part_starts = starts;
    });
}

fn ears(unread: usize, note: &str) {
    let n = nw();
    if n.get_no_feeds() {
        n.set_ear_figure(ss("0"));
        n.set_ear_kicker(ss("FEEDS"));
        n.set_ear_note(ss("Add one in Settings"));
        return;
    }
    n.set_ear_figure(ss(if unread == 0 { "—".to_string() } else { unread.to_string() }));
    n.set_ear_kicker(ss(match unread {
        0 => "ALL READ",
        1 => "NEW STORY",
        _ => "NEW STORIES",
    }));
    n.set_ear_note(ss(note));
}

fn build_list(view: &str, feed: &str, unread_only: bool) {
    let n = nw();
    let st = store::lock();
    let key = (view.to_string(), feed.to_string(), unread_only);
    let ids = match with(|d| (d.list_for == key).then(|| d.list.clone())) {
        Some(ids) if !ids.is_empty() => ids,
        _ => {
            let mut v: Vec<&store::Story> = st.stories.iter().filter(|s| view != "feed" || s.feed == feed).filter(|s| !unread_only || !st.is_read(&s.id)).collect();
            v.sort_by_key(|s| -s.at);
            let ids: Vec<String> = v.iter().take(500).map(|s| s.id.clone()).collect();
            with(|d| {
                d.list_for = key.clone();
                d.list = ids.clone();
            });
            ids
        }
    };
    let mut lines: Vec<NewsLine> = Vec::new();
    let mut day = String::new();
    let mut head_at = 0usize;
    let mut count = 0usize;
    let mut order = Vec::new();
    for id in &ids {
        let Some(s) = st.story(id) else { continue };
        let label = fmt::day_label(s.at);
        if label != day {
            if !lines.is_empty() {
                lines[head_at].count = ss(count.to_string());
            }
            day = label.clone();
            head_at = lines.len();
            count = 0;
            lines.push(NewsLine { head: true, label: ss(&label), ..Default::default() });
        }
        count += 1;
        order.push(s.id.clone());
        lines.push(NewsLine { story: row(s, st.feed(&s.feed), st.is_read(&s.id), 0, false), ..Default::default() });
    }
    if !lines.is_empty() {
        lines[head_at].count = ss(count.to_string());
    }
    let feed_unread = if view == "feed" { st.unread_in(feed) } else { st.feeds.iter().map(|f| st.unread_in(&f.id)).sum() };
    let f = st.feed(feed).cloned();
    let feeds_n = st.feeds.len();
    drop(st);
    let model = Rc::new(VecModel::from(lines));
    images::watch_model(&model, set_line_pic);
    n.set_lines(ModelRc::from(model));
    n.set_list_empty(ss(if unread_only { "Nothing unread here" } else { "No stories here yet" }));
    match (view, f) {
        ("feed", Some(f)) => {
            let name = f.shown();
            n.set_nameplate(ss(&name));
            n.set_feed(NewsFeed { id: ss(&f.id), name: ss(&name), url: ss(&f.url), site: ss(host_of(&f.site)), ..Default::default() });
            ears(feed_unread, if f.site.is_empty() { "in this feed" } else { "in this feed" });
        }
        _ => {
            n.set_nameplate(ss(nameplate()));
            ears(feed_unread, &format!("from {}", fmt::plural_of(feeds_n, "feed", "feeds")));
        }
    }
    with(|d| {
        d.order = order;
        d.part_starts = Vec::new();
    });
}

// ── reading ─────────────────────────────────────────────────────────────────

fn find(id: &str) -> Option<(store::Story, Option<store::Feed>)> {
    let st = store::lock();
    if let Some(s) = st.story(id) {
        let f = st.feed(&s.feed).cloned();
        return Some((s.clone(), f));
    }
    drop(st);
    with(|d| d.loose.clone().filter(|s| s.id == id)).map(|s| (s, None))
}

fn reading_story() -> Option<store::Story> {
    let id = with(|d| d.reading.clone());
    find(&id).map(|(s, _)| s)
}

/// Open a story in the reader, among the stories of the page it was opened from.
pub fn open(id: &str) {
    let in_reader = ui().global::<crate::Nav>().get_page() == "story";
    with(|d| {
        if !in_reader || !d.context.iter().any(|x| x == id) {
            d.context = if d.order.iter().any(|x| x == id) { d.order.clone() } else { vec![id.to_string()] };
        }
        d.cursor = id.to_string();
    });
    let route = format!("story:{id}");
    if in_reader {
        nav::replace(&route);
    } else {
        nav::go(&route);
    }
}

/// A saved article: in the reader, whether or not its feed still carries it.
pub fn open_saved(item: &Value) -> bool {
    use crate::api::Get;
    let id = item.s("id").to_string();
    if !id.starts_with("news:") {
        return false;
    }
    if store::lock().story(&id).is_none() {
        let link = item.s("url").to_string();
        if net::web_address(&link).is_none() {
            return false;
        }
        let extra = item.at("extra");
        let loose = store::Story {
            id: id.clone(),
            title: item.s("title").to_string(),
            link,
            comments: extra.s("comments").to_string(),
            at: item.i("published_at").unwrap_or(0),
            summary: item.s("summary").to_string(),
            image: item.s("thumbnail").to_string(),
            ..Default::default()
        };
        with(|d| {
            d.loose = Some(loose);
            d.context = vec![id.clone()];
        });
    } else {
        with(|d| d.context = vec![id.clone()]);
    }
    nav::go(&format!("story:{id}"));
    true
}

fn show_story(id: &str) {
    let Some((s, feed)) = find(id) else {
        toast::say("That story isn't here any more.");
        if !nav::back() {
            nav::go("news");
        }
        return;
    };
    let token = with(|d| {
        d.reading = id.to_string();
        d.cursor = id.to_string();
        d.token += 1;
        d.token
    });
    // reading it marks it read
    let marked = store::lock().set_read(id, true);
    if marked {
        store::save_kept();
        side();
    }
    let n = nw();
    // a story starts at its top, whatever moved the page a moment ago
    slint::Timer::single_shot(Duration::from_millis(40), || {
        if ui().global::<crate::Nav>().get_page() == "story" {
            nav::scroll_top();
        }
    });
    n.set_rail_open(false);
    n.set_reader_busy(true);
    n.set_reader_error(ss(""));
    n.set_reader_note(ss(""));
    n.set_blocks(ModelRc::default());
    n.set_reading(ss(""));
    fill_story(&s, feed.as_ref());
    fill_rail();
    let lead = s.image.clone();
    set_lead_picture(&lead);

    let whole = prefs().whole;
    let story = s.clone();
    pool::bg(
        move || article::read(&story, whole),
        move |res: Result<Article, String>| {
            if with(|d| d.token) != token {
                return;
            }
            let n = nw();
            n.set_reader_busy(false);
            match res {
                Ok(a) => show_article(&s, a),
                Err(e) => n.set_reader_error(ss(e)),
            }
        },
    );
    // the next one, read ahead so it opens at once
    if whole != Whole::Never {
        if let Some(next) = next_of(id, false).and_then(|nid| find(&nid)).map(|(s, _)| s) {
            pool::spawn(move || {
                if article::cached(&next.id).is_none() {
                    let _ = article::read(&next, whole);
                }
            });
        }
    }
}

fn fill_story(s: &store::Story, feed: Option<&store::Feed>) {
    let n = nw();
    let read = store::lock().is_read(&s.id);
    let mut r = row(s, feed, read, 0, true);
    if let Some(f) = feed {
        r.source = ss(f.shown());
        r.seal = ss(seal_of(&f.shown()));
    }
    if feed.is_none() {
        r.source = ss(host_of(&s.link));
        r.seal = ss(seal_of(&host_of(&s.link)));
        r.tint = tint_of(&host_of(&s.link));
    }
    n.set_story(r);
    n.set_comments(ss(&s.comments));
    let mut by = Vec::new();
    if !s.author.is_empty() {
        by.push(format!("By {}", s.author));
    }
    let host = host_of(&s.link);
    if !host.is_empty() {
        by.push(host);
    }
    n.set_byline(ss(by.join(" · ")));
}

fn set_lead_picture(url: &str) {
    let n = nw();
    n.set_has_picture(!url.is_empty());
    n.set_picture(Image::default());
    if url.is_empty() {
        LEAD.with(|l| l.borrow_mut().clear());
        return;
    }
    // first: a picture already here is handed over at once
    LEAD.with(|l| *l.borrow_mut() = url.to_string());
    let want = url.to_string();
    let gone = url.to_string();
    images::when_or(
        url,
        Size::Large,
        move |img| {
            if reading_lead() == want {
                nw().set_picture(img);
            }
        },
        move || {
            if reading_lead() == gone {
                nw().set_has_picture(false);
            }
        },
    );
}

thread_local! {
    static LEAD: RefCell<String> = const { RefCell::new(String::new()) };
}

fn reading_lead() -> String {
    LEAD.with(|l| l.borrow().clone())
}

fn show_article(s: &store::Story, a: Article) {
    let n = nw();
    let mut lead = if s.image.is_empty() { a.image.clone() } else { s.image.clone() };
    let mut blocks = a.blocks.clone();
    // the lead picture is shown once: not again in the text
    if !lead.is_empty() {
        let same = |u: &str| u == lead || u.split('?').next() == lead.split('?').next();
        blocks.retain(|b| !matches!(b, Block::Picture { url, .. } if same(url)));
    }
    // an article that opens on a picture of its own has no need of another
    if blocks.iter().take(2).any(|b| matches!(b, Block::Picture { .. })) {
        lead.clear();
    }
    if lead != reading_lead() {
        set_lead_picture(&lead);
    }
    if !a.byline.is_empty() {
        let host = host_of(&s.link);
        let site = if a.site.is_empty() { host } else { a.site.clone() };
        let by = if a.byline.to_lowercase().starts_with("by ") { a.byline.clone() } else { format!("By {}", a.byline) };
        n.set_byline(ss(if site.is_empty() { by } else { format!("{by} · {site}") }));
    }
    if a.words > 0 {
        n.set_reading(ss(format!("{} min read", article::minutes(a.words))));
    }
    if a.from == "feed" && !a.excerpt.is_empty() {
        n.set_reader_note(ss(format!("The page couldn't be read ({}). This is what the feed carries.", a.excerpt.trim_end_matches('.'))));
    } else if a.from == "feed" && prefs().whole == Whole::Short && a.words > 0 && a.words < article::SHORT && !s.link.is_empty() {
        n.set_reader_note(ss("This is what the feed carries. The whole article is where it was published."));
    }
    if blocks.is_empty() {
        n.set_reader_error(ss(if s.link.is_empty() { "This story has no text." } else { "There's no text here to show. It may be a picture, a video, or a page that only works in a browser." }));
    }
    let rows: Vec<NewsBlock> = blocks.iter().map(block_row).collect();
    let model = Rc::new(VecModel::from(rows));
    images::watch_model(&model, set_block_pic);
    // a picture that can't be had leaves no empty frame behind
    for b in &blocks {
        let url = match b {
            Block::Picture { url, .. } => url.clone(),
            Block::Video { id } => format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
            _ => continue,
        };
        let weak = Rc::downgrade(&model);
        let gone = url.clone();
        images::when_or(&url, Size::Large, |_| {}, move || {
            let Some(m) = weak.upgrade() else { return };
            for i in 0..m.row_count() {
                if let Some(mut r) = m.row_data(i) {
                    if r.picture_url == gone.as_str() && r.kind == "picture" {
                        r.kind = ss("none");
                        m.set_row_data(i, r);
                    }
                }
            }
        });
    }
    n.set_blocks(ModelRc::from(model));
}

pub(crate) fn block_row(b: &Block) -> NewsBlock {
    let styled = |md: &str, plain: &str| slint::StyledText::from_markdown(md).unwrap_or_else(|_| slint::StyledText::from_plain_text(plain));
    match b {
        Block::Text { md, plain } => NewsBlock { kind: ss("text"), text: styled(md, plain), ..Default::default() },
        Block::Quote { md, plain } => NewsBlock { kind: ss("quote"), text: styled(md, plain), ..Default::default() },
        Block::Head { level, text } => NewsBlock { kind: ss("head"), plain: ss(text), level: *level as i32, ..Default::default() },
        Block::Code { text } => NewsBlock { kind: ss("code"), plain: ss(text), ..Default::default() },
        Block::Picture { url, caption } => NewsBlock { kind: ss("picture"), plain: ss(caption), picture: images::get(url, Size::Large), picture_url: ss(url), ..Default::default() },
        Block::Video { id } => {
            let url = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
            NewsBlock { kind: ss("video"), video: ss(id), picture: images::get(&url, Size::Large), picture_url: ss(url), ..Default::default() }
        }
        Block::Rule => NewsBlock { kind: ss("rule"), ..Default::default() },
    }
}

/// Read marks and saves changed while reading: the story and the rail again.
fn restyle_reader() {
    let Some((s, f)) = find(&with(|d| d.reading.clone())) else { return };
    let n = nw();
    let mut cur = n.get_story();
    cur.read = store::lock().is_read(&s.id);
    cur.saved = crate::store::is_saved(&s.id);
    n.set_story(cur);
    let _ = f;
    fill_rail();
}

fn fill_rail() {
    let (ctx, id) = with(|d| (d.context.clone(), d.reading.clone()));
    let at = ctx.iter().position(|x| *x == id).unwrap_or(0);
    let from = at.saturating_sub(RAIL / 2).min(ctx.len().saturating_sub(RAIL));
    let st = store::lock();
    let rows: Vec<NewsStory> = ctx[from..ctx.len().min(from + RAIL)]
        .iter()
        .filter_map(|x| {
            st.story(x).map(|s| {
                let f = st.feed(&s.feed);
                let mut r = row(s, f, st.is_read(&s.id), 0, false);
                if let Some(f) = f {
                    r.source = ss(f.shown());
                    r.seal = ss(seal_of(&f.shown()));
                }
                r
            })
        })
        .collect();
    drop(st);
    let n = nw();
    let shown_at = rows.iter().position(|r| r.id == id.as_str()).map(|i| i as i32).unwrap_or(-1);
    n.set_rail(ModelRc::from(Rc::new(VecModel::from(rows))));
    n.set_rail_at(shown_at);
    n.set_place(ss(if ctx.len() > 1 { format!("{} of {}", at + 1, ctx.len()) } else { String::new() }));
    let next = next_of(&id, false).and_then(|nid| find(&nid)).map(|(s, _)| s.title).unwrap_or_default();
    n.set_next_title(ss(next));
}

/// The story after this one in the reader: the next unread if `unread`, else
/// simply the next.
fn next_of(id: &str, unread: bool) -> Option<String> {
    let ctx = with(|d| d.context.clone());
    let at = ctx.iter().position(|x| x == id)?;
    let st = store::lock();
    if unread {
        ctx.iter().skip(at + 1).chain(ctx.iter().take(at)).find(|x| !st.is_read(x)).cloned()
    } else {
        ctx.get(at + 1).cloned()
    }
}

fn step(by: i32) {
    let (ctx, id) = with(|d| (d.context.clone(), d.reading.clone()));
    let Some(at) = ctx.iter().position(|x| *x == id) else { return };
    let to = at as i32 + by;
    if to < 0 || to as usize >= ctx.len() {
        toast::say(if by > 0 { "That was the last one." } else { "That was the first one." });
        return;
    }
    open(&ctx[to as usize]);
}

/// Space at the end of a story: the next one you haven't read.
fn next_unread() {
    let id = with(|d| d.reading.clone());
    if let Some(n) = next_of(&id, true) {
        open(&n);
        return;
    }
    let other = {
        let st = store::lock();
        let mut v: Vec<&store::Story> = st.stories.iter().filter(|s| !st.is_read(&s.id) && s.id != id).collect();
        v.sort_by_key(|s| -s.at);
        v.first().map(|s| s.id.clone())
    };
    match other {
        Some(n) => {
            with(|d| d.context.push(n.clone()));
            open(&n);
        }
        None => toast::say("That's everything new."),
    }
}

fn follow_link(l: &str) {
    if let Some(v) = blocks::youtube_id(l) {
        crate::player::open_video(&v, None);
        return;
    }
    actions::open_web(l);
}

// ── things you do to stories ────────────────────────────────────────────────

fn toggle_read(id: &str) {
    if id.is_empty() {
        return;
    }
    {
        let mut st = store::lock();
        let now_read = !st.is_read(id);
        st.set_read(id, now_read);
    }
    store::save_kept();
    changed(false);
}

fn item_of(id: &str) -> Option<Value> {
    let (s, f) = find(id)?;
    let source = f.as_ref().map(store::Feed::shown).unwrap_or_else(|| host_of(&s.link));
    Some(json!({
        "id": s.id,
        "platform": "news",
        "title": s.title,
        "url": s.link,
        "thumbnail": if s.image.is_empty() { Value::Null } else { json!(s.image) },
        "source": source,
        "published_at": s.at,
        "summary": s.summary,
        "extra": {
            "kind": "article",
            "site": host_of(&s.link),
            "comments": s.comments,
            "feed": f.map(|f| f.url).unwrap_or_default(),
            "excerpt": s.summary,
        },
    }))
}

fn toggle_save(id: &str) {
    let Some(item) = item_of(id) else { return };
    if item.get("url").and_then(Value::as_str).is_none_or(str::is_empty) {
        toast::say("This story has no address to keep.");
        return;
    }
    crate::store::remember(&item);
    actions::toggle_save(id);
}

/// Saved changed somewhere (here or in another room).
pub fn saved_changed(id: &str) {
    if id.starts_with("news:") {
        changed(false);
    }
}

fn mark_all_read() {
    let (view, feed) = with(|d| (d.view.clone(), d.feed.clone()));
    let ids: Vec<String> = {
        let st = store::lock();
        st.stories.iter().filter(|s| view != "feed" || s.feed == feed).filter(|s| !st.is_read(&s.id)).map(|s| s.id.clone()).collect()
    };
    if ids.is_empty() {
        return;
    }
    {
        let mut st = store::lock();
        for id in &ids {
            st.set_read(id, true);
        }
    }
    store::save_kept();
    changed(false);
    let back = ids.clone();
    toast::offer(&format!("{} marked read", fmt::plural_of(ids.len(), "story", "stories")), "Undo", move || {
        {
            let mut st = store::lock();
            for id in &back {
                st.set_read(id, false);
            }
        }
        store::save_kept();
        changed(false);
    });
}

fn toggle_unread_only() {
    with(|d| {
        d.unread_only = !d.unread_only;
        d.cursor.clear();
    });
    build();
}

// ── looking at the feeds ────────────────────────────────────────────────────

enum Looked {
    Fresh(feeds::Parsed, String, String),
    Same,
    Failed(String),
}

fn look_at(url: &str, etag: &str, modified: &str) -> Looked {
    match net::feed(url, etag, modified) {
        Ok(got) if got.status == 304 => Looked::Same,
        Ok(got) => match feeds::read(&got) {
            Ok(feeds::Read::Feed(p)) => Looked::Fresh(p, got.etag, got.modified),
            Ok(feeds::Read::Page(_)) => Looked::Failed("The address shows a web page now, not a feed.".into()),
            Err(e) => Looked::Failed(e),
        },
        Err(e) => Looked::Failed(e),
    }
}

/// Look at the feeds that are due (all of them, `force`), off the interface
/// thread, then read ahead. The page is drawn again when it's done.
pub fn look(force: bool) {
    let p = prefs();
    let now = fmt::now();
    let due: Vec<(String, String, String, String)> = {
        let st = store::lock();
        st.feeds
            .iter()
            .filter(|f| {
                if force {
                    // a feed asked a moment ago isn't asked again
                    return now - f.checked > 45;
                }
                match every_secs(&p) {
                    Some(s) => now - f.checked >= s || f.fetched == 0 && now - f.checked > 120,
                    None => f.fetched == 0 && f.checked == 0,
                }
            })
            .map(|f| (f.id.clone(), f.url.clone(), f.etag.clone(), f.modified.clone()))
            .collect()
    };
    if due.is_empty() {
        if force {
            side();
        }
        return;
    }
    if LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let n = nw();
    n.set_busy(true);
    n.set_busy_note(ss(if due.len() == 1 { "Reading a feed…".to_string() } else { format!("Reading {} feeds…", due.len()) }));
    let keep = p.keep;
    let ahead = p.ahead;
    std::thread::Builder::new()
        .name("tubcal-news".into())
        .spawn(move || {
            let results: Vec<(String, Looked)> = std::thread::scope(|sc| {
                let mut out = Vec::new();
                for chunk in due.chunks(4) {
                    let handles: Vec<_> = chunk.iter().map(|(id, url, etag, modified)| sc.spawn(move || (id.clone(), look_at(url, etag, modified)))).collect();
                    out.extend(handles.into_iter().filter_map(|h| h.join().ok()));
                }
                out
            });
            let mut fresh = 0;
            {
                let mut st = store::lock();
                let now = fmt::now();
                for (id, res) in results {
                    let Some(i) = st.feeds.iter().position(|f| f.id == id) else { continue };
                    st.feeds[i].checked = now;
                    match res {
                        Looked::Fresh(p, etag, modified) => {
                            st.feeds[i].fetched = now;
                            st.feeds[i].error.clear();
                            st.feeds[i].etag = etag;
                            st.feeds[i].modified = modified;
                            fresh += st.take(&id, &p.title, &p.site, p.stories, keep);
                        }
                        Looked::Same => {
                            st.feeds[i].fetched = now;
                            st.feeds[i].error.clear();
                        }
                        Looked::Failed(e) => st.feeds[i].error = e,
                    }
                }
            }
            store::save_kept();
            store::save_stories();
            let _ = slint::invoke_from_event_loop(move || {
                let n = nw();
                n.set_busy_note(ss("Reading ahead…"));
                // new stories: the paper is laid out again, unless you're reading
                changed(fresh > 0);
            });
            if ahead {
                read_ahead();
            }
            LOOKING.store(false, Ordering::SeqCst);
            let _ = slint::invoke_from_event_loop(move || {
                nw().set_busy(false);
                changed(false);
            });
        })
        .ok();
}

/// A picture the feed says is too small to be shown large.
fn small(s: &store::Story) -> bool {
    (1..600).contains(&s.image_w)
}

/// For stories whose feed gives only a headline, or only a small picture:
/// their pages, for a picture and the first lines (and so they open at once).
fn read_ahead() {
    let todo: Vec<store::Story> = {
        let st = store::lock();
        let mut v: Vec<&store::Story> = st
            .stories
            .iter()
            .filter(|s| s.current && s.ahead == store::AHEAD_NOT && !s.link.is_empty() && !st.is_read(&s.id))
            .filter(|s| (s.image.is_empty() || small(s)) && feeds::html_words(&s.html).split_whitespace().count() < article::SHORT)
            .collect();
        v.sort_by_key(|s| (s.rank, -s.at));
        v.into_iter().take(AHEAD_MAX).cloned().collect()
    };
    if todo.is_empty() {
        return;
    }
    let found: Vec<(String, Result<(String, String), String>)> = std::thread::scope(|sc| {
        let mut out = Vec::new();
        for chunk in todo.chunks(4) {
            let hs: Vec<_> = chunk.iter().map(|s| sc.spawn(move || (s.id.clone(), article::ahead(s)))).collect();
            out.extend(hs.into_iter().filter_map(|h| h.join().ok()));
        }
        out
    });
    {
        let mut st = store::lock();
        for (id, res) in found {
            let Some(s) = st.stories.iter_mut().find(|s| s.id == id) else { continue };
            match res {
                Ok((image, lines)) => {
                    s.ahead = store::AHEAD_DONE;
                    if (s.image.is_empty() || small(s)) && !image.is_empty() {
                        s.image = image;
                        s.image_w = 0;
                    }
                    if s.summary.is_empty() {
                        s.summary = lines;
                    }
                }
                Err(_) => s.ahead = store::AHEAD_FAILED,
            }
        }
    }
    store::save_stories();
}

// ── Settings → News ─────────────────────────────────────────────────────────

/// Feeds to start with: (address, name, what it is).
const IDEAS: [(&str, &str, &str); 10] = [
    ("https://news.ycombinator.com/rss", "Hacker News", "What people who make software are reading and talking about."),
    ("https://feeds.bbci.co.uk/news/world/rss.xml", "BBC News, World", "The world's news from the BBC."),
    ("https://www.theguardian.com/world/rss", "The Guardian, World", "World news from the Guardian."),
    ("https://www.japantimes.co.jp/feed/", "The Japan Times", "News from Japan, in English."),
    ("https://feeds.arstechnica.com/arstechnica/index", "Ars Technica", "Technology and science news."),
    ("https://www.quantamagazine.org/feed/", "Quanta Magazine", "Mathematics, physics, biology and computer science."),
    ("https://aeon.co/feed.rss", "Aeon", "Long essays on ideas, science and culture."),
    ("https://solar.lowtechmagazine.com/posts/index.xml", "Low-tech Magazine", "Old and simple technologies, from a solar-powered website."),
    ("https://www.atlasobscura.com/feeds/latest", "Atlas Obscura", "Curious places and stories from around the world."),
    ("https://www.nasa.gov/feed/", "NASA", "News from NASA."),
];

/// Settings → News is on screen.
pub fn settings_shown() {
    side();
    show_prefs();
}

/// Settings → News, with the cursor in the address box.
pub fn ask_for_feed() {
    nav::go("settings:news");
    slint::Timer::single_shot(Duration::from_millis(80), || {
        let n = nw();
        n.set_focus_add(n.get_focus_add() + 1);
    });
}

enum Found {
    One(String, feeds::Parsed, String, String),
    Many(Vec<(String, String)>),
}

fn expand_home(p: &str) -> std::path::PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => local::home().join(rest),
        None => std::path::PathBuf::from(p),
    }
}

fn find_feed(input: &str) -> Result<Found, String> {
    // a file from another reader
    let path = expand_home(input);
    if (input.starts_with('/') || input.starts_with("~/") || input.contains('\\')) && path.is_file() {
        let text = std::fs::read(&path).map_err(|_| "That file can't be read.".to_string())?;
        let list = feeds::opml(&String::from_utf8_lossy(&text));
        return if list.is_empty() { Err("There are no feeds in that file.".into()) } else { Ok(Found::Many(list)) };
    }
    let url = if input.contains("://") { input.to_string() } else { format!("https://{input}") };
    net::web_address(&url).ok_or("That isn't a web address.")?;
    let got = net::feed(&url, "", "")?;
    let head = String::from_utf8_lossy(&got.body[..got.body.len().min(2048)]).to_ascii_lowercase();
    if head.contains("<opml") {
        let list = feeds::opml(&String::from_utf8_lossy(&got.body));
        return if list.is_empty() { Err("There are no feeds in that file.".into()) } else { Ok(Found::Many(list)) };
    }
    match feeds::read(&got)? {
        feeds::Read::Feed(p) => Ok(Found::One(got.url.clone(), p, got.etag, got.modified)),
        feeds::Read::Page(named) => {
            let tries: Vec<String> = named.into_iter().map(|(u, _)| u).take(3).chain(feeds::usual_places(&got.url)).collect();
            for u in tries {
                if let Ok(g) = net::feed(&u, "", "") {
                    if let Ok(feeds::Read::Feed(p)) = feeds::read(&g) {
                        return Ok(Found::One(g.url.clone(), p, g.etag, g.modified));
                    }
                }
            }
            Err("That page doesn't name a feed, and none was found in the usual places. Look for an RSS or Atom link on the site.".into())
        }
    }
}

fn add(input: String) {
    let input: String = input.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
    let n = nw();
    if input.is_empty() {
        n.set_add_state(ss("failed"));
        n.set_add_note(ss("Type the address of a feed, or of a site."));
        return;
    }
    if n.get_add_state() == "adding" {
        return;
    }
    n.set_add_state(ss("adding"));
    let looking = if input.starts_with('/') || input.starts_with("~/") || input.contains('\\') {
        format!("Reading {}…", expand_home(&input).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
    } else if !host_of(&input).is_empty() {
        format!("Looking at {}…", host_of(&input))
    } else {
        format!("Looking at {}…", input.split('/').next().unwrap_or(&input))
    };
    n.set_add_note(ss(looking));
    let keep = prefs().keep;
    pool::bg(
        move || find_feed(&input),
        move |res| {
            let n = nw();
            match res {
                Ok(Found::One(url, p, etag, modified)) => {
                    if store::lock().has_url(&url) {
                        n.set_add_state(ss("failed"));
                        n.set_add_note(ss("That feed is in your list already."));
                        return;
                    }
                    let count = p.stories.len();
                    let title = if p.title.is_empty() { host_of(&url) } else { p.title.clone() };
                    {
                        let mut st = store::lock();
                        let id = st.add_feed(&url, &title, &p.site);
                        let now = fmt::now();
                        if let Some(f) = st.feeds.iter_mut().find(|f| f.id == id) {
                            f.checked = now;
                            f.fetched = now;
                            f.etag = etag;
                            f.modified = modified;
                        }
                        st.take(&id, &title, &p.site, p.stories, keep);
                    }
                    store::save_kept();
                    store::save_stories();
                    n.set_add_state(ss("done"));
                    n.set_add_note(ss(format!("Added {title}, with {}.", fmt::plural_of(count, "story", "stories"))));
                    n.set_add_text(ss(""));
                    changed(true);
                    // its pictures and first lines
                    look_ahead_soon();
                }
                Ok(Found::Many(list)) => {
                    let mut added = 0;
                    {
                        let mut st = store::lock();
                        for (u, name) in &list {
                            if !st.has_url(u) {
                                st.add_named(u, name);
                                added += 1;
                            }
                        }
                    }
                    store::save_kept();
                    n.set_add_state(ss("done"));
                    n.set_add_note(ss(match added {
                        0 => "Every feed in that file is in your list already.".to_string(),
                        k => format!("Added {} from the file. Tubcal is reading them now.", fmt::plural_of(k, "feed", "feeds")),
                    }));
                    n.set_add_text(ss(""));
                    changed(true);
                    look(false);
                }
                Err(e) => {
                    n.set_add_state(ss("failed"));
                    n.set_add_note(ss(e));
                }
            }
        },
    );
}

fn look_ahead_soon() {
    if !prefs().ahead || LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        read_ahead();
        LOOKING.store(false, Ordering::SeqCst);
        let _ = slint::invoke_from_event_loop(|| changed(false));
    });
}

fn remove(id: &str) {
    let n = nw();
    if n.get_removing() != id {
        n.set_removing(ss(id));
        let id = id.to_string();
        slint::Timer::single_shot(Duration::from_secs(4), move || {
            if nw().get_removing() == id.as_str() {
                nw().set_removing(ss(""));
            }
        });
        return;
    }
    n.set_removing(ss(""));
    let name = {
        let mut st = store::lock();
        let name = st.feed(id).map(store::Feed::shown).unwrap_or_default();
        st.remove_feed(id);
        name
    };
    store::save_kept();
    store::save_stories();
    toast::say(&format!("{name} is off your list"));
    changed(true);
}

fn export_opml() {
    let list: Vec<(String, String, String)> = store::lock().feeds.iter().map(|f| (f.url.clone(), f.shown(), f.site.clone())).collect();
    let text = feeds::to_opml(&list);
    let downloads = local::home().join("Downloads");
    let dir = if downloads.is_dir() { downloads } else { local::home() };
    let path = dir.join("tubcal-feeds.opml");
    let n = nw();
    match std::fs::write(&path, text) {
        Ok(()) => {
            let shown = path.to_string_lossy().replace(&*local::home().to_string_lossy(), "~");
            n.set_opml_note(ss(format!("Saved as {shown}.")));
        }
        Err(_) => n.set_opml_note(ss("The file couldn't be written.")),
    }
}

// ── the keys ────────────────────────────────────────────────────────────────

fn move_cursor(by: i32) {
    let (order, cursor) = with(|d| (d.order.clone(), d.cursor.clone()));
    if order.is_empty() {
        return;
    }
    let at = order.iter().position(|x| *x == cursor);
    let to = match at {
        None => 0,
        Some(i) => (i as i32 + by).clamp(0, order.len() as i32 - 1) as usize,
    };
    with(|d| d.cursor = order[to].clone());
    nw().set_cursor(ss(&order[to]));
}

fn jump_part(by: i32) {
    let (order, cursor, starts) = with(|d| (d.order.clone(), d.cursor.clone(), d.part_starts.clone()));
    if order.is_empty() {
        return;
    }
    let at = order.iter().position(|x| *x == cursor).unwrap_or(0);
    let starts: Vec<usize> = if starts.is_empty() {
        // a list: by day, as the headings cut it
        let st = store::lock();
        let mut v = vec![0];
        for i in 1..order.len() {
            let a = st.story(&order[i - 1]).map(|s| fmt::day_label(s.at));
            let b = st.story(&order[i]).map(|s| fmt::day_label(s.at));
            if a != b {
                v.push(i);
            }
        }
        v
    } else {
        starts
    };
    let part = starts.iter().rposition(|s| *s <= at).unwrap_or(0) as i32;
    let to = (part + by).clamp(0, starts.len() as i32 - 1) as usize;
    let i = starts[to].min(order.len() - 1);
    with(|d| d.cursor = order[i].clone());
    nw().set_cursor(ss(&order[i]));
}

fn cursor_story() -> Option<String> {
    let c = with(|d| d.cursor.clone());
    (!c.is_empty()).then_some(c)
}

/// The room's own keys. Answers whether it took the key.
pub fn key(text: &str) -> bool {
    let page = ui().global::<crate::Nav>().get_page();
    if page == "story" {
        return reader_key(text);
    }
    match text {
        "j" => move_cursor(1),
        "k" => move_cursor(-1),
        "J" => jump_part(1),
        "K" => jump_part(-1),
        "\n" | "\r" | "o" | "l" => match cursor_story() {
            Some(id) => open(&id),
            None => return false,
        },
        "m" => match cursor_story() {
            Some(id) => toggle_read(&id),
            None => return false,
        },
        "s" => match cursor_story() {
            Some(id) => toggle_save(&id),
            None => return false,
        },
        "A" => mark_all_read(),
        "u" if page != "news" => toggle_unread_only(),
        "r" => look(true),
        "1" => nav::go("news"),
        "2" => nav::go("news-latest"),
        "a" => ask_for_feed(),
        "/" => {}
        _ => return false,
    }
    true
}

fn reader_key(text: &str) -> bool {
    let n = nw();
    match text {
        "j" | "n" => step(1),
        "k" | "p" => step(-1),
        " " => {
            if n.get_at_end() {
                next_unread();
            } else {
                nav::scroll_by(page_height() * 0.85);
            }
        }
        "o" => {
            if let Some(s) = reading_story() {
                actions::open_web(&s.link);
            }
        }
        "c" => {
            if let Some(s) = reading_story().filter(|s| !s.comments.is_empty()) {
                actions::open_web(&s.comments);
            }
        }
        "s" => toggle_save(&with(|d| d.reading.clone())),
        "m" => toggle_read(&with(|d| d.reading.clone())),
        "y" => n.invoke_copy_link(),
        "l" => n.set_rail_open(!n.get_rail_open()),
        "+" | "=" => n.invoke_set_text_size((n.get_text_size() + 1).min(2)),
        "-" => n.invoke_set_text_size((n.get_text_size() - 1).max(0)),
        "q" | "h" => n.invoke_close_reader(),
        "r" => look(true),
        "/" => {}
        _ => return false,
    }
    true
}

fn page_height() -> f32 {
    ui().window().size().to_logical(ui().window().scale_factor()).height - 80.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_from_another_reader() {
        let dir = std::env::temp_dir().join(format!("tubcal-news-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("feeds.opml");
        std::fs::write(
            &f,
            r#"<?xml version="1.0"?><opml version="2.0"><body><outline text="News">
<outline type="rss" text="A" xmlUrl="https://a.example/rss"/><outline type="rss" title="B" xmlUrl="https://b.example/feed"/>
<outline text="not a feed"/></outline></body></opml>"#,
        )
        .unwrap();
        let Ok(Found::Many(list)) = find_feed(f.to_str().unwrap()) else { panic!("not read as a list") };
        assert_eq!(list, vec![("https://a.example/rss".to_string(), "A".to_string()), ("https://b.example/feed".to_string(), "B".to_string())]);
        assert!(matches!(find_feed("/no/such/file.opml"), Err(_)));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn seals_and_inks() {
        assert_eq!(seal_of("The Japan Times"), "J");
        assert_eq!(seal_of("  hacker news"), "H");
        assert_eq!(seal_of(""), "·");
        assert!((0..5).contains(&tint_of("abc")));
    }
}

#[cfg(test)]
mod live {
    // goes to the internet: cargo test --bin tubcal-desktop news::live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn hacker_news_for_real() {
        let got = super::net::feed("https://news.ycombinator.com/rss", "", "").unwrap();
        let super::feeds::Read::Feed(p) = super::feeds::read(&got).unwrap() else { panic!("not a feed") };
        println!("{} ({}) {} stories", p.title, p.site, p.stories.len());
        for f in p.stories.iter().take(6) {
            let s = super::store::Story { id: f.id.clone(), title: f.title.clone(), link: f.link.clone(), html: f.html.clone(), ..Default::default() };
            match super::article::read(&s, super::article::Whole::Short) {
                Ok(a) => println!("  {} | {} blocks, {} words, from {}", f.title, a.blocks.len(), a.words, a.from),
                Err(e) => println!("  {} | {e}", f.title),
            }
        }
    }
}

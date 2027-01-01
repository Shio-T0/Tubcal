//! Someone's AniList profile, yours from the face in the bar: everything
//! AniList lets anyone see about them, in parts. At a glance (who they are,
//! what they watch, what they did lately), their whole list, what they've been
//! doing, who they follow and who follows them, their favourites, their
//! numbers, what they've written in reviews and the forum, and for someone
//! else, how your list and theirs line up.
//!
//! The profile comes first; their list and their latest steps with it, since
//! the overview is made from them. The other parts are asked for when you open
//! them, once a visit. Answers about someone you've already left are dropped.

use super::browse::{face_of, faces, picture};
use super::social::{error_words, people_model, person_of, post_of, posts_model, topic_of, topics_model};
use super::bio::{self, Block};
use super::{Ctx, shape, show_of, shows, ss};
use crate::api::{Get, api, query, seg};
use crate::images::{self, Size};
use crate::{Apart, BioBlock, BioPart, Choice, Face, ListRow, Pick, Post, ProfileView, Remark, ReviewRow, Share, Show, Stat, WeekDay, fmt, nav, pool, toast, ui};
use chrono::{Datelike, Local, TimeZone};
use serde_json::{Value, json};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// Rows of a list drawn at once; "Show more" adds as many again.
const ROWS_AT_ONCE: usize = 80;

/// The shelves of a list, in the order a profile shows them.
const SHELVES: [&str; 6] = ["CURRENT", "REPEATING", "COMPLETED", "PAUSED", "DROPPED", "PLANNING"];

#[derive(Default)]
struct Pr {
    name: String,
    token: u64,
    data: Value,
    // the bio: its secrets asked for, and the titles its cards show
    secrets: bio::Shown,
    cards: HashMap<i64, Value>,
    cards_asked: bool,
    cards_done: bool,
    section: String,
    // their list, one row an entry, with the custom lists each is in
    rows: Vec<Value>,
    customs: Vec<String>,
    score_format: String,
    list_loaded: bool,
    list_loading: bool,
    shelf: String,
    sort: String,
    filter: String,
    genres: Vec<String>, // a title has to have every one
    shown: usize,
    // what they've been doing
    posts: Vec<Value>,
    posts_page: i64,
    posts_more: bool,
    posts_loading: bool,
    posts_asked: bool,
    kind: String,
    // who they follow, who follows them
    side: String,
    circle: Vec<Value>,
    circle_page: i64,
    circle_more: bool,
    circle_loading: bool,
    circle_asked: bool,
    // the rest, once each
    stats: Option<Value>,
    stats_asked: bool,
    writing: Option<Value>,
    writing_asked: bool,
    compare: Option<Value>,
    compare_asked: bool,
}

thread_local! {
    static S: RefCell<Pr> = RefCell::new(Pr::default());
}

fn with<R>(f: impl FnOnce(&mut Pr) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn pv() -> ProfileView<'static> {
    ui().global::<ProfileView>()
}

fn choice(key: &str, label: &str, note: String) -> Choice {
    Choice { key: key.into(), label: label.into(), note: note.into(), icon: Image::default() }
}

/// Still the person this answer was asked about?
fn current(token: u64) -> bool {
    with(|s| s.token == token)
}

/// Whose page it is, to share it.
pub fn thing() -> Option<super::cards::Thing> {
    with(|s| super::cards::Thing::user(&s.data))
}

pub fn init() {
    let p = pv();
    p.on_open_face(|kind, id| {
        let route = match kind.as_str() {
            "character" => format!("character:{id}"),
            "studio" => format!("studio:{id}"),
            "user" => return,
            _ => format!("person:{id}"),
        };
        nav::go(&route);
    });
    p.on_link(|l| {
        // a spoiler or a fold in the bio: that one ("spoilers:3"), or all of
        // them (a spoiler inside words)
        if let Some(n) = l.strip_prefix("spoilers:") {
            with(|s| match n.parse::<usize>() {
                Ok(n) => {
                    s.secrets.some.insert(n);
                }
                Err(_) => s.secrets.all = true,
            });
            build_bio();
        } else {
            super::social::link(&l);
        }
    });
    p.on_set_section(|k| set_section(&k));
    p.on_follow(|| {
        let id = with(|s| s.data.i("id").unwrap_or(0));
        follow(id);
    });
    p.on_set_list_shelf(|k| {
        with(|s| {
            s.shelf = k.to_string();
            s.shown = ROWS_AT_ONCE;
        });
        build_list();
    });
    p.on_set_list_sort(|k| {
        with(|s| s.sort = k.to_string());
        build_list();
    });
    p.on_set_list_filter(|f| {
        with(|s| {
            s.filter = f.to_string();
            s.shown = ROWS_AT_ONCE;
        });
        build_list();
    });
    p.on_pick_list_genre(|g| {
        with(|s| {
            if g.is_empty() {
                s.genres.clear();
            } else {
                shape::toggle_genre(&mut s.genres, &g);
            }
            s.shown = ROWS_AT_ONCE;
        });
        build_list();
    });
    p.on_clear_list_filters(|| {
        with(|s| {
            s.filter.clear();
            s.genres.clear();
            s.shown = ROWS_AT_ONCE;
        });
        pv().set_list_filter("".into());
        build_list();
    });
    p.on_more_rows(|| {
        with(|s| s.shown += ROWS_AT_ONCE);
        build_list();
    });
    p.on_set_kind(|k| {
        with(|s| {
            s.kind = k.to_string();
            s.posts.clear();
            s.posts_page = 0;
            s.posts_more = false;
        });
        pv().set_kind(k);
        load_posts();
    });
    p.on_more_posts(|| {
        if with(|s| s.posts_more && !s.posts_loading) {
            load_posts();
        }
    });
    p.on_open_post(|id| super::open_activity(id as i64));
    p.on_set_side(|k| {
        with(|s| {
            s.side = k.to_string();
            s.circle.clear();
            s.circle_page = 0;
            s.circle_more = false;
        });
        pv().set_side(k);
        load_circle();
    });
    p.on_more_circle(|| {
        if with(|s| s.circle_more && !s.circle_loading) {
            load_circle();
        }
    });
    p.on_follow_person(|id| follow(id as i64));
    p.on_open_person(|name| nav::go(&format!("user:{name}")));
    p.on_open_thread(|id| super::open_thread(id as i64));
}

pub fn open(name: &str, again: bool) {
    let name = if name.is_empty() { super::viewer().s("name").to_string() } else { name.to_string() };
    if name.is_empty() {
        pv().set_error("Link AniList in the settings to see your profile here.".into());
        return;
    }
    if with(|s| s.name == name) && !again {
        fill();
        build_list();
        fill_section();
        return;
    }
    let same = with(|s| s.name == name);
    let token = with(|s| {
        s.token += 1;
        if !same {
            *s = Pr { token: s.token, ..Pr::default() };
            s.name = name.clone();
            s.section = "overview".into();
        }
        s.data = Value::Null;
        s.list_loaded = false;
        s.posts.clear();
        s.posts_page = 0;
        s.posts_asked = false;
        s.circle.clear();
        s.circle_page = 0;
        s.circle_asked = false;
        s.stats = None;
        s.stats_asked = false;
        s.writing = None;
        s.writing_asked = false;
        s.compare = None;
        s.compare_asked = false;
        if s.side.is_empty() {
            s.side = "following".into();
        }
        if s.sort.is_empty() {
            s.sort = "recent".into();
        }
        s.shown = ROWS_AT_ONCE;
        s.token
    });
    if !same {
        clear(&name);
    }
    let p = pv();
    p.set_loading(true);
    p.set_error("".into());
    sections();
    pool::bg(
        move || api().get(&format!("/anime/user/{}", seg(&name))),
        move |res| {
            if !current(token) {
                return;
            }
            let p = pv();
            p.set_loading(false);
            match res {
                Ok(v) => {
                    with(|s| s.data = v);
                    fill();
                    sections();
                    // the parts that need their id
                    load_posts();
                    fill_section();
                }
                Err(e) => p.set_error(e.into()),
            }
        },
    );
    load_list(token);
}

/// Everything about the last person shown is put away before the next.
fn clear(name: &str) {
    let p = pv();
    p.set_name(name.into());
    p.set_user_id(0);
    p.set_section("overview".into());
    p.set_avatar(Image::default());
    p.set_banner(Image::default());
    p.set_tint(Color::from_argb_u8(0, 0, 0, 0));
    p.set_since("".into());
    p.set_once("".into());
    p.set_follows("".into());
    p.set_figures(ModelRc::default());
    p.set_spread("".into());
    p.set_genres(ModelRc::default());
    p.set_formats(ModelRc::default());
    p.set_shelves(ModelRc::default());
    p.set_favourites(ModelRc::default());
    p.set_characters(ModelRc::default());
    p.set_people(ModelRc::default());
    p.set_studios(ModelRc::default());
    p.set_months(ModelRc::default());
    p.set_years(ModelRc::default());
    p.set_watching(ModelRc::default());
    p.set_bio(ModelRc::default());
    p.set_about_empty(true);
    p.set_web("".into());
    p.set_can_follow(false);
    p.set_following(false);
    p.set_follows_you(false);
    p.set_lately(ModelRc::default());
    p.set_list_shelves(ModelRc::default());
    p.set_rows(ModelRc::default());
    p.set_rows_more(0);
    p.set_list_note("".into());
    p.set_list_error("".into());
    p.set_list_filter("".into());
    p.set_list_genres(ModelRc::default());
    p.set_list_genre_words("Genres".into());
    p.set_list_narrowed(false);
    p.set_list_elsewhere(ModelRc::default());
    p.set_posts(ModelRc::default());
    p.set_posts_more(false);
    p.set_posts_error("".into());
    p.set_kind("".into());
    p.set_side("following".into());
    p.set_circle(ModelRc::default());
    p.set_circle_more(false);
    p.set_circle_error("".into());
    p.set_following_count(0);
    p.set_followers_count(0);
    p.set_scores(ModelRc::default());
    p.set_numbers_error("".into());
    p.set_numbers_empty(false);
    p.set_reviews(ModelRc::default());
    p.set_threads(ModelRc::default());
    p.set_remarks(ModelRc::default());
    p.set_writing_error("".into());
    p.set_compare_error("".into());
    p.set_affinity("".into());
    p.set_compare_figures(ModelRc::default());
    p.set_both_loved(ModelRc::default());
    p.set_apart(ModelRc::default());
    p.set_their_picks(ModelRc::default());
    p.set_my_picks(ModelRc::default());
    p.set_kinds(ModelRc::new(VecModel::from(vec![
        choice("", "Everything", String::new()),
        choice("text", "Written", String::new()),
        choice("list", "Watching", String::new()),
    ])));
    p.set_list_sorts(ModelRc::new(VecModel::from(vec![
        choice("recent", "Last touched", String::new()),
        choice("score", if is_me() { "Your score" } else { "Their score" }, String::new()),
        choice("title", "A to Z", String::new()),
        choice("year", "Year", String::new()),
    ])));
}

fn is_me() -> bool {
    let name = with(|s| s.name.clone());
    !name.is_empty() && super::viewer().s("name").eq_ignore_ascii_case(&name)
}

/// The parts down the side, with what each holds where that's known.
fn sections() {
    let me = is_me();
    let (data, rows, writing) = with(|s| (s.data.clone(), s.rows.len(), s.writing.clone()));
    let favs = ["favourites", "favourite_characters", "favourite_staff", "favourite_studios"].iter().map(|k| data.list(k).len()).sum::<usize>();
    let fers = data.i("followers_count").unwrap_or(0);
    let fing = data.i("following_count").unwrap_or(0);
    let wrote = writing.map(|w| ["reviews", "threads", "comments"].iter().map(|k| w.at(k).i("total").unwrap_or(0)).sum::<i64>());
    let count = |n: i64| if n > 0 { fmt::grouped(n) } else { String::new() };
    let mut out = vec![
        choice("overview", "Overview", String::new()),
        choice("list", if me { "Your list" } else { "Their list" }, count(rows as i64)),
        choice("activity", "Activity", String::new()),
        choice("follows", "Follows", count(fers + fing)),
        choice("favourites", "Favourites", count(favs as i64)),
        choice("numbers", "Statistics", String::new()),
        choice("writing", "Reviews & forum", wrote.map(count).unwrap_or_default()),
    ];
    if !me && super::connected() {
        out.push(choice("you", "You and them", String::new()));
    }
    if me && super::connected() {
        out.extend([
            choice("edit-bio", "Your bio", String::new()),
            choice("edit-look", "Look and names", String::new()),
            choice("edit-lists", "Lists and scores", String::new()),
            choice("edit-notices", "Notifications and feed", String::new()),
            choice("edit-favourites", "Favourites' order", String::new()),
        ]);
    }
    pv().set_sections(ModelRc::new(VecModel::from(out)));
}

fn set_section(key: &str) {
    if key == "you" && is_me() || key.starts_with("edit-") && !is_me() {
        return;
    }
    with(|s| s.section = key.to_string());
    pv().set_section(key.into());
    nav::scroll_top();
    fill_section();
}

/// The part now open: ask for it if it hasn't been yet.
fn fill_section() {
    let section = with(|s| s.section.clone());
    pv().set_section(section.clone().into());
    match section.as_str() {
        "activity" => {
            if !with(|s| s.posts_asked) {
                load_posts();
            }
        }
        "follows" => {
            if !with(|s| s.circle_asked) {
                load_circle();
            }
        }
        "numbers" => {
            if !with(|s| s.stats_asked) {
                load_stats();
            }
        }
        "writing" => {
            if !with(|s| s.writing_asked) {
                load_writing();
            }
        }
        "you" => {
            if !with(|s| s.compare_asked) {
                load_compare();
            }
        }
        k if k.starts_with("edit-") => super::edit::open(k),
        _ => {}
    }
}

/// h and l: the part before, the part after.
pub fn key(text: &str) -> bool {
    use slint::platform::Key;
    let left: char = Key::LeftArrow.into();
    let right: char = Key::RightArrow.into();
    let by = match text {
        "h" => -1,
        "l" => 1,
        t if t.chars().eq(std::iter::once(left)) => -1,
        t if t.chars().eq(std::iter::once(right)) => 1,
        _ => return false,
    };
    let keys: Vec<String> = pv().get_sections().iter().map(|c| c.key.to_string()).collect();
    let here = with(|s| s.section.clone());
    let at = keys.iter().position(|k| *k == here).unwrap_or(0) as i32;
    let next = (at + by).clamp(0, keys.len() as i32 - 1) as usize;
    if let Some(k) = keys.get(next) {
        set_section(k);
    }
    true
}

/// AniList's profile colours, muted to sit with the rest of the room.
pub(crate) fn tint_of(name: &str) -> Color {
    let rgb = match name {
        "blue" => (0x5a, 0x7f, 0xa8),
        "purple" => (0x86, 0x6f, 0xa8),
        "pink" => (0xb0, 0x72, 0x8e),
        "orange" => (0xc0, 0x84, 0x58),
        "red" => (0xb0, 0x5c, 0x52),
        "green" => (0x6c, 0x8f, 0x62),
        "gray" => (0x8a, 0x86, 0x80),
        h if h.starts_with('#') && h.len() == 7 => {
            let n = u32::from_str_radix(&h[1..], 16).unwrap_or(0x8a8680);
            ((n >> 16) as u8, (n >> 8) as u8, n as u8)
        }
        _ => return Color::from_argb_u8(0, 0, 0, 0),
    };
    Color::from_rgb_u8(rgb.0, rgb.1, rgb.2)
}

pub fn status_word(s: &str) -> &'static str {
    match s {
        "CURRENT" => "Watching",
        "COMPLETED" => "Completed",
        "PLANNING" => "Planning",
        "PAUSED" => "Paused",
        "DROPPED" => "Dropped",
        "REPEATING" => "Rewatching",
        _ => "Other",
    }
}

fn status_tone(s: &str) -> i32 {
    match s {
        "CURRENT" => 0,
        "REPEATING" => 1,
        "COMPLETED" => 4,
        "PLANNING" => 5,
        "PAUSED" => 2,
        _ => 3,
    }
}

// ── the profile ─────────────────────────────────────────────────────────────

fn fill() {
    let v = with(|s| s.data.clone());
    if v.is_null() {
        return;
    }
    let p = pv();
    let name = v.s("name").to_string();
    let me = is_me();
    p.set_name(name.clone().into());
    p.set_user_id(v.i("id").unwrap_or(0) as i32);
    p.set_me(me);
    p.set_tint(tint_of(v.s("color")));
    p.set_web(v.s("site_url").into());
    p.set_can_follow(!me && super::connected());
    p.set_following(v.b("is_following"));
    p.set_follows_you(v.b("is_follower"));
    let want = name.clone();
    let avatar = picture(v.s("avatar"));
    images::when(&avatar, Size::Thumb, move |img| {
        if with(|s| s.name == want) {
            pv().set_avatar(img);
        }
    });
    let want = name.clone();
    images::when(v.s("banner"), Size::Large, move |img| {
        if with(|s| s.name == want) {
            pv().set_banner(img);
        }
    });
    let since = v.i("created_at").and_then(|t| Local.timestamp_opt(t, 0).single()).map(|d| format!("On AniList since {}", d.format("%B %Y"))).unwrap_or_default();
    p.set_since(since.into());
    let once: Vec<&str> = v.list("previous_names").iter().filter_map(Value::as_str).collect();
    p.set_once(if once.is_empty() { "".into() } else { format!("Once called {}", once.join(", ")).into() });
    build_bio();
    let (fers, fing) = (v.i("followers_count").unwrap_or(0), v.i("following_count").unwrap_or(0));
    p.set_followers_count(fers as i32);
    p.set_following_count(fing as i32);
    p.set_follows(
        format!(
            "{} · {}",
            match fers {
                0 => "No followers yet".to_string(),
                1 => "1 follower".to_string(),
                n => format!("{} followers", fmt::grouped(n)),
            },
            if fing == 0 { "follows no one".to_string() } else { format!("follows {}", fmt::grouped(fing)) }
        )
        .into(),
    );

    // the numbers
    let st = v.at("stats");
    let mut figures = Vec::new();
    let count = st.i("count").unwrap_or(0);
    let eps = st.i("episodes").unwrap_or(0);
    let mins = st.i("minutes").unwrap_or(0);
    let mean = st.f("mean_score").unwrap_or(0.0);
    figures.push(Stat { value: ss(fmt::grouped(count)), label: ss("titles") });
    figures.push(Stat { value: ss(fmt::grouped(eps)), label: ss("episodes") });
    figures.push(Stat { value: ss(format!("{:.0}", mins as f64 / 1440.0)), label: ss("days watched") });
    figures.push(Stat { value: ss(if mean > 0.0 { format!("{mean:.0}") } else { "—".into() }), label: ss("average score") });
    p.set_figures(ModelRc::new(VecModel::from(figures)));
    let dev = st.f("std_dev").unwrap_or(0.0);
    p.set_spread(ss(if mean > 0.0 && dev > 0.0 {
        let who = if me { "Your" } else { "Their" };
        format!("{who} scores sit about {dev:.0} points either side of {mean:.0}.")
    } else {
        String::new()
    }));

    let genres = st.list("genres");
    let top = genres.first().and_then(|g| g.i("count")).unwrap_or(1).max(1);
    p.set_genres(ModelRc::new(VecModel::from(
        genres
            .iter()
            .take(8)
            .map(|g| {
                let n = g.i("count").unwrap_or(0);
                Share { key: ss(g.s("genre")), label: ss(g.s("genre")), value: ss(n.to_string()), share: n as f32 / top as f32, tone: 0 }
            })
            .collect::<Vec<_>>(),
    )));
    let total = |rows: &[Value]| rows.iter().map(|r| r.i("count").unwrap_or(0)).sum::<i64>().max(1);
    let formats = st.list("formats");
    let ft = total(formats);
    let mut fs: Vec<&Value> = formats.iter().collect();
    fs.sort_by_key(|f| -f.i("count").unwrap_or(0));
    p.set_formats(ModelRc::new(VecModel::from(
        fs.iter()
            .enumerate()
            .map(|(i, f)| {
                let n = f.i("count").unwrap_or(0);
                Share { key: ss(f.s("format")), label: ss(shape::format_word(f.s("format"))), value: ss(n.to_string()), share: n as f32 / ft as f32, tone: i.min(3) as i32 }
            })
            .collect::<Vec<_>>(),
    )));
    let statuses = st.list("statuses");
    let stt = total(statuses);
    let mut ss_: Vec<&Value> = statuses.iter().collect();
    ss_.sort_by_key(|s| SHELVES.iter().position(|o| *o == s.s("status")).unwrap_or(9));
    p.set_shelves(ModelRc::new(VecModel::from(
        ss_.iter()
            .map(|s| {
                let n = s.i("count").unwrap_or(0);
                Share { key: ss(s.s("status")), label: ss(status_word(s.s("status"))), value: ss(n.to_string()), share: n as f32 / stt as f32, tone: status_tone(s.s("status")) }
            })
            .collect::<Vec<_>>(),
    )));

    // favourites
    let favs: Vec<Show> = v
        .list("favourites")
        .iter()
        .map(|m| {
            let full = super::media(m.i("id").unwrap_or(0));
            match full {
                Some(full) => show_of(&full, Ctx::Poster),
                None => {
                    let cover = m.s("cover").to_string();
                    Show { id: m.i("id").unwrap_or(0) as i32, title: m.s("title").into(), cover: images::get(&cover, Size::Thumb), cover_url: cover.into(), ..Default::default() }
                }
            }
        })
        .collect();
    p.set_favourites(shows(favs));
    p.set_characters(faces(v.list("favourite_characters").iter().map(|c| face_of(c, "character", String::new())).collect()));
    p.set_people(faces(v.list("favourite_staff").iter().map(|c| face_of(c, "staff", String::new())).collect()));
    p.set_studios(ModelRc::new(VecModel::from(
        v.list("favourite_studios")
            .iter()
            .map(|c| Face { id: c.i("id").unwrap_or(0) as i32, kind: ss("studio"), name: ss(c.s("name")), ..Default::default() })
            .collect::<Vec<Face>>(),
    )));
}

// ── what the edit parts changed ─────────────────────────────────────────────

/// The profile on screen, as the server sent it.
pub(super) fn data() -> Value {
    with(|s| s.data.clone())
}

/// Your bio went to AniList: the profile shows it now.
pub(super) fn about_saved(about: &str) {
    if !is_me() {
        return;
    }
    with(|s| s.data["about"] = json!(about));
    build_bio();
}

pub(super) fn colour_saved(color: &str) {
    if !is_me() {
        return;
    }
    with(|s| s.data["color"] = json!(color));
    pv().set_tint(tint_of(color));
    build_bio();
}

/// One kind of your favourites, in its new order (or with one gone).
pub(super) fn favourites_saved(key: &str, list: Vec<Value>) {
    if !is_me() {
        return;
    }
    with(|s| s.data[key] = json!(list));
    fill();
    sections();
}

// ── the bio ─────────────────────────────────────────────────────────────────

/// The bio as blocks. A title linked on its own is a card: from your list or
/// a page seen already, else all of them asked for in one go, once.
fn build_bio() {
    let (raw, shown, token, asked, color) = with(|s| (s.data.s("about").to_string(), s.secrets.clone(), s.token, s.cards_asked, s.data.s("color").to_string()));
    // words in an <a> that goes nowhere: in their colour, as AniList shows them
    let tint = tint_of(&color);
    let tint = if tint.alpha() == 0 { String::new() } else { format!("#{:02x}{:02x}{:02x}", tint.red(), tint.green(), tint.blue()) };
    let parts = bio::parts(&raw, &shown, &tint);
    let mut missing = Vec::new();
    for id in bio::card_ids(&parts) {
        if with(|s| s.cards.contains_key(&id)) {
            continue;
        }
        match super::media(id) {
            Some(m) => with(|s| {
                s.cards.insert(id, m);
            }),
            None => missing.push(id),
        }
    }
    let p = pv();
    p.set_about_empty(parts.is_empty());
    let model = with(|s| {
        let look = |id: i64| match (s.cards.get(&id), s.cards_done) {
            (Some(m), _) => CardIs::Here(m.clone()),
            (None, true) => CardIs::Gone,
            (None, false) => CardIs::Coming,
        };
        bio_model(&parts, &look)
    });
    p.set_bio(model);
    if missing.is_empty() || asked {
        return;
    }
    with(|s| s.cards_asked = true);
    let ids = missing.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    pool::bg(
        move || api().get(&format!("/anime/media_cards?ids={ids}")),
        move |res| {
            if !current(token) {
                return;
            }
            let rows = res.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
            with(|s| {
                s.cards_done = true;
                for m in &rows {
                    if let Some(id) = m.i("id") {
                        s.cards.insert(id, m.clone());
                    }
                }
            });
            for m in &rows {
                super::remember_known(m);
            }
            build_bio();
        },
    );
}

/// What's known of a title a bio shows as a card.
pub(super) enum CardIs {
    Here(Value),
    /// AniList had nothing to show for it
    Gone,
    Coming,
}

pub(super) fn bio_model(parts: &[bio::Part], look: &dyn Fn(i64) -> CardIs) -> ModelRc<BioPart> {
    let rows: Vec<BioPart> = parts
        .iter()
        .map(|part| {
            let blocks: Vec<BioBlock> = part.blocks.iter().map(|b| block_of(b, look)).collect();
            let m = Rc::new(VecModel::from(blocks));
            images::watch_model(&m, |b: &mut BioBlock, url, img| {
                if b.picture_url == url {
                    b.picture = img.clone();
                    true
                } else {
                    false
                }
            });
            let mut row = BioPart { quote: part.quote, blocks: ModelRc::from(m), ..Default::default() };
            if let Some(f) = &part.float {
                row.side = if f.right { "right" } else { "left" }.into();
                row.picture = images::get(&f.url, Size::Large);
                row.picture_url = f.url.as_str().into();
                row.width = f.width as f32;
            }
            row
        })
        .collect();
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |p: &mut BioPart, url, img| {
        if !p.picture_url.is_empty() && p.picture_url == url {
            p.picture = img.clone();
            true
        } else {
            false
        }
    });
    ModelRc::from(m)
}

fn block_of(b: &Block, look: &dyn Fn(i64) -> CardIs) -> BioBlock {
    let mut out = BioBlock::default();
    match b {
        Block::Text { md, center, marker } => {
            out.kind = "text".into();
            out.text = crate::rich::styled(md);
            out.center = *center;
            out.marker = marker.into();
        }
        Block::Head { md, level, center } => {
            out.kind = "head".into();
            // the small ones are body-sized, so bold tells them apart
            let md = if *level >= 4 && !md.starts_with("**") { format!("**{md}**") } else { md.clone() };
            out.text = crate::rich::styled(&md);
            out.level = i32::from(*level);
            out.center = *center;
        }
        Block::Code { text, center } => {
            out.kind = "code".into();
            out.plain = text.into();
            out.center = *center;
        }
        Block::Picture { url, width, share, center } => {
            out.kind = "picture".into();
            out.picture = images::get(url, Size::Large);
            out.picture_url = url.into();
            out.width = *width as f32;
            out.share = *share;
            out.center = *center;
        }
        Block::Card { id, marker } => {
            out.marker = marker.into();
            out.show_id = *id as i32;
            match look(*id) {
                CardIs::Here(m) => {
                    let cover = if m.s("cover").is_empty() { m.s("cover_xl") } else { m.s("cover") }.to_string();
                    out.kind = "card".into();
                    out.plain = m.s("title").into();
                    out.picture = images::get(&cover, Size::Thumb);
                    out.picture_url = cover.into();
                    let score = m.i("score").filter(|n| *n > 0).map(|n| format!("{n}%")).unwrap_or_default();
                    out.line = [shape::format_word(m.s("format")), shape::status_word(m.s("status")).to_string(), super::when_of(&m), score]
                        .into_iter()
                        .filter(|x| !x.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                        .into();
                }
                // AniList had nothing to show for it: a plain link
                CardIs::Gone => {
                    out.kind = "text".into();
                    out.text = crate::rich::styled(&format!("[A title on AniList](title:{id})"));
                }
                // on its way: the card's frame, empty
                CardIs::Coming => out.kind = "card".into(),
            }
        }
        Block::Video { id, center } => {
            let thumb = format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg");
            out.kind = "video".into();
            out.plain = id.into();
            out.picture = images::get(&thumb, Size::Thumb);
            out.picture_url = thumb.into();
            out.center = *center;
        }
        Block::Rule => out.kind = "rule".into(),
        Block::Secret { n, fold, center } => {
            out.kind = "secret".into();
            out.center = *center;
            out.show_id = *n as i32;
            out.marker = if *fold { "fold" } else { "" }.into();
        }
    }
    out
}

fn follow(user_id: i64) {
    if user_id <= 0 {
        return;
    }
    if !super::connected() {
        toast::say("Link AniList in the settings to follow people.");
        return;
    }
    let token = with(|s| s.token);
    let profile = with(|s| s.data.i("id") == Some(user_id));
    if profile {
        pv().set_follow_busy(true);
    }
    pool::bg(
        move || api().post("/anime/follow", &json!({ "user_id": user_id })),
        move |res| {
            pv().set_follow_busy(false);
            match res {
                Ok(v) => {
                    if !current(token) {
                        return;
                    }
                    let on = v.b("is_following");
                    if profile {
                        with(|s| {
                            s.data["is_following"] = json!(on);
                            let n = s.data.i("followers_count").unwrap_or(0) + if on { 1 } else { -1 };
                            s.data["followers_count"] = json!(n.max(0));
                        });
                        fill();
                        sections();
                    }
                    with(|s| {
                        for p in s.circle.iter_mut().filter(|p| p.i("id") == Some(user_id)) {
                            p["is_following"] = json!(on);
                        }
                    });
                    let rows = pv().get_circle();
                    for i in 0..rows.row_count() {
                        if let Some(mut p) = rows.row_data(i).filter(|p| p.id as i64 == user_id) {
                            p.following = on;
                            rows.set_row_data(i, p);
                        }
                    }
                }
                Err(e) => toast::bad(&error_words(&e)),
            }
        },
    );
}

// ── their list ──────────────────────────────────────────────────────────────

fn load_list(token: u64) {
    if is_me() && !super::entries().is_empty() {
        // yours is here already, as fresh as the room's own list
        let entries = super::entries();
        let mut customs: Vec<String> = Vec::new();
        for e in &entries {
            for c in e.list("custom_lists").iter().filter_map(Value::as_str) {
                if !customs.iter().any(|x| x == c) {
                    customs.push(c.to_string());
                }
            }
        }
        let format = super::score_fmt();
        let rows: Vec<Value> = entries
            .into_iter()
            .map(|mut e| {
                e["customs"] = e.get("custom_lists").filter(|c| c.is_array()).cloned().unwrap_or(json!([]));
                e["score_100"] = json!(hundred(e.f("score").unwrap_or(0.0), &format));
                e
            })
            .collect();
        with(|s| {
            s.rows = rows;
            s.customs = customs;
            s.score_format = format;
            s.list_loaded = true;
        });
        list_arrived();
        return;
    }
    let name = with(|s| s.name.clone());
    with(|s| s.list_loading = true);
    pv().set_list_loading(true);
    pv().set_list_error("".into());
    pool::bg(
        move || api().get(&format!("/anime/user/{}/list", seg(&name))),
        move |res| {
            if !current(token) {
                return;
            }
            with(|s| s.list_loading = false);
            pv().set_list_loading(false);
            match res {
                Ok(v) => {
                    let (rows, customs) = rows_of(v.list("lists"));
                    for r in &rows {
                        super::remember_known(r.at("media"));
                    }
                    with(|s| {
                        s.rows = rows;
                        s.customs = customs;
                        s.score_format = v.at("user").s("score_format").to_string();
                        s.list_loaded = true;
                    });
                    list_arrived();
                }
                Err(e) => {
                    let low = e.to_lowercase();
                    pv().set_list_error(if low.contains("private") || low.contains("not found") {
                        "Their list is private.".into()
                    } else {
                        error_words(&e).into()
                    });
                }
            }
        },
    );
}

/// A score in any of AniList's formats, out of 100.
fn hundred(score: f64, format: &str) -> f64 {
    match format {
        "POINT_100" => score,
        "POINT_5" => score * 20.0,
        "POINT_3" => (score * 100.0 / 3.0).round(),
        _ => score * 10.0,
    }
}

/// One row an entry: the shelves hold each title once, and the custom lists
/// name some of them again.
fn rows_of(lists: &[Value]) -> (Vec<Value>, Vec<String>) {
    let mut rows: Vec<Value> = Vec::new();
    let mut at: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    let mut customs: Vec<String> = Vec::new();
    for l in lists.iter().filter(|l| !l.b("custom")) {
        for e in l.list("entries") {
            let Some(id) = e.at("media").i("id") else { continue };
            if at.contains_key(&id) {
                continue;
            }
            let mut e = e.clone();
            e["customs"] = json!([]);
            at.insert(id, rows.len());
            rows.push(e);
        }
    }
    for l in lists.iter().filter(|l| l.b("custom")) {
        let name = l.s("name").to_string();
        if name.is_empty() {
            continue;
        }
        customs.push(name.clone());
        for e in l.list("entries") {
            let Some(id) = e.at("media").i("id") else { continue };
            let i = match at.get(&id) {
                Some(i) => *i,
                None => {
                    let mut e = e.clone();
                    e["customs"] = json!([]);
                    at.insert(id, rows.len());
                    rows.push(e);
                    rows.len() - 1
                }
            };
            if let Some(a) = rows[i]["customs"].as_array_mut() {
                a.push(json!(name));
            }
        }
    }
    (rows, customs)
}

fn list_arrived() {
    with(|s| {
        if s.shelf.is_empty() || !shelf_has(s, &s.shelf.clone()) {
            s.shelf = ["CURRENT", "COMPLETED", "PLANNING"]
                .iter()
                .find(|k| s.rows.iter().any(|r| r.s("status") == **k))
                .map(|k| k.to_string())
                .unwrap_or_else(|| "all".into());
        }
    });
    sections();
    build_list();
    fill_from_list();
}

fn shelf_has(s: &Pr, shelf: &str) -> bool {
    s.rows.iter().any(|r| in_shelf(r, shelf))
}

fn in_shelf(r: &Value, shelf: &str) -> bool {
    match shelf.strip_prefix("custom:") {
        Some(name) => r.list("customs").iter().any(|c| c.as_str() == Some(name)),
        None => shelf == "all" || r.s("status") == shelf,
    }
}

fn days_since(d: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()
}

fn build_list() {
    let (rows, customs, shelf, sort, filter, picked, shown, fmt_, loaded) = with(|s| {
        (s.rows.clone(), s.customs.clone(), s.shelf.clone(), s.sort.clone(), s.filter.clone(), s.genres.clone(), s.shown, s.score_format.clone(), s.list_loaded)
    });
    let p = pv();
    if !loaded {
        return;
    }
    let me = is_me();
    // the shelves, with how many each holds
    let mut shelves = vec![choice("all", "Everything", fmt::grouped(rows.len() as i64))];
    for st in SHELVES {
        let n = rows.iter().filter(|r| r.s("status") == st).count();
        if n > 0 {
            shelves.push(choice(st, status_word(st), fmt::grouped(n as i64)));
        }
    }
    for c in &customs {
        let n = rows.iter().filter(|r| in_shelf(r, &format!("custom:{c}"))).count();
        shelves.push(choice(&format!("custom:{c}"), c, fmt::grouped(n as i64)));
    }
    p.set_list_shelves(ModelRc::new(VecModel::from(shelves)));
    p.set_list_shelf(shelf.clone().into());
    p.set_list_sort(sort.clone().into());

    let on_shelf: Vec<&Value> = rows.iter().filter(|r| in_shelf(r, &shelf)).collect();
    // the genres the shelf's titles have, and how many each would leave
    let titles: Vec<&Value> = on_shelf.iter().map(|r| r.at("media")).collect();
    let genres: Vec<Pick> = shape::genre_counts(&titles, &filter, &picked)
        .into_iter()
        .map(|(g, n, on)| Pick { key: ss(&g), label: ss(&g), note: ss(n.to_string()), on, ..Default::default() })
        .collect();
    p.set_list_genres(ModelRc::new(VecModel::from(genres)));
    p.set_list_genre_words(ss(shape::genre_words(&picked)));
    let mut pick: Vec<&Value> = on_shelf.iter().copied().filter(|r| shape::passes(r.at("media"), &filter, &picked)).collect();
    // narrowed: how many are left here, and which shelves have others
    let narrowed = !filter.trim().is_empty() || !picked.is_empty();
    p.set_list_narrowed(narrowed);
    let shelf_words = match shelf.strip_prefix("custom:") {
        Some(name) => format!(" on {name}"),
        None if shelf == "all" => if is_me() { " on your list".to_string() } else { " on their list".to_string() },
        None => format!(" on {}", status_word(&shelf)),
    };
    p.set_list_count(ss(format!("{} of {}{shelf_words}", pick.len(), on_shelf.len())));
    let elsewhere: Vec<Choice> = if narrowed && shelf != "all" {
        SHELVES
            .iter()
            .filter(|st| **st != shelf)
            .filter_map(|st| {
                let n = rows.iter().filter(|r| r.s("status") == *st && shape::passes(r.at("media"), &filter, &picked)).count();
                (n > 0).then(|| choice(st, status_word(st), n.to_string()))
            })
            .collect()
    } else {
        Vec::new()
    };
    p.set_list_elsewhere(ModelRc::new(VecModel::from(elsewhere)));
    match sort.as_str() {
        "score" => pick.sort_by(|a, b| b.f("score_100").unwrap_or(0.0).total_cmp(&a.f("score_100").unwrap_or(0.0)).then(b.i("updated_at").cmp(&a.i("updated_at")))),
        "title" => pick.sort_by_key(|r| r.at("media").s("title").to_lowercase()),
        "year" => pick.sort_by_key(|r| -r.at("media").i("year").or(r.at("media").i("start_year")).unwrap_or(0)),
        _ => pick.sort_by_key(|r| -r.i("updated_at").unwrap_or(0)),
    }
    // what the shelf adds up to
    let eps: i64 = pick.iter().map(|r| r.i("progress").unwrap_or(0)).sum();
    let scored: Vec<f64> = pick.iter().filter_map(|r| r.f("score_100")).filter(|s| *s > 0.0).collect();
    let mut note = vec![fmt::plural_of(pick.len(), "title", "titles")];
    if eps > 0 {
        note.push(format!("{} episodes seen", fmt::grouped(eps)));
    }
    if !scored.is_empty() {
        note.push(format!("{:.0} out of 100 on average", scored.iter().sum::<f64>() / scored.len() as f64));
    }
    p.set_list_note(note.join(" · ").into());
    let more = pick.len().saturating_sub(shown);
    p.set_rows_more(more as i32);
    let out: Vec<ListRow> = pick.iter().take(shown).map(|r| row_of(r, &fmt_, me)).collect();
    let m = Rc::new(VecModel::from(out));
    images::watch_model(&m, |r: &mut ListRow, url, img| {
        if r.cover_url == url {
            r.cover = img.clone();
            true
        } else {
            false
        }
    });
    p.set_rows(ModelRc::from(m));
}

fn row_of(r: &Value, score_format: &str, me: bool) -> ListRow {
    let m = r.at("media");
    let status = r.s("status");
    let progress = r.i("progress").unwrap_or(0);
    let total = m.i("episodes").unwrap_or(0);
    let cover = if m.s("cover").is_empty() { m.s("cover_xl") } else { m.s("cover") }.to_string();
    let year = m.i("year").or(m.i("start_year")).map(|y| y.to_string()).unwrap_or_default();
    let what = [shape::format_word(m.s("format")), year, if total > 1 { format!("{total} episodes") } else { String::new() }]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let when = match (status, days_since(r.s("completed_at"))) {
        ("COMPLETED", Some(d)) => {
            if d.year() == Local::now().year() {
                format!("Finished {}", d.format("%-d %b"))
            } else {
                format!("Finished {}", d.format("%b %Y"))
            }
        }
        _ => r.i("updated_at").map(fmt::ago).unwrap_or_default(),
    };
    let yours = if me {
        String::new()
    } else {
        let mine = super::entry(m.i("id").unwrap_or(0)).unwrap_or_else(|| m.at("list_entry").clone());
        match mine.s("status") {
            "" => String::new(),
            st => {
                let sc = shape::score_text(&super::score_fmt(), mine.f("score").unwrap_or(0.0));
                if sc.is_empty() { format!("Yours too · {}", status_word(st)) } else { format!("Yours too · {} · {sc}", status_word(st)) }
            }
        }
    };
    let note: String = r.s("notes").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
    ListRow {
        id: m.i("id").unwrap_or(0) as i32,
        title: m.s("title").into(),
        native: m.s("title_native").into(),
        cover: images::get(&cover, Size::Thumb),
        cover_url: cover.into(),
        what: what.into(),
        progress: match (status, total) {
            ("PLANNING", _) if progress == 0 => SharedString::new(),
            (_, t) if t > 0 => format!("{progress} / {t}").into(),
            _ if progress > 0 => format!("{progress} seen").into(),
            _ => SharedString::new(),
        },
        share: if total > 0 { (progress as f32 / total as f32).min(1.0) } else { -1.0 },
        score: shape::score_text(score_format, r.f("score").unwrap_or(0.0)).into(),
        score_share: (r.f("score_100").unwrap_or(0.0) / 100.0) as f32,
        when: when.into(),
        note: note.into(),
        repeat: r.i("repeat").unwrap_or(0) as i32,
        yours: yours.into(),
        airing: m.s("status") == "RELEASING",
    }
}

/// What the overview takes from their list: what they're watching, and what
/// they finished month by month and year by year.
fn fill_from_list() {
    let p = pv();
    let rows = with(|s| s.rows.clone());
    let now = Local::now();
    let year = now.year();
    let mut months = [0i32; 12];
    let mut years: BTreeMap<i32, i32> = BTreeMap::new();
    for e in &rows {
        let Some(day) = days_since(e.s("completed_at")) else { continue };
        if day.year() == year {
            months[day.month0() as usize] += 1;
        }
        *years.entry(day.year()).or_default() += 1;
    }
    let most = *months.iter().max().unwrap_or(&0);
    let letters = ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"];
    let ms: Vec<WeekDay> = months
        .iter()
        .enumerate()
        .map(|(i, n)| WeekDay { label: ss(letters[i]), count: *n, share: if most > 0 { *n as f32 / most as f32 } else { 0.0 }, today: i as u32 == now.month0() })
        .collect();
    let this_year: i32 = months.iter().sum();
    p.set_months(ModelRc::new(VecModel::from(if this_year > 0 { ms } else { Vec::new() })));
    p.set_months_note(ss(match this_year {
        0 => String::new(),
        1 => format!("One title finished in {year}"),
        n => format!("{n} titles finished in {year}"),
    }));
    let first = years.keys().next().copied().unwrap_or(year).max(year - 9);
    let most_y = years.range(first..).map(|x| *x.1).max().unwrap_or(0);
    let ys: Vec<WeekDay> = (first..=year)
        .map(|y| {
            let n = years.get(&y).copied().unwrap_or(0);
            WeekDay { label: ss(format!("’{:02}", y % 100)), count: n, share: if most_y > 0 { n as f32 / most_y as f32 } else { 0.0 }, today: y == year }
        })
        .collect();
    let dated: i32 = years.values().sum();
    p.set_years(ModelRc::new(VecModel::from(if ys.len() > 1 && dated > 0 { ys } else { Vec::new() })));
    p.set_years_note(ss(if dated > 0 { format!("{dated} with the day they were finished") } else { String::new() }));

    let mut watching: Vec<&Value> = rows.iter().filter(|e| matches!(e.s("status"), "CURRENT" | "REPEATING")).collect();
    watching.sort_by_key(|e| -e.i("updated_at").unwrap_or(0));
    p.set_watching(shows(
        watching
            .iter()
            .take(16)
            .map(|e| {
                // where *they* are with it, not you
                let mut s = show_of(e.at("media"), Ctx::Poster);
                let total = e.at("media").i("episodes").unwrap_or(0) as i32;
                s.status = e.s("status").into();
                s.shelf = status_word(e.s("status")).into();
                s.watched = e.i("progress").unwrap_or(0) as i32;
                s.total = total;
                s.soon = false;
                s.line = ss(format!("{} of {}", s.watched, if total > 0 { total.to_string() } else { "?".into() }));
                s
            })
            .collect(),
    ));
}

// ── what they've been doing ─────────────────────────────────────────────────

fn load_posts() {
    let (token, id, page, kind) = with(|s| {
        s.posts_asked = true;
        s.posts_loading = true;
        (s.token, s.data.i("id").unwrap_or(0), s.posts_page + 1, s.kind.clone())
    });
    if id <= 0 {
        with(|s| {
            s.posts_asked = false;
            s.posts_loading = false;
        });
        return;
    }
    let p = pv();
    p.set_posts_loading(true);
    p.set_posts_error("".into());
    let mut q = vec![("user_id", id.to_string()), ("page", page.to_string())];
    if !kind.is_empty() {
        q.push(("kind", kind.clone()));
    }
    let path = format!("/anime/activity{}", query(&q.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>()));
    pool::bg(
        move || api().get(&path),
        move |res| {
            if !current(token) || with(|s| s.kind != kind) {
                return;
            }
            with(|s| s.posts_loading = false);
            pv().set_posts_loading(false);
            match res {
                Ok(v) => {
                    with(|s| {
                        let seen: HashSet<i64> = s.posts.iter().filter_map(|p| p.i("id")).collect();
                        s.posts.extend(v.list("items").iter().filter(|a| a.i("id").is_some_and(|i| !seen.contains(&i))).cloned());
                        s.posts_page = page;
                        s.posts_more = v.b("has_next");
                    });
                    build_posts();
                }
                Err(e) => pv().set_posts_error(error_words(&e).into()),
            }
        },
    );
}

/// "watched episode 3 of" → "Watched episode 3 of": on a profile the step
/// starts the line, with no name before it.
fn post_here(a: &Value, limit: usize) -> Post {
    let mut p = post_of(a, false, limit);
    let mut c = p.action.chars();
    if let Some(f) = c.next() {
        p.action = (f.to_uppercase().collect::<String>() + c.as_str()).into();
    }
    p
}

fn build_posts() {
    let (posts, more, kind) = with(|s| (s.posts.clone(), s.posts_more, s.kind.clone()));
    let mut out: Vec<Post> = Vec::new();
    let mut last_day = String::new();
    for a in &posts {
        let mut p = post_here(a, 360);
        let day = fmt::day_label(a.i("created_at").unwrap_or(0));
        if day != last_day {
            p.day = day.clone().into();
            last_day = day;
        }
        out.push(p);
    }
    let p = pv();
    p.set_posts_more(more);
    if kind.is_empty() {
        let lately: Vec<Post> = posts.iter().take(5).map(|a| post_here(a, 200)).collect();
        p.set_lately(posts_model(lately));
    }
    p.set_posts(posts_model(out));
}

// ── who they follow ─────────────────────────────────────────────────────────

fn load_circle() {
    let (token, id, page, side) = with(|s| {
        s.circle_asked = true;
        s.circle_loading = true;
        (s.token, s.data.i("id").unwrap_or(0), s.circle_page + 1, s.side.clone())
    });
    if id <= 0 {
        with(|s| {
            s.circle_asked = false;
            s.circle_loading = false;
        });
        return;
    }
    let p = pv();
    p.set_circle_loading(true);
    p.set_circle_error("".into());
    let path = format!("/anime/follows/{id}{}", query(&[("which", &side), ("page", &page.to_string())]));
    pool::bg(
        move || api().get(&path),
        move |res| {
            if !current(token) || with(|s| s.side != side) {
                return;
            }
            with(|s| s.circle_loading = false);
            pv().set_circle_loading(false);
            match res {
                Ok(v) => {
                    with(|s| {
                        s.circle.extend(v.list("items").iter().cloned());
                        s.circle_page = page;
                        s.circle_more = v.b("has_next");
                    });
                    let (rows, more) = with(|s| (s.circle.clone(), s.circle_more));
                    let p = pv();
                    p.set_circle_more(more);
                    p.set_circle(people_model(rows.iter().map(person_of).collect()));
                }
                Err(e) => pv().set_circle_error(error_words(&e).into()),
            }
        },
    );
}

// ── in numbers ──────────────────────────────────────────────────────────────

fn load_stats() {
    let (token, name) = with(|s| {
        s.stats_asked = true;
        (s.token, s.name.clone())
    });
    let p = pv();
    p.set_numbers_loading(true);
    p.set_numbers_error("".into());
    pool::bg(
        move || api().get(&format!("/anime/user/{}/stats", seg(&name))),
        move |res| {
            if !current(token) {
                return;
            }
            pv().set_numbers_loading(false);
            match res {
                Ok(v) => {
                    with(|s| s.stats = Some(v));
                    build_stats();
                }
                Err(e) => {
                    with(|s| s.stats_asked = false);
                    pv().set_numbers_error(error_words(&e).into());
                }
            }
        },
    );
}

fn length_words(key: &str) -> String {
    match key {
        "1" => "One episode".into(),
        "" => "Unknown".into(),
        k if k.ends_with('+') => format!("{} or more", k.trim_end_matches('+')),
        k => format!("{} episodes", k.replace('-', "–")),
    }
}

fn length_order(key: &str) -> i64 {
    key.split(['-', '+']).next().and_then(|n| n.parse().ok()).unwrap_or(9999)
}

fn country_word(c: &str) -> String {
    match c {
        "JP" => "Japan".into(),
        "CN" => "China".into(),
        "KR" => "Korea".into(),
        "TW" => "Taiwan".into(),
        other => other.to_string(),
    }
}

/// AniList's averages in these counts are out of 100, whatever the format.
fn mean_words(mean: f64) -> String {
    if mean <= 0.0 { String::new() } else { format!("{mean:.0}") }
}

/// Their scores on the whole of their scale, a column a step: 1 to 10, 1 to 5,
/// the three faces, or a 100-point list in tens.
fn score_columns(rows: &[Value], format: &str) -> Vec<(String, i64)> {
    let steps: Vec<(f64, String)> = match format {
        "POINT_3" => vec![(1.0, ":(".into()), (2.0, ":|".into()), (3.0, ":)".into())],
        "POINT_5" => (1..=5).map(|k| (k as f64, k.to_string())).collect(),
        "POINT_100" => (1..=10).map(|k| (k as f64 * 10.0, (k * 10).to_string())).collect(),
        _ => (1..=10).map(|k| (k as f64, k.to_string())).collect(),
    };
    let mut out: Vec<(String, i64)> = steps.iter().map(|(_, l)| (l.clone(), 0)).collect();
    for r in rows {
        let (Some(k), n) = (r.f("key"), r.i("count").unwrap_or(0)) else { continue };
        if k <= 0.0 {
            continue;
        }
        let at = match format {
            // AniList counts tenths out of 100 here too, unlike whole points out of 10
            "POINT_100" | "POINT_10_DECIMAL" => ((k / 10.0).round().max(1.0) as usize).min(10) - 1,
            _ => (k.round().max(1.0) as usize).min(steps.len()) - 1,
        };
        out[at].1 += n;
    }
    out
}

fn build_stats() {
    let Some(v) = with(|s| s.stats.clone()) else { return };
    let p = pv();
    let fmt_ = v.s("score_format").to_string();
    let empty = ["scores", "lengths", "release_years", "countries", "tags", "studios", "voice_actors", "staff"].iter().all(|k| v.list(k).is_empty());
    p.set_numbers_empty(empty);

    // scores: one column a step of their scale, the most given in full ink
    let columns = score_columns(v.list("scores"), &fmt_);
    let most = columns.iter().map(|c| c.1).max().unwrap_or(0).max(1);
    let mode = columns.iter().enumerate().max_by_key(|(_, c)| c.1).map(|(i, _)| i).unwrap_or(0);
    let scored: i64 = columns.iter().map(|c| c.1).sum();
    p.set_scores(ModelRc::new(VecModel::from(if scored > 0 {
        columns
            .iter()
            .enumerate()
            .map(|(i, (label, n))| WeekDay { label: label.into(), count: *n as i32, share: *n as f32 / most as f32, today: i == mode && *n > 0 })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    })));
    let mean = mean_words(v.f("mean").unwrap_or(0.0));
    let scale = match fmt_.as_str() {
        "POINT_100" => "Scored out of 100, shown in tens",
        "POINT_10_DECIMAL" => "Scored out of 10, rounded",
        "POINT_10" => "Scored out of 10",
        "POINT_5" => "Scored out of 5",
        "POINT_3" => "Scored with three faces",
        _ => "",
    };
    p.set_scores_note(ss(match (scored, mean.is_empty()) {
        (0, _) => String::new(),
        (n, true) => format!("{} scored · {scale}", fmt::plural_of(n as usize, "title", "titles")),
        (n, false) => format!("{} scored, {mean} out of 100 on average · {scale}", fmt::plural_of(n as usize, "title", "titles")),
    }));

    let mut lengths: Vec<&Value> = v.list("lengths").iter().filter(|r| r.get("key").is_some_and(|k| !k.is_null())).collect();
    lengths.sort_by_key(|r| length_order(r.s("key")));
    let lmost = lengths.iter().filter_map(|r| r.i("count")).max().unwrap_or(1).max(1);
    p.set_lengths(ModelRc::new(VecModel::from(
        lengths
            .iter()
            .map(|r| {
                let n = r.i("count").unwrap_or(0);
                Share { key: r.s("key").into(), label: length_words(r.s("key")).into(), value: fmt::grouped(n).into(), share: n as f32 / lmost as f32, tone: 0 }
            })
            .collect::<Vec<_>>(),
    )));

    // release years: every year from the oldest to the newest, gaps and all
    let ry = v.list("release_years");
    let by_year: BTreeMap<i64, i64> = ry.iter().filter_map(|r| Some((r.i("key")?, r.i("count").unwrap_or(0)))).collect();
    if let (Some(first), Some(last)) = (by_year.keys().next().copied(), by_year.keys().last().copied()) {
        let ymost = by_year.values().copied().max().unwrap_or(1).max(1);
        let peak = by_year.iter().max_by_key(|(_, n)| **n).map(|(y, _)| *y).unwrap_or(last);
        let span = last - first;
        let every = if span > 40 { 10 } else if span > 16 { 5 } else { 1 };
        p.set_release_years(ModelRc::new(VecModel::from(
            (first..=last)
                .map(|y| {
                    let n = by_year.get(&y).copied().unwrap_or(0);
                    let label = if y == first || y == last || y % every == 0 { format!("’{:02}", y % 100) } else { String::new() };
                    WeekDay { label: label.into(), count: n as i32, share: n as f32 / ymost as f32, today: y == peak }
                })
                .collect::<Vec<_>>(),
        )));
        p.set_release_note(ss(format!("Most from {peak} · the oldest from {first}")));
    } else {
        p.set_release_years(ModelRc::default());
        p.set_release_note("".into());
    }

    let countries = v.list("countries");
    let ct = countries.iter().filter_map(|r| r.i("count")).sum::<i64>().max(1);
    p.set_countries(ModelRc::new(VecModel::from(
        countries
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let n = r.i("count").unwrap_or(0);
                Share { key: r.s("key").into(), label: country_word(r.s("key")).into(), value: fmt::grouped(n).into(), share: n as f32 / ct as f32, tone: i.min(3) as i32 }
            })
            .collect::<Vec<_>>(),
    )));

    let bars = |rows: &[Value], take: usize, key: &dyn Fn(&Value) -> String| -> Vec<Share> {
        let top = rows.first().and_then(|r| r.i("count")).unwrap_or(1).max(1);
        rows.iter()
            .take(take)
            .map(|r| {
                let n = r.i("count").unwrap_or(0);
                let mean = mean_words(r.f("mean").unwrap_or(0.0));
                Share {
                    key: key(r).into(),
                    label: if r.s("key").is_empty() { r.s("name").into() } else { r.s("key").into() },
                    value: if mean.is_empty() { fmt::grouped(n).into() } else { format!("{n} · {mean}").into() },
                    share: n as f32 / top as f32,
                    tone: 0,
                }
            })
            .collect()
    };
    p.set_tags(ModelRc::new(VecModel::from(bars(v.list("tags"), 12, &|r| r.s("key").to_string()))));
    p.set_top_studios(ModelRc::new(VecModel::from(bars(v.list("studios"), 10, &|r| r.i("id").unwrap_or(0).to_string()))));

    let people = |rows: &[Value], kind: &str| -> ModelRc<Face> {
        faces(
            rows.iter()
                .map(|r| {
                    let n = r.i("count").unwrap_or(0);
                    let mean = mean_words(r.f("mean").unwrap_or(0.0));
                    let mut line = fmt::plural_of(n as usize, "title", "titles");
                    if !mean.is_empty() {
                        line = format!("{line} · {mean}");
                    }
                    let mut f = face_of(r, kind, line);
                    f.note = r.s("role").into();
                    f
                })
                .collect(),
        )
    };
    p.set_voices(people(v.list("voice_actors"), "staff"));
    p.set_staff(people(v.list("staff"), "staff"));
}

// ── reviews and the forum ───────────────────────────────────────────────────

fn load_writing() {
    let (token, id) = with(|s| {
        s.writing_asked = true;
        (s.token, s.data.i("id").unwrap_or(0))
    });
    if id <= 0 {
        with(|s| s.writing_asked = false);
        return;
    }
    let p = pv();
    p.set_writing_loading(true);
    p.set_writing_error("".into());
    pool::bg(
        move || api().get(&format!("/anime/writing/{id}")),
        move |res| {
            if !current(token) {
                return;
            }
            pv().set_writing_loading(false);
            match res {
                Ok(v) => {
                    with(|s| s.writing = Some(v));
                    build_writing();
                    sections();
                }
                Err(e) => {
                    with(|s| s.writing_asked = false);
                    pv().set_writing_error(error_words(&e).into());
                }
            }
        },
    );
}

fn build_writing() {
    let Some(v) = with(|s| s.writing.clone()) else { return };
    let p = pv();
    let reviews: Vec<ReviewRow> = v
        .at("reviews")
        .list("items")
        .iter()
        .map(|r| {
            let m = r.at("media");
            let cover = if m.s("cover").is_empty() { m.s("cover_xl") } else { m.s("cover") }.to_string();
            let (up, all) = (r.i("rating").unwrap_or(0), r.i("rating_amount").unwrap_or(0));
            ReviewRow {
                id: r.i("id").unwrap_or(0) as i32,
                show_id: m.i("id").unwrap_or(0) as i32,
                show: m.s("title").into(),
                cover: images::get(&cover, Size::Thumb),
                cover_url: cover.into(),
                summary: r.s("summary").trim().into(),
                score: r.i("score").filter(|s| *s > 0).map(|s| s.to_string()).unwrap_or_default().into(),
                liked: if all > 0 { format!("{up} of {all} found it helpful").into() } else { SharedString::new() },
                when: fmt::ago(r.i("created_at").unwrap_or(0)).into(),
                url: r.s("site_url").into(),
            }
        })
        .collect();
    let m = Rc::new(VecModel::from(reviews));
    images::watch_model(&m, |r: &mut ReviewRow, url, img| {
        if r.cover_url == url {
            r.cover = img.clone();
            true
        } else {
            false
        }
    });
    p.set_reviews(ModelRc::from(m));
    p.set_reviews_total(v.at("reviews").i("total").unwrap_or(0) as i32);
    p.set_threads(topics_model(v.at("threads").list("items").iter().map(topic_of).collect()));
    p.set_threads_total(v.at("threads").i("total").unwrap_or(0) as i32);
    p.set_remarks(ModelRc::new(VecModel::from(
        v.at("comments")
            .list("items")
            .iter()
            .map(|c| Remark {
                id: c.i("id").unwrap_or(0) as i32,
                text: c.s("text").into(),
                thread_id: c.at("thread").i("id").unwrap_or(0) as i32,
                thread: c.at("thread").s("title").into(),
                when: fmt::ago(c.i("created_at").unwrap_or(0)).into(),
                likes: c.i("likes").unwrap_or(0) as i32,
                spoiler: c.b("spoiler"),
            })
            .collect::<Vec<_>>(),
    )));
    p.set_remarks_total(v.at("comments").i("total").unwrap_or(0) as i32);
}

// ── you and them ────────────────────────────────────────────────────────────

fn load_compare() {
    if is_me() || !super::connected() {
        return;
    }
    let (token, name) = with(|s| {
        s.compare_asked = true;
        (s.token, s.name.clone())
    });
    let p = pv();
    p.set_compare_loading(true);
    p.set_compare_error("".into());
    pool::bg(
        move || api().get(&format!("/anime/compare/{}", seg(&name))),
        move |res| {
            if !current(token) {
                return;
            }
            pv().set_compare_loading(false);
            match res {
                Ok(v) => {
                    with(|s| s.compare = Some(v));
                    build_compare();
                }
                Err(e) => {
                    with(|s| s.compare_asked = false);
                    pv().set_compare_error(error_words(&e).into());
                }
            }
        },
    );
}

/// Pearson's r as people say it.
fn affinity_words(r: i64) -> &'static str {
    match r {
        60.. => "Very alike",
        30..=59 => "Alike",
        10..=29 => "A little alike",
        -10..=9 => "Neither alike nor apart",
        -40..=-11 => "Different tastes",
        _ => "Opposite tastes",
    }
}

fn build_compare() {
    let Some(v) = with(|s| s.compare.clone()) else { return };
    let p = pv();
    match v.i("affinity") {
        Some(a) => {
            p.set_affinity(format!("{a}%").into());
            p.set_affinity_words(affinity_words(a).into());
            p.set_affinity_share(a as f32 / 100.0);
        }
        None => {
            p.set_affinity("—".into());
            p.set_affinity_words("Too few titles scored by you both to say".into());
            p.set_affinity_share(0.0);
        }
    }
    let mut figs = vec![
        Stat { value: fmt::grouped(v.i("shared").unwrap_or(0)).into(), label: "titles you've both seen".into() },
        Stat { value: fmt::grouped(v.i("pairs").unwrap_or(0)).into(), label: "scored by you both".into() },
    ];
    if let Some(d) = v.f("mean_diff") {
        figs.push(Stat { value: format!("{d:.0}").into(), label: "points apart, on average".into() });
    }
    if let Some(g) = v.i("genre_similarity") {
        figs.push(Stat { value: format!("{g}%").into(), label: "the same kinds of things".into() });
    }
    p.set_compare_figures(ModelRc::new(VecModel::from(figs)));
    p.set_shared_genres(ModelRc::new(VecModel::from(v.list("shared_genres").iter().filter_map(Value::as_str).map(SharedString::from).collect::<Vec<_>>())));
    let show = |m: &Value, line: String| -> Show {
        let mut s = show_of(m, Ctx::Poster);
        s.line = line.into();
        s
    };
    p.set_both_loved(shows(v.list("shared_loves").iter().map(|r| show(r.at("media"), format!("You {} · them {}", r.i("mine").unwrap_or(0), r.i("theirs").unwrap_or(0)))).collect()));
    let apart: Vec<Apart> = v
        .list("disagreements")
        .iter()
        .map(|r| Apart { show: show(r.at("media"), String::new()), mine: r.i("mine").unwrap_or(0) as i32, theirs: r.i("theirs").unwrap_or(0) as i32 })
        .collect();
    let m = Rc::new(VecModel::from(apart));
    images::watch_model(&m, |a: &mut Apart, url, img| super::set_cover_pub(&mut a.show, url, img));
    p.set_apart(ModelRc::from(m));
    p.set_their_picks(shows(
        v.list("their_picks")
            .iter()
            .map(|r| show(r.at("media"), format!("They gave it {}{}", r.i("score").unwrap_or(0), if r.b("planned") { " · on your plan" } else { "" })))
            .collect(),
    ));
    p.set_my_picks(shows(
        v.list("my_picks")
            .iter()
            .map(|r| show(r.at("media"), format!("You gave it {}{}", r.i("score").unwrap_or(0), if r.b("planned") { " · on their plan" } else { "" })))
            .collect(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_fall_on_their_own_scale() {
        let of = |rows: &[(i64, i64)], format: &str| {
            let rows: Vec<Value> = rows.iter().map(|(k, n)| json!({"key": k, "count": n})).collect();
            score_columns(&rows, format).into_iter().map(|c| c.1).collect::<Vec<_>>()
        };
        // tenths are counted out of 100, whole points out of 10
        assert_eq!(of(&[(5, 1), (65, 3), (70, 2), (100, 4)], "POINT_10_DECIMAL"), [1, 0, 0, 0, 0, 0, 5, 0, 0, 4]);
        assert_eq!(of(&[(7, 2), (10, 4)], "POINT_10"), [0, 0, 0, 0, 0, 0, 2, 0, 0, 4]);
        assert_eq!(of(&[(72, 2), (100, 1)], "POINT_100"), [0, 0, 0, 0, 0, 0, 2, 0, 0, 1]);
        assert_eq!(of(&[(1, 1), (3, 2)], "POINT_3"), [1, 0, 2]);
    }
}

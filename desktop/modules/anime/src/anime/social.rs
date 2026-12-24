//! The Social tab: what the people you follow post, what everyone posts, the
//! forum, your inbox and the people around you, with a reader beside the list
//! for whatever you open (a post and its replies, a thread and its comments).
//! The embedded backend sends each change to AniList. A like,
//! a reply, a post or a follow goes to AniList at once, under your account.

use super::html;
use crate::api::{Get, api, query};
use crate::images::{self, Size};
use crate::{Choice, Note, Person, Post, Reply, Social, Topic, actions, fmt, nav, pool, toast, ui};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// How many letters of a post the stream shows before "Read on".
const LIMIT: usize = 420;
/// A list asked again when you come back to it after this long (seconds).
const STALE: i64 = 120;

#[derive(Default)]
struct So {
    view: String,
    kind: String,
    token: u64,
    page: i64,
    more: bool,
    posts: Vec<Value>,
    topics: Vec<Value>,
    notes: Vec<Value>,
    fresh: i64, // how many notes were new when the inbox opened
    people: Vec<Value>,
    category: String,
    sort: String,
    query: String,
    group: String,
    side: String,
    active_key: String,
    loaded_at: i64,
    account_epoch: u64,
    unread_at: i64,
    // the reader
    reading: String,
    read_id: i64,
    read_token: u64,
    post: Value,
    topic: Value,
    replies: Vec<Value>, // a post's replies, or a thread's comments laid flat (each with "depth", "to")
    reply_page: i64,
    replies_more: bool,
    spoilers: bool,
    replying_to: i64,
    // you
    me_loaded: bool,
    following_count: i64,
    followers_count: i64,
    circle: Vec<Value>,
    unread: i64,
}

impl So {
    fn rows(&mut self) -> &mut Vec<Value> {
        match self.view.as_str() {
            "forum" => &mut self.topics,
            "inbox" => &mut self.notes,
            "people" => &mut self.people,
            _ => &mut self.posts,
        }
    }

    fn accepts_retry(&self, token: u64) -> bool {
        self.token == token && self.active_key == list_key(self)
    }
}

thread_local! {
    static S: RefCell<So> = RefCell::new(So {
        view: "circle".into(),
        sort: "active".into(),
        category: "all".into(),
        group: "all".into(),
        side: "following".into(),
        page: 1,
        reply_page: 1,
        ..Default::default()
    });
    static POLL: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut So) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn so() -> Social<'static> {
    ui().global::<Social>()
}

fn choice(key: &str, label: &str) -> Choice {
    Choice { key: key.into(), label: label.into(), ..Default::default() }
}

// The forum's shelves: AniList's own categories, the ones worth a place.
const CATEGORIES: [(&str, i64, &str, &str); 8] = [
    ("all", 0, "All of it", "Every thread on AniList, the ones with new replies first."),
    ("anime", 1, "Anime", "Talk about a show, any show."),
    ("releases", 5, "Episodes", "A thread for each new episode, as the season airs. Spoilers live here."),
    ("recs", 15, "What to watch", "Asking for, and giving, something to watch next."),
    ("meetups", 16, "Games and meetups", "Community games, watch-alongs and meetups."),
    ("general", 7, "Anything else", "Off-topic, and everything that isn't anime."),
    ("anilist", 13, "From AniList", "AniList's own news."),
    ("followed", 0, "Threads you follow", "Their new replies also come to your inbox."),
];

pub fn init() {
    let s = so();
    s.set_sorts(ModelRc::new(VecModel::from(vec![
        choice("active", "Latest replies"),
        choice("new", "Newest"),
        choice("replies", "Most replies"),
        choice("views", "Most read"),
    ])));
    s.set_groups(ModelRc::new(VecModel::from(vec![
        choice("all", "Everything"),
        choice("airing", "Episodes"),
        choice("activity", "Your posts"),
        choice("forum", "Forum"),
        choice("follows", "Follows"),
        choice("media", "The site"),
    ])));
    s.on_set_view(|v| set_view(&v));
    s.on_set_kind(|k| {
        with(|s| s.kind = k.to_string());
        so().set_kind(k);
        load(true);
    });
    s.on_more(|| {
        if with(|s| s.more) && !so().get_loading_more() && !so().get_loading() {
            load(false);
        }
    });
    s.on_refresh(|| load(true));
    s.on_post_status(|t| post_status(t.trim()));
    s.on_open_post(|id| open_post(id as i64));
    s.on_open_topic(|id| open_topic(id as i64));
    s.on_close_reader(close_reader);
    s.on_like_post(|id| like_post(id as i64));
    s.on_like_reply(|id| like_reply(id as i64));
    s.on_like_topic(like_topic);
    s.on_follow_topic(follow_topic);
    s.on_reply(|t| reply(t.trim()));
    s.on_reply_to(|id| {
        let name = with(|s| {
            s.replying_to = id as i64;
            s.replies.iter().find(|r| r.i("id") == Some(id as i64)).map(|r| r.at("user").s("name").to_string()).unwrap_or_default()
        });
        so().set_replying_to(name.into());
    });
    s.on_cancel_reply_to(|| {
        with(|s| s.replying_to = 0);
        so().set_replying_to("".into());
    });
    s.on_more_replies(|| {
        if !so().get_replies_loading() && so().get_reader_error().is_empty() && with(|s| s.replies_more && s.reading == "topic") {
            with(|s| s.reply_page += 1);
            load_comments(false);
        }
    });
    s.on_retry_comments(|| {
        let first = with(|s| s.reply_page == 1 && !s.replies_more);
        if !first {
            with(|s| s.reply_page += 1);
        }
        load_comments(first);
    });
    s.on_set_category(|c| {
        with(|s| s.category = c.to_string());
        so().set_category(c);
        load(true);
    });
    s.on_set_sort(|k| {
        with(|s| s.sort = k.to_string());
        so().set_sort(k);
        load(true);
    });
    s.on_search_forum(|q| {
        with(|s| s.query = q.trim().to_string());
        load(true);
    });
    s.on_set_group(|g| {
        with(|s| s.group = g.to_string());
        so().set_group(g);
        load(true);
    });
    s.on_open_note(|id| open_note(id as i64));
    s.on_set_side(|k| {
        with(|s| s.side = k.to_string());
        so().set_side(k);
        load(true);
    });
    s.on_follow(|id| follow(id as i64));
    s.on_open_person(|name| {
        let n = name.trim().to_string();
        if !n.is_empty() {
            nav::go(&format!("user:{n}"));
        }
    });
    s.on_link(|l| link(&l));
    s.on_show_spoilers(|| {
        with(|s| s.spoilers = true);
        fill_reader();
    });
    s.on_open_picture(|u| actions::open_web(&u));
    s.on_preview_edited(|which, text| draft_edited(&which, &text));
    s.on_preview_link(|which, l| {
        if l == "spoilers:" {
            // the hidden part, shown or hidden again, as a reader would press it
            DRAFTS.with(|d| {
                if let Some(d) = d.borrow_mut().get_mut(which.as_str()) {
                    d.spoilers = !d.spoilers;
                }
            });
            render_draft(&which);
        } else {
            link(&l);
        }
    });

    // how many notes are waiting, asked now and then while AniList is linked
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(300), poll_unread);
    POLL.with(|p| *p.borrow_mut() = Some(timer));
    slint::Timer::single_shot(Duration::from_secs(20), poll_unread);
}

/// Ask how many notes are waiting in the inbox.
pub fn poll_unread() {
    if !super::connected() || with(|s| fmt::now() - s.unread_at < STALE) {
        return;
    }
    let epoch = with(|s| s.account_epoch);
    pool::bg(
        || api().get("/anime/notifications/count"),
        move |res| {
            if let Ok(v) = res && with(|s| s.account_epoch == epoch) {
                set_unread(&v);
            }
        },
    );
}

fn set_unread(v: &Value) {
    let reading = nav::current() == "anime-social" && with(|s| s.view == "inbox" && s.group == "all");
    let n = if reading { 0 } else { v.i("unread").unwrap_or(0) };
    with(|s| {
        s.unread = n;
        s.unread_at = fmt::now();
    });
    so().set_unread(n as i32);
}

/// The tab is shown: you on the left, and the list you were on.
pub fn show(again: bool) {
    close_discussion();
    let connected = super::connected();
    let s = so();
    s.set_connected(connected);
    if !connected && matches!(with(|s| s.view.clone()).as_str(), "circle" | "inbox" | "people") {
        with(|s| s.view = "everyone".into());
    }
    let view = with(|s| s.view.clone());
    s.set_view(view.clone().into());
    fill_kinds();
    fill_categories();
    let (same, fresh) = with(|s| (s.active_key == list_key(s), fmt::now() - s.loaded_at < STALE));
    if again || !same || (!fresh && !s.get_loading()) {
        load(true);
    } else if fresh {
        build_list();
    }
    if connected {
        load_me(again);
    }
}

/// Your account is known now (it comes with your list): the tab, if it's
/// showing, fills in what it couldn't before.
pub fn viewer_known() {
    if so().get_from_title() {
        so().set_connected(super::connected());
    }
    if nav::current() == "anime-social" && (so().get_me().name.is_empty() || so().get_connected() != super::connected()) {
        show(false);
    }
}

fn set_view(v: &str) {
    if with(|s| s.view == v) {
        return;
    }
    with(|s| s.view = v.to_string());
    so().set_view(v.into());
    nav::scroll_top();
    fill_kinds();
    load(true);
}

/// One of the tab's views, for somebody who asked for it.
pub(super) fn go(v: &str) {
    set_view(v);
}

fn fill_kinds() {
    let everyone = with(|s| s.view == "everyone");
    so().set_kinds(ModelRc::new(VecModel::from(vec![
        choice("", if everyone { "Talk" } else { "Everything" }),
        choice("text", "Written"),
        choice("list", "Watching"),
    ])));
    so().set_kind(with(|s| s.kind.clone()).into());
}

fn fill_categories() {
    let connected = super::connected();
    let rows: Vec<Choice> = CATEGORIES
        .iter()
        .filter(|c| connected || c.0 != "followed")
        .map(|c| choice(c.0, c.2))
        .collect();
    so().set_categories(ModelRc::new(VecModel::from(rows)));
    let cat = with(|s| s.category.clone());
    so().set_category(cat.clone().into());
    let note = CATEGORIES.iter().find(|c| c.0 == cat).map(|c| c.3).unwrap_or("");
    so().set_forum_note(note.into());
}

/// What a list is, for knowing when it was last asked for.
fn list_key(s: &So) -> String {
    match s.view.as_str() {
        "forum" => format!("forum:{}:{}:{}", s.category, s.sort, s.query),
        "inbox" => format!("inbox:{}", s.group),
        "people" => format!("people:{}", s.side),
        v => format!("{v}:{}", s.kind),
    }
}

// ── you ─────────────────────────────────────────────────────────────────────

fn load_me(again: bool) {
    let viewer = super::viewer();
    let name = viewer.s("name").to_string();
    let id = viewer.i("id").unwrap_or(0);
    if name.is_empty() {
        return;
    }
    let mut me = person_of(&json!({
        "id": id, "name": name, "avatar": viewer.s("avatar_url"), "color": viewer.s("color"),
    }));
    me.me = true;
    so().set_me(me);
    watch_me();
    if with(|s| s.me_loaded) && !again {
        fill_me();
        return;
    }
    let epoch = with(|s| {
        s.me_loaded = true;
        s.account_epoch
    });
    pool::bg(
        move || api().get(&format!("/anime/social/{id}")),
        move |res| {
            if with(|s| s.account_epoch != epoch) {
                return;
            }
            if let Ok(v) = res {
                with(|s| {
                    s.following_count = v.i("following_count").unwrap_or(0);
                    s.followers_count = v.i("followers_count").unwrap_or(0);
                    s.circle = v.list("circle").to_vec();
                });
                set_unread(&v);
                fill_me();
            } else {
                with(|s| s.me_loaded = false);
            }
        },
    );
}

fn watch_me() {
    let url = so().get_me().avatar_url.to_string();
    images::when(&url, Size::Face, |img| {
        let mut me = so().get_me();
        me.avatar = img;
        so().set_me(me);
    });
}

fn fill_me() {
    let (following, followers, circle) = with(|s| (s.following_count, s.followers_count, s.circle.clone()));
    let s = so();
    let followers_words = match followers {
        0 => "no followers yet".to_string(),
        1 => "1 follower".to_string(),
        n => format!("{} followers", fmt::count(n)),
    };
    let following_words = if following == 0 { "Follows no one".to_string() } else { format!("Follows {}", fmt::count(following)) };
    let mut followers_words = followers_words;
    if let Some(c) = followers_words.get(0..1) {
        followers_words = c.to_uppercase() + &followers_words[1..];
    }
    s.set_me_line(format!("{following_words}\n{followers_words}").into());
    s.set_circle_count(following.max(circle.len() as i64) as i32);
    let rows: Vec<Person> = circle.iter().take(15).map(person_of).collect();
    s.set_circle(people_model(rows));
}

// ── the lists ───────────────────────────────────────────────────────────────

fn load(first: bool) {
    load_page(first, true);
}

fn load_page(first: bool, allow_retry: bool) {
    let (view, token, changed) = with(|s| {
        let mut changed = false;
        if first {
            s.token += 1;
            s.page = 1;
            s.more = false;
            let key = list_key(s);
            changed = s.active_key != key;
            if changed {
                s.active_key = key;
                s.loaded_at = 0;
                s.rows().clear();
            }
        } else {
            s.page += 1;
        }
        (s.view.clone(), s.token, changed)
    });
    let s = so();
    if first {
        s.set_loading_more(false);
        s.set_loading(true);
        s.set_error("".into());
        if changed {
            build_list();
        }
        if view == "forum" {
            fill_categories();
        }
    } else {
        s.set_loading_more(true);
    }
    let path = with(|s| path_for(s));
    pool::interactive(
        move || api().get_page(&path),
        move |res| {
            if with(|s| s.token != token) {
                return;
            }
            let s = so();
            s.set_loading(false);
            s.set_loading_more(false);
            match res {
                Ok(mut v) => {
                    let items = v["items"].as_array_mut().map(std::mem::take).unwrap_or_default();
                    with(|st| {
                        if first {
                            st.loaded_at = fmt::now();
                        }
                        st.more = v.b("has_next");
                        let list = st.rows();
                        if first {
                            list.clear();
                        }
                        // the next page can repeat the end of the last as new ones arrive
                        let have: std::collections::HashSet<i64> = list.iter().filter_map(|x| x.i("id")).collect();
                        list.extend(items.into_iter().filter(|x| !x.i("id").is_some_and(|id| have.contains(&id))));
                    });
                    if view == "inbox" && first {
                        // opening the whole inbox tells AniList you've seen it
                        let all = with(|s| s.group == "all");
                        with(|s| {
                            s.fresh = if all { s.unread } else { 0 };
                            if all {
                                s.unread = 0;
                            }
                        });
                        if all {
                            so().set_unread(0);
                        }
                    }
                    build_list();
                }
                Err(e) => {
                    let mut message = error_words(&e.message);
                    if first && let Some(previous) = e.previous_page {
                        with(|st| {
                            let list = st.rows();
                            if list.is_empty() {
                                list.extend_from_slice(previous.list("items"));
                            }
                        });
                        message.push_str(" Showing saved results.");
                    }
                    if let Some(wait) = e.retry_after {
                        if first && allow_retry {
                            message.push_str(&format!(" Retrying in {} s.", wait.as_secs()));
                            slint::Timer::single_shot(wait, move || {
                                if nav::current() == "anime-social" && with(|s| s.accepts_retry(token)) {
                                    load_page(true, false);
                                }
                            });
                        } else {
                            message.push_str(&format!(" Try again in {} s.", wait.as_secs()));
                        }
                    }
                    if first {
                        s.set_error(message.into());
                        with(|st| st.loaded_at = 0);
                        build_list();
                    } else {
                        with(|s| s.page -= 1);
                        toast::bad(&message);
                    }
                }
            }
            so().set_has_more(with(|s| s.more));
        },
    );
}

fn path_for(s: &So) -> String {
    let page = s.page.to_string();
    match s.view.as_str() {
        "forum" => {
            let cat = CATEGORIES.iter().find(|c| c.0 == s.category).map(|c| c.1).unwrap_or(0).to_string();
            let mut q: Vec<(&str, &str)> = vec![("sort", s.sort.as_str()), ("page", page.as_str())];
            if cat != "0" {
                q.push(("category", cat.as_str()));
            }
            if s.category == "followed" {
                q.push(("subscribed", "1"));
            }
            if !s.query.is_empty() {
                q.push(("q", s.query.as_str()));
            }
            format!("/anime/threads{}", query(&q))
        }
        "inbox" => {
            let mut q: Vec<(&str, &str)> = vec![("page", page.as_str())];
            if s.group != "all" {
                q.push(("group", s.group.as_str()));
            }
            // AniList clears the whole count, so only the whole inbox does it
            #[cfg(debug_assertions)]
            let driven = crate::driven();
            #[cfg(not(debug_assertions))]
            let driven = false;
            if s.page == 1 && s.group == "all" && !driven {
                q.push(("reset", "1"));
            }
            format!("/anime/notifications{}", query(&q))
        }
        "people" => {
            let id = super::viewer().i("id").unwrap_or(0);
            format!("/anime/follows/{id}{}", query(&[("which", s.side.as_str()), ("page", page.as_str())]))
        }
        v => {
            // everyone's "everything" is AniList's own default: posts, and list
            // updates someone answered, or the stream is all progress bumps
            let kind = if s.kind.is_empty() && v == "everyone" { "talk" } else { s.kind.as_str() };
            let mut q: Vec<(&str, &str)> = vec![("page", page.as_str())];
            if v == "circle" {
                q.push(("following", "1"));
            }
            if !kind.is_empty() {
                q.push(("kind", kind));
            }
            format!("/anime/activity{}", query(&q))
        }
    }
}

/// Translate backend errors for display.
pub(super) fn error_words(e: &str) -> String {
    let low = e.to_lowercase();
    if low.contains("not connected") || low.contains("connect anilist") || low.contains("reconnect") {
        "This needs your AniList account. Link it in the settings.".into()
    } else if e.starts_with("AniList ") {
        e.to_owned()
    } else if low.contains("http 429") {
        "AniList is temporarily limiting requests (HTTP 429).".into()
    } else {
        "AniList didn't answer this time.".into()
    }
}

fn build_list() {
    let (view, open_id, reading) = with(|s| (s.view.clone(), s.read_id, s.reading.clone()));
    let s = so();
    s.set_has_more(with(|s| s.more));
    match view.as_str() {
        "forum" => {
            let (topics, sort) = with(|s| (s.topics.clone(), s.sort.clone()));
            let mut last_day = String::new();
            let rows: Vec<Topic> = topics
                .iter()
                .map(|t| {
                    let mut row = topic_of(t);
                    row.open = reading == "topic" && row.id as i64 == open_id;
                    if sort == "active" || sort == "new" {
                        let at = if sort == "new" { t.i("created_at") } else { t.i("replied_at").or(t.i("created_at")) };
                        let day = fmt::day_label(at.unwrap_or(0));
                        if day != last_day && !row.sticky {
                            row.day = day.clone().into();
                            last_day = day;
                        }
                    }
                    row
                })
                .collect();
            s.set_topics(topics_model(rows));
        }
        "inbox" => {
            let (notes, fresh) = with(|s| (s.notes.clone(), s.fresh));
            let mut last_day = String::new();
            let rows: Vec<Note> = notes
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    let mut row = note_of(n);
                    row.fresh = (i as i64) < fresh;
                    let day = fmt::day_label(n.i("created_at").unwrap_or(0));
                    if day != last_day {
                        row.day = day.clone().into();
                        last_day = day;
                    }
                    row
                })
                .collect();
            s.set_inbox_note(
                match fresh {
                    0 => "Nothing new since you last looked.".to_string(),
                    1 => "One came since you last looked.".to_string(),
                    n => format!("{n} came since you last looked."),
                }
                .into(),
            );
            s.set_notes(notes_model(rows));
        }
        "people" => {
            let (people, side) = with(|s| (s.people.clone(), s.side.clone()));
            let rows: Vec<Person> = people.iter().map(person_of).collect();
            let n = rows.len();
            let more = with(|s| s.more);
            let people = match (n, more) {
                (_, true) => format!("at least {n} people"),
                (1, _) => "1 person".to_string(),
                _ => format!("{n} people"),
            };
            s.set_people_note(
                match (side.as_str(), n) {
                    (_, 0) => String::new(),
                    ("followers", 1) if !more => "1 person follows you".to_string(),
                    ("followers", _) if more => format!("At least {n} people follow you"),
                    ("followers", _) => format!("{people} follow you"),
                    _ => format!("You follow {people}"),
                }
                .into(),
            );
            s.set_people(people_model(rows));
        }
        _ => {
            let posts = with(|s| s.posts.clone());
            let mut last_day = String::new();
            let rows: Vec<Post> = posts
                .iter()
                .map(|a| {
                    let mut row = post_of(a, false, LIMIT);
                    row.open = reading == "post" && row.id as i64 == open_id;
                    let day = fmt::day_label(a.i("created_at").unwrap_or(0));
                    if day != last_day {
                        row.day = day.clone().into();
                        last_day = day;
                    }
                    row
                })
                .collect();
            s.set_posts(posts_model(rows));
        }
    }
}

// ── shapes ──────────────────────────────────────────────────────────────────

pub(super) fn person_of(u: &Value) -> Person {
    let url = super::browse::picture(u.s("avatar"));
    let me = super::viewer().i("id").unwrap_or(-1);
    let stats = u.at("stats");
    let mut line: Vec<String> = Vec::new();
    if let Some(n) = stats.i("count").filter(|n| *n > 0) {
        line.push(fmt::plural_of(n as usize, "title", "titles"));
    }
    if let Some(d) = stats.f("days").filter(|d| *d >= 1.0) {
        line.push(format!("{} days", d.round() as i64));
    }
    if let Some(m) = stats.i("mean").filter(|m| *m > 0) {
        line.push(format!("{m} on average"));
    }
    Person {
        id: u.i("id").unwrap_or(0) as i32,
        name: u.s("name").into(),
        avatar: images::get(&url, Size::Face),
        avatar_url: url.into(),
        tint: super::profile::tint_of(u.s("color")),
        line: line.join(" · ").into(),
        follows_you: u.b("is_follower"),
        following: u.b("is_following"),
        me: u.i("id") == Some(me),
    }
}

/// A list step in words, to follow a name: "watched episode 10 of", "completed".
fn action_of(a: &Value) -> String {
    let words = a.s("status").trim().to_lowercase();
    let progress = a.s("progress").trim();
    if progress.is_empty() {
        return words;
    }
    let words = if progress.contains('-') { words.replace("episode", "episodes") } else { words };
    format!("{words} {progress} of")
}

pub(super) fn post_of(a: &Value, spoilers: bool, limit: usize) -> Post {
    let kind = match a.s("kind") {
        "ListActivity" => "list",
        "MessageActivity" => "message",
        _ => "text",
    };
    let body = html::post(a.s("text"), spoilers, limit);
    let first = body.pictures.first().cloned().unwrap_or_default();
    let m = a.at("media");
    let cover = super::browse::picture(m.s("cover"));
    let t = a.i("created_at").unwrap_or(0);
    let who = person_of(a.at("user"));
    Post {
        id: a.i("id").unwrap_or(0) as i32,
        kind: kind.into(),
        mine: who.me,
        who,
        to: a.at("recipient").s("name").into(),
        when: fmt::short_ago(t).into(),
        stamp: fmt::ago(t).into(),
        day: Default::default(),
        body: crate::rich::styled(&body.markdown),
        cut: body.cut || (body.spoilers && !spoilers),
        picture: if limit > 0 { images::get(&first, Size::Thumb) } else { Image::default() },
        picture_url: if limit > 0 { first.into() } else { Default::default() },
        pictures: body.pictures.len() as i32,
        action: if kind == "list" { action_of(a).into() } else { Default::default() },
        show_id: m.i("id").unwrap_or(0) as i32,
        show_title: m.s("title").into(),
        cover: images::get(&cover, Size::Thumb),
        cover_url: cover.into(),
        likes: a.i("likes").unwrap_or(0) as i32,
        liked: a.b("liked"),
        replies: a.i("replies").unwrap_or(0) as i32,
        open: false,
    }
}

pub(super) fn topic_of(t: &Value) -> Topic {
    let m = t.at("media");
    let cover = super::browse::picture(m.s("cover"));
    let user = t.at("user");
    let last = match t.at("reply_user") {
        r if r.is_object() && !r.s("name").is_empty() => {
            format!("{} replied {}", r.s("name"), fmt::ago(t.i("replied_at").unwrap_or(0)))
        }
        _ => format!("Started by {} {}", user.s("name"), fmt::ago(t.i("created_at").unwrap_or(0))),
    };
    let cats: Vec<String> = t.list("categories").iter().map(|c| category_word(c.s("name"))).collect();
    Topic {
        id: t.i("id").unwrap_or(0) as i32,
        title: t.s("title").trim().into(),
        snippet: t.s("snippet").into(),
        who: person_of(user),
        last: last.into(),
        started: fmt::ago(t.i("created_at").unwrap_or(0)).into(),
        category: cats.join(" · ").into(),
        show_id: m.i("id").unwrap_or(0) as i32,
        show_title: m.s("title").into(),
        cover: images::get(&cover, Size::Thumb),
        cover_url: cover.into(),
        replies: fmt::count(t.i("replies").unwrap_or(0)).into(),
        views: fmt::count(t.i("views").unwrap_or(0)).into(),
        likes: t.i("likes").unwrap_or(0) as i32,
        liked: t.b("liked"),
        sticky: t.b("sticky"),
        locked: t.b("locked"),
        spoiler: t.b("spoiler"),
        followed: t.b("subscribed"),
        open: false,
        day: Default::default(),
    }
}

/// AniList's names for its forum shelves, in this tab's words.
fn category_word(name: &str) -> String {
    match name {
        "Release Discussion" => "Episodes".into(),
        "Recommendations" => "What to watch".into(),
        "Site Announcements" => "From AniList".into(),
        n => n.to_string(),
    }
}

fn note_of(n: &Value) -> Note {
    let m = n.at("media");
    let cover = super::browse::picture(m.s("cover"));
    let user = n.at("user");
    let text = if !n.s("text").is_empty() {
        n.s("text").to_string()
    } else {
        // AniList says "activity" for a post
        n.s("context").trim().replace("your activity", "your post").replace("activity you're", "a post you're")
    };
    let subject = match (n.at("thread").s("title"), n.s("text").is_empty()) {
        (t, _) if !t.is_empty() => t.to_string(),
        (_, true) => m.s("title").to_string(),
        _ => String::new(),
    };
    Note {
        id: n.i("id").unwrap_or(0) as i32,
        group: n.s("group").into(),
        who: if user.is_object() { person_of(user) } else { Person::default() },
        text: text.into(),
        subject: subject.into(),
        cover: images::get(&cover, Size::Thumb),
        cover_url: cover.into(),
        when: fmt::short_ago(n.i("created_at").unwrap_or(0)).into(),
        day: Default::default(),
        fresh: false,
    }
}

fn reply_of(r: &Value, op: i64, spoilers: bool) -> Reply {
    let html_text = if r.s("comment").is_empty() { r.s("text") } else { r.s("comment") };
    let body = html::post(html_text, spoilers, 0);
    let first = body.pictures.first().cloned().unwrap_or_default();
    let t = r.i("created_at").unwrap_or(0);
    let who = person_of(r.at("user"));
    Reply {
        id: r.i("id").unwrap_or(0) as i32,
        op: who.id as i64 == op && op > 0,
        mine: who.me,
        who,
        when: fmt::short_ago(t).into(),
        stamp: fmt::ago(t).into(),
        body: crate::rich::styled(&body.markdown),
        picture: images::get(&first, Size::Thumb),
        picture_url: first.into(),
        likes: r.i("likes").unwrap_or(0) as i32,
        liked: r.b("liked"),
        depth: r.i("depth").unwrap_or(0) as i32,
        to: r.s("to").into(),
    }
}

// ── models that fill in their pictures ──────────────────────────────────────

fn person_img(p: &mut Person, url: &str, img: &Image) -> bool {
    if p.avatar_url == url {
        p.avatar = img.clone();
        true
    } else {
        false
    }
}

pub(super) fn people_model(rows: Vec<Person>) -> ModelRc<Person> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, person_img);
    ModelRc::from(m)
}

pub(super) fn posts_model(rows: Vec<Post>) -> ModelRc<Post> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |p: &mut Post, url, img| {
        let mut hit = person_img(&mut p.who, url, img);
        if p.cover_url == url {
            p.cover = img.clone();
            hit = true;
        }
        if p.picture_url == url {
            p.picture = img.clone();
            hit = true;
        }
        hit
    });
    ModelRc::from(m)
}

pub(super) fn topics_model(rows: Vec<Topic>) -> ModelRc<Topic> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |t: &mut Topic, url, img| {
        let mut hit = person_img(&mut t.who, url, img);
        if t.cover_url == url {
            t.cover = img.clone();
            hit = true;
        }
        hit
    });
    ModelRc::from(m)
}

fn notes_model(rows: Vec<Note>) -> ModelRc<Note> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |n: &mut Note, url, img| {
        let mut hit = person_img(&mut n.who, url, img);
        if n.cover_url == url {
            n.cover = img.clone();
            hit = true;
        }
        hit
    });
    ModelRc::from(m)
}

fn replies_model(rows: Vec<Reply>) -> ModelRc<Reply> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |r: &mut Reply, url, img| {
        let mut hit = person_img(&mut r.who, url, img);
        if r.picture_url == url {
            r.picture = img.clone();
            hit = true;
        }
        hit
    });
    ModelRc::from(m)
}

// ── the reader ──────────────────────────────────────────────────────────────

fn open_post(id: i64) {
    if id <= 0 {
        return;
    }
    let found = with(|s| s.posts.iter().find(|p| p.i("id") == Some(id)).cloned());
    let token = with(|s| {
        s.reading = "post".into();
        s.read_id = id;
        s.read_token += 1;
        s.replies.clear();
        s.spoilers = false;
        s.replying_to = 0;
        s.post = found.clone().unwrap_or(Value::Null);
        s.read_token
    });
    let s = so();
    s.set_reader_error("".into());
    s.set_replying_to("".into());
    clear_draft("reply");
    mark_open();
    if found.is_some() {
        fill_reader();
    } else {
        s.set_reading("post".into());
        s.set_replies_loading(true);
        pool::interactive(
            move || api().get(&format!("/anime/activity/{id}")),
            move |res| {
                if with(|s| s.read_token != token) {
                    return;
                }
                match res {
                    Ok(v) => {
                        with(|s| s.post = v);
                        fill_reader();
                    }
                    Err(e) => so().set_reader_error(error_words(&e).into()),
                }
            },
        );
    }
    so().set_replies_loading(true);
    pool::interactive(
        move || api().get(&format!("/anime/activity/{id}/replies")),
        move |res| {
            if with(|s| s.read_token != token) {
                return;
            }
            so().set_replies_loading(false);
            match res {
                Ok(v) => {
                    with(|s| {
                        s.replies = v.list("items").to_vec();
                        s.replies_more = false;
                    });
                    fill_replies();
                }
                Err(e) => so().set_reader_error(error_words(&e).into()),
            }
        },
    );
}

/// A thread, opened from somewhere else (Saved).
pub fn open_thread(id: i64) {
    open_topic(id);
}

pub(super) fn open_discussion(id: i64) {
    so().set_connected(super::connected());
    so().set_from_title(true);
    open_topic(id);
}

pub(super) fn close_discussion() {
    if so().get_from_title() {
        close_reader();
    }
}

/// A post, opened from somewhere else (a profile).
pub fn open_activity(id: i64) {
    open_post(id);
}

fn open_topic(id: i64) {
    if id <= 0 {
        return;
    }
    let found = with(|s| s.topics.iter().find(|t| t.i("id") == Some(id)).cloned());
    with(|s| {
        s.reading = "topic".into();
        s.read_id = id;
        s.read_token += 1;
        s.replies.clear();
        s.reply_page = 1;
        s.replies_more = false;
        s.spoilers = false;
        s.replying_to = 0;
        s.topic = found.unwrap_or(Value::Null);
    });
    let s = so();
    // A title or a saved link can open a thread outside the Social list.
    // Don't display the previous thread or allow replies while this one loads.
    s.set_topic(Default::default());
    s.set_topic_spoilers(false);
    s.set_replies(ModelRc::default());
    s.set_replies_note("".into());
    s.set_replies_more(false);
    s.set_reader_error("".into());
    s.set_replying_to("".into());
    clear_draft("reply");
    mark_open();
    fill_reader();
    load_comments(true);
}

/// A thread with its comments: the first page, or the next.
fn load_comments(first: bool) {
    let (id, page, token) = with(|s| (s.read_id, s.reply_page, s.read_token));
    so().set_reader_error("".into());
    so().set_replies_loading(true);
    pool::interactive(
        move || api().get(&format!("/anime/thread/{id}?page={page}")),
        move |res| {
            if with(|s| s.read_token != token) {
                return;
            }
            so().set_replies_loading(false);
            match res {
                Ok(v) => {
                    let mut flat = Vec::new();
                    for c in v.list("comments") {
                        flatten(c, 0, "", &mut flat);
                    }
                    with(|s| {
                        // the thread itself, whole (the list has only its first lines)
                        let mut th = v.at("thread").clone();
                        if s.topic.is_object() {
                            // keep what the list knew that the page doesn't carry
                            if th.s("snippet").is_empty() {
                                th["snippet"] = s.topic.at("snippet").clone();
                            }
                        }
                        s.topic = th;
                        if first {
                            s.replies = flat;
                        } else {
                            // A comment just posted may also be on this page.
                            let known: std::collections::HashSet<_> = s.replies.iter().filter_map(|r| r.i("id")).collect();
                            s.replies.extend(flat.into_iter().filter(|r| !r.i("id").is_some_and(|id| known.contains(&id))));
                        }
                        s.replies_more = v.b("has_next");
                    });
                    if first {
                        fill_reader();
                    } else {
                        fill_replies();
                    }
                }
                Err(e) => {
                    if !first {
                        with(|s| s.reply_page -= 1);
                    }
                    so().set_reader_error(error_words(&e).into());
                }
            }
        },
    );
}

/// A comment and the ones under it, in reading order, each with how deep it sits.
fn flatten(c: &Value, depth: i64, to: &str, out: &mut Vec<Value>) {
    let mut row = c.clone();
    row["depth"] = json!(depth);
    row["to"] = json!(to);
    if let Some(o) = row.as_object_mut() {
        o.remove("children");
    }
    out.push(row);
    let name = c.at("user").s("name").to_string();
    for ch in c.list("children") {
        flatten(ch, depth + 1, &name, out);
    }
}

fn fill_reader() {
    let (reading, spoilers) = with(|s| (s.reading.clone(), s.spoilers));
    let s = so();
    s.set_reading(reading.clone().into());
    if reading == "post" {
        let post = with(|s| s.post.clone());
        if post.is_null() {
            return;
        }
        let row = post_of(&post, spoilers, 0);
        let body = html::post(post.s("text"), spoilers, 0);
        let urls = body.pictures.clone();
        let pics: Vec<Image> = urls.iter().map(|u| images::get(u, Size::Large)).collect();
        let model = Rc::new(VecModel::from(pics));
        for (i, u) in urls.iter().enumerate() {
            let m = model.clone();
            images::when(u, Size::Large, move |img| {
                if i < m.row_count() {
                    m.set_row_data(i, img);
                }
            });
        }
        s.set_pictures(ModelRc::from(model));
        s.set_picture_urls(ModelRc::new(VecModel::from(urls.into_iter().map(Into::into).collect::<Vec<slint::SharedString>>())));
        s.set_topic_spoilers(body.spoilers && !spoilers);
        s.set_post(row);
        watch_open_post();
    } else if reading == "topic" {
        let th = with(|s| s.topic.clone());
        if th.is_null() {
            return;
        }
        let row = topic_of(&th);
        let body = html::post(th.s("body"), spoilers, 0);
        let urls = body.pictures.clone();
        let model = Rc::new(VecModel::from(urls.iter().map(|u| images::get(u, Size::Large)).collect::<Vec<Image>>()));
        for (i, u) in urls.iter().enumerate() {
            let m = model.clone();
            images::when(u, Size::Large, move |img| {
                if i < m.row_count() {
                    m.set_row_data(i, img);
                }
            });
        }
        s.set_topic_pictures(ModelRc::from(model));
        s.set_picture_urls(ModelRc::new(VecModel::from(urls.into_iter().map(Into::into).collect::<Vec<slint::SharedString>>())));
        s.set_topic_body(crate::rich::styled(&body.markdown));
        s.set_topic_spoilers(body.spoilers && !spoilers);
        s.set_topic(row);
        watch_open_topic();
    }
    fill_replies();
}

fn watch_open_post() {
    let p = so().get_post();
    for url in [p.who.avatar_url.to_string(), p.cover_url.to_string()] {
        let u = url.clone();
        images::when(&url, Size::Face, move |img| {
            let mut p = so().get_post();
            if p.who.avatar_url == u.as_str() {
                p.who.avatar = img.clone();
            }
            if p.cover_url == u.as_str() {
                p.cover = img;
            }
            so().set_post(p);
        });
    }
}

fn watch_open_topic() {
    let t = so().get_topic();
    for url in [t.who.avatar_url.to_string(), t.cover_url.to_string()] {
        let u = url.clone();
        images::when(&url, Size::Face, move |img| {
            let mut t = so().get_topic();
            if t.who.avatar_url == u.as_str() {
                t.who.avatar = img.clone();
            }
            if t.cover_url == u.as_str() {
                t.cover = img;
            }
            so().set_topic(t);
        });
    }
}

fn fill_replies() {
    let (replies, reading, spoilers, more) = with(|s| (s.replies.clone(), s.reading.clone(), s.spoilers, s.replies_more));
    let op = with(|s| if s.reading == "topic" { s.topic.at("user").i("id") } else { s.post.at("user").i("id") }).unwrap_or(0);
    let rows: Vec<Reply> = replies.iter().map(|r| reply_of(r, op, spoilers)).collect();
    let s = so();
    let total = if reading == "topic" { with(|s| s.topic.i("replies")).unwrap_or(rows.len() as i64) } else { rows.len() as i64 };
    s.set_replies_note(
        match total.max(rows.len() as i64) {
            0 => "Nobody has answered yet.".to_string(),
            1 => "1 reply".to_string(),
            n => format!("{} replies", fmt::grouped(n)),
        }
        .into(),
    );
    s.set_replies_more(more);
    s.set_replies(replies_model(rows));
}

fn close_reader() {
    with(|s| {
        s.reading.clear();
        s.read_id = 0;
        s.read_token += 1;
        s.replying_to = 0;
    });
    let s = so();
    s.set_from_title(false);
    s.set_reading("".into());
    s.set_replying_to("".into());
    mark_open();
}

/// The row of what's open in the reader stands out in the list.
fn mark_open() {
    let (reading, id) = with(|s| (s.reading.clone(), s.read_id));
    let posts = so().get_posts();
    for i in 0..posts.row_count() {
        if let Some(mut p) = posts.row_data(i) {
            let on = reading == "post" && p.id as i64 == id;
            if p.open != on {
                p.open = on;
                posts.set_row_data(i, p);
            }
        }
    }
    let topics = so().get_topics();
    for i in 0..topics.row_count() {
        if let Some(mut t) = topics.row_data(i) {
            let on = reading == "topic" && t.id as i64 == id;
            if t.open != on {
                t.open = on;
                topics.set_row_data(i, t);
            }
        }
    }
}

// ── the preview under a writing box ─────────────────────────────────────────

/// How long the words must rest before AniList is asked to render them, and
/// how far apart two askings are at the least (AniList allows 30 calls a
/// minute for everything the app does).
const PREVIEW_PAUSE: Duration = Duration::from_millis(900);
const PREVIEW_SPACING: Duration = Duration::from_secs(4);

#[derive(Default)]
struct Draft {
    text: String,
    token: u64,
    spoilers: bool,
    failed: bool,
}

thread_local! {
    static DRAFTS: RefCell<HashMap<String, Draft>> = RefCell::new(HashMap::new());
    /// AniList's renders of drafts, the latest few: words → HTML.
    static RENDERED: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    static LAST_ASKED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

fn rendered(text: &str) -> Option<String> {
    RENDERED.with(|r| r.borrow().iter().find(|(t, _)| t == text).map(|(_, h)| h.clone()))
}

fn draft_edited(which: &str, text: &str) {
    let token = DRAFTS.with(|d| {
        let mut d = d.borrow_mut();
        let e = d.entry(which.to_string()).or_default();
        if e.text != text {
            e.failed = false;
        }
        e.text = text.to_string();
        e.token += 1;
        e.token
    });
    render_draft(which);
    if !text.trim().is_empty() && rendered(text).is_none() {
        ask_later(which.to_string(), token, PREVIEW_PAUSE);
    }
}

fn ask_later(which: String, token: u64, after: Duration) {
    slint::Timer::single_shot(after, move || ask_anilist(which, token));
}

/// AniList's own render of the words, once they've rested.
fn ask_anilist(which: String, token: u64) {
    let Some(text) = DRAFTS.with(|d| d.borrow().get(&which).filter(|e| e.token == token).map(|e| e.text.clone())) else {
        return; // written on since: a later timer asks
    };
    if text.trim().is_empty() || rendered(&text).is_some() {
        return;
    }
    if let Some(at) = LAST_ASKED.with(|l| l.get()) {
        let since = at.elapsed();
        if since < PREVIEW_SPACING {
            ask_later(which, token, PREVIEW_SPACING - since);
            return;
        }
    }
    LAST_ASKED.with(|l| l.set(Some(std::time::Instant::now())));
    let words = text.clone();
    pool::bg(
        move || api().post("/anime/markdown", &json!({ "text": words })),
        move |res| {
            match res {
                Ok(v) => RENDERED.with(|r| {
                    let mut r = r.borrow_mut();
                    r.retain(|(t, _)| t != &text);
                    r.push((text.clone(), v.s("html").to_string()));
                    if r.len() > 24 {
                        r.remove(0);
                    }
                }),
                Err(_) => DRAFTS.with(|d| {
                    if let Some(e) = d.borrow_mut().get_mut(&which).filter(|e| e.text == text) {
                        e.failed = true;
                    }
                }),
            }
            render_draft(&which);
        },
    );
}

fn render_draft(which: &str) {
    let (text, spoilers, failed) = DRAFTS.with(|d| {
        d.borrow().get(which).map(|e| (e.text.clone(), e.spoilers, e.failed)).unwrap_or_default()
    });
    let preview = if text.trim().is_empty() {
        crate::Preview::default()
    } else {
        let (html_text, anilist) = match rendered(&text) {
            Some(h) => (h, true),
            None => (super::markup::to_html(&text), false),
        };
        let p = html::post(&html_text, spoilers, 0);
        let model = Rc::new(VecModel::from(p.pictures.iter().map(|u| images::get(u, Size::Thumb)).collect::<Vec<Image>>()));
        for (i, u) in p.pictures.iter().enumerate() {
            let m = model.clone();
            images::when(u, Size::Thumb, move |img| {
                if i < m.row_count() {
                    m.set_row_data(i, img);
                }
            });
        }
        crate::Preview {
            body: crate::rich::styled(&p.markdown),
            shown: true,
            anilist,
            note: if anilist {
                "As AniList will show it"
            } else if failed {
                "AniList didn't answer, so this is a close guess"
            } else {
                "A close guess, until AniList's own comes in"
            }
            .into(),
            pictures: ModelRc::from(model),
            spoilers: p.spoilers,
            showing: spoilers,
        }
    };
    match which {
        "status" => so().set_status_preview(preview),
        "thread" => ui().global::<crate::Community>().set_message_preview(preview),
        _ => so().set_draft_preview(preview),
    }
}

/// A box emptied: its words, and what showed them.
pub(super) fn clear_draft(which: &str) {
    match which {
        "status" => so().set_status_draft("".into()),
        "thread" => ui().global::<crate::Community>().set_message("".into()),
        _ => so().set_draft("".into()),
    }
    DRAFTS.with(|d| {
        let mut d = d.borrow_mut();
        let e = d.entry(which.to_string()).or_default();
        e.text.clear();
        e.token += 1;
        e.spoilers = false;
        e.failed = false;
    });
    render_draft(which);
}

// ── things you do ───────────────────────────────────────────────────────────

fn need_account() -> bool {
    if super::connected() {
        return false;
    }
    toast::bad("Link AniList in the settings first.");
    true
}

/// Change a post's like in the list, the reader and what's kept, at once.
fn set_post_like(id: i64, liked: bool, likes: i64) {
    with(|s| {
        for p in s.posts.iter_mut().filter(|p| p.i("id") == Some(id)) {
            p["liked"] = json!(liked);
            p["likes"] = json!(likes);
        }
        if s.post.i("id") == Some(id) {
            s.post["liked"] = json!(liked);
            s.post["likes"] = json!(likes);
        }
    });
    let posts = so().get_posts();
    for i in 0..posts.row_count() {
        if let Some(mut p) = posts.row_data(i).filter(|p| p.id as i64 == id) {
            p.liked = liked;
            p.likes = likes as i32;
            posts.set_row_data(i, p);
        }
    }
    let mut open = so().get_post();
    if open.id as i64 == id {
        open.liked = liked;
        open.likes = likes as i32;
        so().set_post(open);
    }
}

fn like_post(id: i64) {
    if need_account() {
        return;
    }
    let was = with(|s| {
        s.posts.iter().chain(std::iter::once(&s.post)).find(|p| p.i("id") == Some(id)).map(|p| (p.b("liked"), p.i("likes").unwrap_or(0)))
    });
    let Some((liked, likes)) = was else { return };
    set_post_like(id, !liked, (likes + if liked { -1 } else { 1 }).max(0));
    pool::bg(
        move || api().post("/anime/like", &json!({ "id": id, "type": "ACTIVITY" })),
        move |res| {
            if let Err(e) = res {
                set_post_like(id, liked, likes);
                toast::bad(&error_words(&e));
            }
        },
    );
}

fn set_reply_like(id: i64, liked: bool, likes: i64) {
    with(|s| {
        for r in s.replies.iter_mut().filter(|r| r.i("id") == Some(id)) {
            r["liked"] = json!(liked);
            r["likes"] = json!(likes);
        }
    });
    let rows = so().get_replies();
    for i in 0..rows.row_count() {
        if let Some(mut r) = rows.row_data(i).filter(|r| r.id as i64 == id) {
            r.liked = liked;
            r.likes = likes as i32;
            rows.set_row_data(i, r);
        }
    }
}

fn like_reply(id: i64) {
    if need_account() {
        return;
    }
    let (was, kind) = with(|s| {
        let was = s.replies.iter().find(|r| r.i("id") == Some(id)).map(|r| (r.b("liked"), r.i("likes").unwrap_or(0)));
        (was, if s.reading == "topic" { "THREAD_COMMENT" } else { "ACTIVITY_REPLY" })
    });
    let Some((liked, likes)) = was else { return };
    set_reply_like(id, !liked, (likes + if liked { -1 } else { 1 }).max(0));
    pool::bg(
        move || api().post("/anime/like", &json!({ "id": id, "type": kind })),
        move |res| {
            if let Err(e) = res {
                set_reply_like(id, liked, likes);
                toast::bad(&error_words(&e));
            }
        },
    );
}

fn set_topic_flags(id: i64, f: impl Fn(&mut Value)) {
    with(|s| {
        for t in s.topics.iter_mut().filter(|t| t.i("id") == Some(id)) {
            f(t);
        }
        if s.topic.i("id") == Some(id) {
            f(&mut s.topic);
        }
    });
    let t = with(|s| s.topic.clone());
    if !t.is_null() {
        let mut row = topic_of(&t);
        let old = so().get_topic();
        row.who.avatar = old.who.avatar;
        row.cover = old.cover;
        so().set_topic(row);
    }
    let rows = so().get_topics();
    let fresh = with(|s| s.topics.iter().find(|t| t.i("id") == Some(id)).cloned());
    if let Some(v) = fresh {
        for i in 0..rows.row_count() {
            if let Some(old) = rows.row_data(i).filter(|r| r.id as i64 == id) {
                let mut row = topic_of(&v);
                row.who.avatar = old.who.avatar;
                row.cover = old.cover;
                row.open = old.open;
                row.day = old.day;
                rows.set_row_data(i, row);
            }
        }
    }
}

fn like_topic() {
    if need_account() {
        return;
    }
    let (id, liked, likes) = with(|s| (s.read_id, s.topic.b("liked"), s.topic.i("likes").unwrap_or(0)));
    let set = move |on: bool, n: i64| {
        set_topic_flags(id, move |t| {
            t["liked"] = json!(on);
            t["likes"] = json!(n);
        })
    };
    set(!liked, (likes + if liked { -1 } else { 1 }).max(0));
    pool::bg(
        move || api().post("/anime/like", &json!({ "id": id, "type": "THREAD" })),
        move |res| {
            if let Err(e) = res {
                set(liked, likes);
                toast::bad(&error_words(&e));
            }
        },
    );
}

fn follow_topic() {
    if need_account() {
        return;
    }
    let (id, on) = with(|s| (s.read_id, !s.topic.b("subscribed")));
    set_topic_flags(id, move |t| t["subscribed"] = json!(on));
    pool::bg(
        move || api().post(&format!("/anime/thread/{id}/subscribe"), &json!({ "subscribe": on })),
        move |res| match res {
            Ok(_) => toast::say(if on { "You follow this thread. Its replies come to your inbox." } else { "You don't follow this thread any more." }),
            Err(e) => {
                set_topic_flags(id, move |t| t["subscribed"] = json!(!on));
                toast::bad(&error_words(&e));
            }
        },
    );
}

/// You, as a post's or a reply's writer.
fn me_user() -> Value {
    let v = super::viewer();
    json!({ "id": v.i("id"), "name": v.s("name"), "avatar": v.s("avatar_url"), "color": v.s("color") })
}

fn reply(text: &str) {
    if text.is_empty() || need_account() || so().get_sending() {
        return;
    }
    let (reading, id, parent, token) = with(|s| (s.reading.clone(), s.read_id, s.replying_to, s.read_token));
    if reading == "topic" && (so().get_topic().id == 0 || so().get_topic().locked) {
        return;
    }
    let text = text.to_string();
    so().set_sending(true);
    let topic = reading == "topic";
    pool::bg(
        move || {
            if topic {
                let mut body = json!({ "text": text });
                if parent > 0 {
                    body["parent_id"] = json!(parent);
                }
                api().post(&format!("/anime/thread/{id}/comment"), &body)
            } else {
                api().post(&format!("/anime/activity/{id}/reply"), &json!({ "text": text }))
            }
        },
        move |res| {
            so().set_sending(false);
            match res {
                Ok(v) => {
                    if with(|s| s.read_token != token) {
                        toast::say("Your reply is on AniList.");
                        return;
                    }
                    let mut row = json!({
                        "id": v.i("id"),
                        "text": v.s("text"),
                        "comment": v.s("comment"),
                        "created_at": v.i("createdAt").unwrap_or_else(fmt::now),
                        "likes": 0, "liked": false,
                        "user": me_user(),
                    });
                    with(|s| {
                        if topic && parent > 0 {
                            // under the comment it answers, after the ones already there
                            let at = s.replies.iter().position(|r| r.i("id") == Some(parent));
                            if let Some(at) = at {
                                let depth = s.replies[at].i("depth").unwrap_or(0);
                                row["depth"] = json!(depth + 1);
                                row["to"] = json!(s.replies[at].at("user").s("name"));
                                let mut end = at + 1;
                                while end < s.replies.len() && s.replies[end].i("depth").unwrap_or(0) > depth {
                                    end += 1;
                                }
                                s.replies.insert(end, row);
                            } else {
                                s.replies.push(row);
                            }
                        } else {
                            row["depth"] = json!(0);
                            s.replies.push(row);
                        }
                        s.replying_to = 0;
                        if topic {
                            let n = s.topic.i("replies").unwrap_or(0) + 1;
                            s.topic["replies"] = json!(n);
                        } else {
                            let n = s.post.i("replies").unwrap_or(0) + 1;
                            s.post["replies"] = json!(n);
                            for p in s.posts.iter_mut().filter(|p| p.i("id") == Some(id)) {
                                p["replies"] = json!(n);
                            }
                        }
                    });
                    let s = so();
                    clear_draft("reply");
                    s.set_replying_to("".into());
                    if topic {
                        let count = with(|s| s.topic.i("replies").unwrap_or(0));
                        let rows = ui().global::<crate::Community>().get_discussions();
                        if let Some((i, mut t)) = rows.iter().enumerate().find(|(_, t)| t.id as i64 == id) {
                            t.replies = fmt::count(count).into();
                            t.last = "You replied just now".into();
                            rows.set_row_data(i, t);
                        }
                        toast::say("Comment posted on AniList.");
                    } else {
                        let n = with(|s| s.post.i("replies").unwrap_or(0)) as i32;
                        let mut p = s.get_post();
                        p.replies = n;
                        s.set_post(p);
                        let posts = s.get_posts();
                        for i in 0..posts.row_count() {
                            if let Some(mut p) = posts.row_data(i).filter(|p| p.id as i64 == id) {
                                p.replies = n;
                                posts.set_row_data(i, p);
                            }
                        }
                    }
                    fill_replies();
                }
                Err(e) => toast::bad(&error_words(&e)),
            }
        },
    );
}

fn post_status(text: &str) {
    if text.is_empty() || need_account() || so().get_sending() {
        return;
    }
    let text = text.to_string();
    so().set_sending(true);
    pool::bg(
        move || api().post("/anime/activity", &json!({ "text": text })),
        |res| {
            so().set_sending(false);
            match res {
                Ok(v) => {
                    clear_draft("status");
                    toast::say("Posted on AniList.");
                    let row = json!({
                        "id": v.i("id"), "kind": "TextActivity", "text": v.s("text"),
                        "created_at": v.i("createdAt").unwrap_or_else(fmt::now),
                        "likes": 0, "liked": false, "replies": 0, "user": me_user(),
                    });
                    if with(|s| s.view == "circle" || s.view == "everyone") {
                        with(|s| s.posts.insert(0, row));
                        build_list();
                    }
                }
                Err(e) => toast::bad(&error_words(&e)),
            }
        },
    );
}

fn follow(user_id: i64) {
    if need_account() || user_id <= 0 {
        return;
    }
    pool::bg(
        move || api().post("/anime/follow", &json!({ "user_id": user_id })),
        move |res| match res {
            Ok(v) => {
                let on = v.b("is_following");
                with(|s| {
                    for p in s.people.iter_mut().filter(|p| p.i("id") == Some(user_id)) {
                        p["is_following"] = json!(on);
                    }
                    s.following_count = (s.following_count + if on { 1 } else { -1 }).max(0);
                });
                let rows = so().get_people();
                for i in 0..rows.row_count() {
                    if let Some(mut p) = rows.row_data(i).filter(|p| p.id as i64 == user_id) {
                        p.following = on;
                        rows.set_row_data(i, p);
                    }
                }
                fill_me();
            }
            Err(e) => toast::bad(&error_words(&e)),
        },
    );
}

fn open_note(id: i64) {
    let Some(n) = with(|s| s.notes.iter().find(|n| n.i("id") == Some(id)).cloned()) else { return };
    let thread = n.at("thread").i("id").unwrap_or(0);
    let activity = n.i("activity_id").unwrap_or(0);
    let media = n.at("media").i("id").unwrap_or(0);
    let user = n.at("user").s("name").to_string();
    if activity > 0 {
        open_post(activity);
    } else if thread > 0 {
        open_topic(thread);
    } else if media > 0 {
        nav::go(&format!("title:{media}"));
    } else if !user.is_empty() {
        nav::go(&format!("user:{user}"));
    }
}

/// A link in a post or a comment: the app's own pages, a post or a thread
/// opened here, a video in the player, the rest in the browser.
pub(super) fn link(l: &str) {
    if l == "spoilers:" {
        with(|s| s.spoilers = true);
        fill_reader();
        return;
    }
    if let Some(id) = l.strip_prefix("video:") {
        crate::player::open_video(id, None);
        return;
    }
    if l.starts_with("https://") || l.starts_with("http://") {
        if let Some((kind, id)) = anilist_page(l) {
            match kind {
                "activity" => return open_post(id),
                "thread" => return open_topic(id),
                _ => {}
            }
        }
        actions::open_web(l);
        return;
    }
    if !l.is_empty() {
        nav::go(l);
    }
}

/// A post or a thread on AniList, from its address.
fn anilist_page(url: &str) -> Option<(&'static str, i64)> {
    let rest = url.split_once("://")?.1;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let path = rest.strip_prefix("anilist.co/")?;
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["activity", id, ..] => id.parse().ok().map(|id| ("activity", id)),
        ["forum", "thread", id, ..] => id.parse().ok().map(|id| ("thread", id)),
        _ => None,
    }
}

/// The account was linked or unlinked: start again.
pub fn account_changed() {
    close_reader();
    with(|s| {
        s.account_epoch += 1;
        s.token += 1;
        s.active_key.clear();
        s.loaded_at = 0;
        s.me_loaded = false;
        s.posts.clear();
        s.notes.clear();
        s.topics.clear();
        s.people.clear();
        s.circle.clear();
        s.followers_count = 0;
        s.following_count = 0;
        s.unread_at = 0;
        s.unread = 0;
        s.more = false;
    });
    let s = so();
    s.set_me(Default::default());
    s.set_loading(false);
    s.set_loading_more(false);
    s.set_error("".into());
    s.set_unread(0);
    fill_me();
    build_list();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn social_errors_distinguish_auth_provider_limits_and_network_failures() {
        let limit = "AniList is temporarily limiting requests (HTTP 429).";
        assert_eq!(error_words(limit), limit);
        assert!(error_words("AniList needs you to reconnect in Settings.").contains("Link it"));
        assert!(!error_words("Could not generate a response").contains("429"));
        assert!(!error_words("Too many redirects").contains("429"));
    }

    #[test]
    fn circle_and_everyone_do_not_share_a_feed() {
        let mut state = So { view: "circle".into(), page: 1, ..Default::default() };
        let key = list_key(&state);
        state.active_key = key.clone();
        assert!(state.accepts_retry(0));
        assert!(!state.accepts_retry(1));
        assert!(path_for(&state).contains("following=1"));
        state.view = "everyone".into();
        assert_ne!(key, list_key(&state));
        assert!(!state.accepts_retry(0));
        assert!(path_for(&state).contains("kind=talk"));
        assert!(!path_for(&state).contains("following="));
    }

    #[test]
    fn list_steps_in_words() {
        assert_eq!(action_of(&json!({"status": "watched episode", "progress": "10"})), "watched episode 10 of");
        assert_eq!(action_of(&json!({"status": "watched episode", "progress": "1 - 3"})), "watched episodes 1 - 3 of");
        assert_eq!(action_of(&json!({"status": "completed", "progress": null})), "completed");
    }

    #[test]
    fn anilist_pages_open_here() {
        assert_eq!(anilist_page("https://anilist.co/activity/1223180120"), Some(("activity", 1223180120)));
        assert_eq!(anilist_page("https://anilist.co/forum/thread/73094/comment/1"), Some(("thread", 73094)));
        assert_eq!(anilist_page("https://anilist.co/anime/1"), None);
    }

    #[test]
    fn comments_lie_flat_in_reading_order() {
        let c = json!({"id": 1, "user": {"name": "a"}, "children": [
            {"id": 2, "user": {"name": "b"}, "children": [{"id": 3, "user": {"name": "c"}, "children": []}]},
            {"id": 4, "user": {"name": "d"}, "children": []}
        ]});
        let mut out = Vec::new();
        flatten(&c, 0, "", &mut out);
        let ids: Vec<(i64, i64, String)> = out.iter().map(|r| (r.i("id").unwrap(), r.i("depth").unwrap(), r.s("to").to_string())).collect();
        assert_eq!(ids, vec![(1, 0, "".into()), (2, 1, "a".into()), (3, 2, "b".into()), (4, 1, "a".into())]);
    }
}

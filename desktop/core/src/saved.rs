//! Saved: everything you kept, from any room, on one quiet table.
//!
//! Down the left, an index in the order you kept things, under the stretch of
//! time you kept them in (in Done, the time you finished them). On the right,
//! the one you're on, large: its picture, a label of what's known about it,
//! your note, and what you can do with it. The keys walk one entry at a time
//! and a lamp in the index glides after them; marking one done takes it off
//! the list and leaves you on the next.
//!
//! The backend keeps everything: `GET /saved`, `PATCH /saved/<id>` for the note
//! and the done mark, `DELETE` with an Undo that posts the whole entry back,
//! note, done mark and date included. Bookmarks pressed in other rooms reach
//! this page through `changed`.

use crate::api::{Get, api, seg};
use crate::images::{self, Size};
use crate::{Choice, Saved, SavedEntry, SavedFact, SavedLine, actions, fmt, nav, player, pool, shell, store, toast, ui};
use chrono::{Datelike, Local, TimeZone};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The index's lines, in pixels: a heading, and an entry.
const HEAD: f32 = 44.0;
const ROW: f32 = 60.0;
/// A note is sent once you've stopped typing for this long.
const NOTE_REST: Duration = Duration::from_millis(900);
/// What PageDown / PageUp skip.
const PAGE: i32 = 6;

#[derive(Default)]
struct Data {
    /// As the backend keeps them.
    items: Vec<Value>,
    loaded: bool,
    token: u64,
    state: String,
    family: String,
    oldest: bool,
    query: String,
    /// The entry you're on, and the entries shown, top to bottom.
    chosen: String,
    order: Vec<String>,
    tops: HashMap<String, f32>,
    /// The note box writes on this entry; a note not yet sent.
    note_for: String,
    note_pending: Option<(String, String)>,
    /// The first `d` of `dd`.
    pending_d: Option<Instant>,
    /// The families the tabs offer, for `f` to step through.
    tabs: Vec<String>,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data { state: "todo".into(), ..Default::default() });
    static NOTE_TIMER: slint::Timer = slint::Timer::default();
}

fn sv() -> Saved<'static> {
    ui().global::<Saved>()
}

fn with<T>(f: impl FnOnce(&mut Data) -> T) -> T {
    D.with(|d| f(&mut d.borrow_mut()))
}

// ── what a kept thing is ────────────────────────────────────────────────────

/// The kinds the web's Saved knows (saveable.js), and an anime episode, which
/// the player here can keep.
const KINDS: [&str; 29] = [
    "video", "moment", "playlist", "ytchannel", "anime", "episode", "character", "staff", "studio", "thread", "story", "post", "subreddit", "repo",
    "release", "pull", "issue", "commit", "ghuser", "event", "file", "article", "podcast", "doc", "page", "link", "film", "series", "book",
];

fn kind_of(item: &Value) -> &'static str {
    let extra = item.at("extra");
    let k = extra.s("kind");
    if let Some(k) = KINDS.iter().find(|x| **x == k) {
        return k;
    }
    match item.s("platform") {
        "youtube" => "video",
        "reddit" => "post",
        "hackernews" => "story",
        "anime" if extra.i("episode").is_some() => "episode",
        "github" => match extra.s("type") {
            "release" => "release",
            "event" => "event",
            "user" => "ghuser",
            "pull" => "pull",
            "issue" => "issue",
            "commit" => "commit",
            _ => "repo",
        },
        _ => "link",
    }
}

/// The three families the page sorts by: what plays, the anime, and the rest.
fn family_of(kind: &str) -> &'static str {
    match kind {
        "video" | "moment" | "playlist" | "ytchannel" | "film" | "series" => "videos",
        "anime" | "episode" | "character" | "staff" | "studio" | "thread" => "anime",
        _ => "elsewhere",
    }
}

/// The kind in a word, for the index.
fn one_of(kind: &str) -> &'static str {
    match kind {
        "video" => "Video",
        "moment" => "Moment",
        "playlist" => "Playlist",
        "ytchannel" => "Channel",
        "anime" => "Anime",
        "episode" => "Episode",
        "character" => "Character",
        "staff" => "Person",
        "studio" => "Studio",
        "thread" => "Thread",
        "story" => "Story",
        "post" => "Post",
        "subreddit" => "Subreddit",
        "repo" => "Repository",
        "release" => "Release",
        "pull" => "Pull request",
        "issue" => "Issue",
        "commit" => "Commit",
        "ghuser" => "Person",
        "event" => "Activity",
        "file" => "File",
        "article" => "Article",
        "podcast" => "Episode",
        "doc" => "Manual",
        "page" => "Page",
        "film" => "Film",
        "series" => "Series",
        "book" => "Book",
        _ => "Link",
    }
}

/// The kind as the table's kicker says it.
fn kicker_of(kind: &str) -> &'static str {
    match kind {
        "video" => "A VIDEO",
        "moment" => "A MOMENT IN A VIDEO",
        "playlist" => "A PLAYLIST",
        "ytchannel" => "A CHANNEL",
        "anime" => "AN ANIME",
        "episode" => "AN EPISODE",
        "character" => "A CHARACTER",
        "staff" => "A PERSON IN ANIME",
        "studio" => "A STUDIO",
        "thread" => "A FORUM THREAD",
        "story" => "A STORY ON HACKER NEWS",
        "post" => "A POST ON REDDIT",
        "subreddit" => "A SUBREDDIT",
        "repo" => "A REPOSITORY",
        "release" => "A RELEASE",
        "pull" => "A PULL REQUEST",
        "issue" => "AN ISSUE",
        "commit" => "A COMMIT",
        "ghuser" => "SOMEONE ON GITHUB",
        "event" => "ON GITHUB",
        "file" => "A FILE",
        "article" => "AN ARTICLE",
        "podcast" => "A PODCAST EPISODE",
        "doc" => "A MANUAL",
        "page" => "A PAGE IN TUBCAL",
        "film" => "A FILM",
        "series" => "A SERIES",
        "book" => "A BOOK",
        _ => "A LINK",
    }
}

fn is_done(item: &Value) -> bool {
    item.i("done_at").is_some_and(|t| t > 0)
}

fn kept_at(item: &Value) -> i64 {
    item.i("saved_at").unwrap_or(0)
}

fn anilist_id(item: &Value) -> i64 {
    let extra = item.at("extra");
    extra.i("anilist_id").or_else(|| item.s("id").rsplit(':').next().and_then(|n| n.parse().ok())).unwrap_or(0)
}

/// A web address the entry carries, if any.
fn web_url(item: &Value) -> Option<String> {
    let u = item.s("url");
    (u.starts_with("https://") || u.starts_with("http://")).then(|| u.to_string())
}

fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

/// What a picture of it looks like: wide (a still), poster (a cover or a
/// portrait), round (a face), or letter (no picture: a letter stands in).
fn shape_of(kind: &str, item: &Value) -> &'static str {
    let thumb = item.s("thumbnail");
    if thumb.is_empty() && !matches!(kind, "video" | "moment") {
        return "letter";
    }
    match kind {
        "anime" | "character" | "staff" | "film" | "series" | "book" => "poster",
        "episode" => {
            if thumb == item.at("extra").s("cover") {
                "poster"
            } else {
                "wide"
            }
        }
        "ytchannel" | "ghuser" => "round",
        _ => "wide",
    }
}

/// The letter that stands in for a picture: the first of the site's name, or
/// of the title.
fn letter_of(item: &Value) -> String {
    let words = match kind_of(item) {
        "story" | "article" | "doc" | "link" => {
            let h = item.at("extra").s("domain").to_string();
            if h.is_empty() { web_url(item).map(|u| host_of(&u)).unwrap_or_default() } else { h }
        }
        "subreddit" => item.at("extra").s("subreddit").to_string(),
        _ => String::new(),
    };
    let from = if words.is_empty() { item.s("title").to_string() } else { words };
    from.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "·".into())
}

/// The second line in the index: the kind, and where it's from.
fn sub_of(item: &Value, kind: &str) -> String {
    let extra = item.at("extra");
    let from = match kind {
        "moment" => format!("at {}", fmt::length(extra.f("t").unwrap_or(0.0)).trim_start_matches("0:")),
        "story" if !extra.s("domain").is_empty() => extra.s("domain").to_string(),
        "episode" => extra.s("show").to_string(),
        _ => {
            let s = if item.s("source").is_empty() { item.s("author") } else { item.s("source") };
            if s.is_empty() { web_url(item).map(|u| host_of(&u)).unwrap_or_default() } else { s.to_string() }
        }
    };
    if from.is_empty() { one_of(kind).to_string() } else { format!("{} · {}", one_of(kind), from) }
}

/// The video a moment is in, or the entry itself for a video, ready for the
/// player (without what only Saved keeps: the note, the dates).
fn playable(item: &Value) -> Value {
    let mut v = if kind_of(item) == "moment" {
        let inner = item.at("extra").at("video");
        if inner.is_object() && !inner.s("id").is_empty() { inner.clone() } else { item.clone() }
    } else {
        item.clone()
    };
    if let Some(o) = v.as_object_mut() {
        o.remove("note");
        o.remove("done_at");
        o.remove("saved_at");
    }
    if kind_of(item) == "moment" && v.s("id").starts_with("moment:") {
        // an older moment without its video: make one from what it has
        let vid = item.s("id").trim_start_matches("moment:").split('@').next().unwrap_or("").trim_start_matches("yt:").to_string();
        v["id"] = json!(format!("yt:{vid}"));
        v["extra"] = json!({ "video_id": vid });
    }
    v
}

fn video_id_of(item: &Value) -> String {
    store::video_id(&playable(item))
}

// ── words for times ─────────────────────────────────────────────────────────

/// "Thursday 3 December", with the year when it isn't this one, and the time.
fn day_words(t: i64, clock: bool) -> String {
    let Some(dt) = Local.timestamp_opt(t, 0).single() else { return String::new() };
    let mut s = dt.format("%A %-d %B").to_string();
    if dt.year() != Local::now().year() {
        s.push_str(&dt.format(" %Y").to_string());
    }
    if clock {
        s.push_str(&dt.format(", %H:%M").to_string());
    }
    s
}

/// The heading an entry kept (or done) at `t` sits under.
fn stretch_of(t: i64) -> String {
    if t <= 0 {
        return "Long ago".into();
    }
    let Some(dt) = Local.timestamp_opt(t, 0).single() else { return "Long ago".into() };
    let today = Local::now().date_naive();
    let days = (today - dt.date_naive()).num_days();
    if days <= 0 {
        "Today".into()
    } else if days == 1 {
        "Yesterday".into()
    } else if days < 7 {
        "This week".into()
    } else if days < 14 {
        "Last week".into()
    } else if dt.year() == today.year() && dt.month() == today.month() {
        format!("Earlier in {}", dt.format("%B"))
    } else if dt.year() == today.year() {
        dt.format("%B").to_string()
    } else {
        dt.format("%B %Y").to_string()
    }
}

// ── starting ────────────────────────────────────────────────────────────────

pub fn init() {
    let s = sv();
    s.set_states(ModelRc::new(VecModel::from(Vec::<Choice>::new())));
    s.on_choose(|id| choose(&id, false));
    s.on_step(|n| step(n));
    s.on_open(open);
    s.on_open_channel(|| {
        let ch = sv().get_chosen().channel_id.to_string();
        if !ch.is_empty() {
            nav::go(&format!("channel:{ch}"));
        }
    });
    s.on_toggle_done(toggle_done);
    s.on_remove(remove);
    s.on_queue(queue);
    s.on_copy_link(copy_link);
    s.on_open_web(open_web);
    s.on_note_edited(|t| note_edited(t.to_string()));
    s.on_done_writing(|| {
        flush_note();
        ui().invoke_take_keys();
    });
    s.on_set_state(|k| set_state(&k));
    s.on_set_family(|k| {
        with(|d| d.family = if k == "everything" { String::new() } else { k.to_string() });
        build();
    });
    s.on_toggle_order(|| {
        let oldest = with(|d| {
            d.oldest = !d.oldest;
            d.oldest
        });
        crate::local::set("saved_oldest", json!(oldest));
        build();
        toast::say(if oldest { "The oldest first" } else { "The newest first" });
    });
    s.on_search(|q| {
        with(|d| d.query = q.trim().to_lowercase());
        build();
    });
    s.on_show_all(|| {
        with(|d| {
            d.family.clear();
            d.query.clear();
            d.state = "all".into();
        });
        sv().set_query("".into());
        build();
    });
    s.on_refresh(|| load(true));
    if let Some(on) = crate::local::get("saved_oldest").as_bool() {
        with(|d| d.oldest = on);
    }
    if let Some(st) = crate::local::get("saved_state").as_str().filter(|s| ["todo", "done", "all"].contains(s)) {
        with(|d| d.state = st.to_string());
    }
}

/// The page came up: read Saved again (it's this computer's own database, so
/// it's quick), keeping what's shown until the answer is in.
pub fn show(_again: bool) {
    let loaded = with(|d| d.loaded);
    if loaded {
        build();
    }
    load(loaded);
}

fn load(quiet: bool) {
    let token = with(|d| {
        d.token += 1;
        d.token
    });
    if !quiet {
        sv().set_loading(true);
    }
    pool::bg(
        || api().get("/saved"),
        move |res| {
            if with(|d| d.token) != token {
                return;
            }
            sv().set_loading(false);
            match res {
                Ok(v) => {
                    let items = v.list("items").to_vec();
                    with(|d| {
                        d.items = items;
                        d.loaded = true;
                    });
                    sv().set_error("".into());
                    build();
                }
                Err(e) => {
                    if with(|d| d.loaded) {
                        toast::bad(&e);
                    } else {
                        sv().set_error(e.into());
                    }
                }
            }
        },
    );
}

/// Something was saved or taken off somewhere else in the app.
pub fn changed(_id: &str) {
    if nav::current() == "saved" {
        load(true);
    } else {
        with(|d| d.loaded = false);
    }
}

// ── the index ───────────────────────────────────────────────────────────────

fn when_of(item: &Value, state: &str) -> i64 {
    if state == "done" { item.i("done_at").unwrap_or_else(|| kept_at(item)) } else { kept_at(item) }
}

fn matches(item: &Value, words: &[&str]) -> bool {
    if words.is_empty() {
        return true;
    }
    let kind = kind_of(item);
    let hay = format!(
        "{} {} {} {} {} {}",
        item.s("title"),
        item.s("source"),
        item.s("author"),
        item.s("note"),
        one_of(kind),
        item.at("extra").s("native"),
    )
    .to_lowercase();
    words.iter().all(|w| hay.contains(w))
}

fn set_thumb(l: &mut SavedLine, url: &str, img: &Image) -> bool {
    if l.thumb_url == url {
        l.thumb = img.clone();
        true
    } else {
        false
    }
}

/// The small picture an index line shows.
fn row_thumb(item: &Value, shape: &str) -> String {
    match shape {
        "letter" => String::new(),
        _ => {
            let t = if kind_of(item) == "moment" && item.s("thumbnail").is_empty() {
                item.at("extra").at("video").s("thumbnail").to_string()
            } else {
                item.s("thumbnail").to_string()
            };
            store::tile_thumb(&t)
        }
    }
}

/// Lay the index out again from what's kept and what's chosen.
fn build() {
    let (state, family, oldest, query) = with(|d| (d.state.clone(), d.family.clone(), d.oldest, d.query.clone()));
    let words: Vec<&str> = query.split_whitespace().collect();

    let (rows, order, tops, total, todo, done, fam_counts, fam_here, fam_kept, height) = with(|d| {
        let total = d.items.len() as i32;
        // anything kept in the family chosen, done or not
        let fam_kept = d.items.iter().any(|i| family.is_empty() || family_of(kind_of(i)) == family);
        let done = d.items.iter().filter(|i| is_done(i)).count() as i32;
        let in_state = |i: &&Value| match state.as_str() {
            "todo" => !is_done(i),
            "done" => is_done(i),
            _ => true,
        };
        // the families' counts, under the state you're looking at; which
        // families there are follows everything kept, so the tabs stay put
        // as you search and as things get done
        let mut fam_counts: HashMap<&'static str, i32> = HashMap::new();
        let mut fam_here: Vec<&'static str> = Vec::new();
        for i in d.items.iter() {
            let f = family_of(kind_of(i));
            if !fam_here.contains(&f) {
                fam_here.push(f);
            }
            if in_state(&i) && matches(i, &words) {
                *fam_counts.entry(f).or_default() += 1;
            }
        }
        let mut shown: Vec<&Value> = d
            .items
            .iter()
            .filter(in_state)
            .filter(|i| family.is_empty() || family_of(kind_of(i)) == family)
            .filter(|i| matches(i, &words))
            .collect();
        shown.sort_by_key(|i| when_of(i, &state));
        if !oldest {
            shown.reverse();
        }
        let mut rows = Vec::new();
        let mut order = Vec::new();
        let mut tops = HashMap::new();
        let mut y = 0.0f32;
        let mut i = 0;
        while i < shown.len() {
            let label = stretch_of(when_of(shown[i], &state));
            let mut j = i;
            while j < shown.len() && stretch_of(when_of(shown[j], &state)) == label {
                j += 1;
            }
            rows.push(SavedLine { head: true, label: label.into(), count: (j - i).to_string().into(), y, ..Default::default() });
            y += HEAD;
            for item in &shown[i..j] {
                let kind = kind_of(item);
                let shape = shape_of(kind, item);
                let id = item.s("id").to_string();
                let thumb = row_thumb(item, shape);
                let progress = if matches!(kind, "video" | "episode") { store::ratio(&playable(item).s("id").to_string()) as f32 } else { 0.0 };
                tops.insert(id.clone(), y);
                rows.push(SavedLine {
                    head: false,
                    id: id.as_str().into(),
                    title: item.s("title").into(),
                    sub: sub_of(item, kind).into(),
                    shape: shape.into(),
                    letter: letter_of(item).into(),
                    thumb: images::get(&thumb, Size::Thumb),
                    thumb_url: thumb.into(),
                    done: is_done(item),
                    noted: !item.s("note").trim().is_empty(),
                    progress,
                    y,
                    ..Default::default()
                });
                order.push(id);
                y += ROW;
            }
            i = j;
        }
        (rows, order, tops, total, total - done, done, fam_counts, fam_here, fam_kept, y)
    });

    let s = sv();
    s.set_total(total);
    s.set_todo(todo);
    s.set_done(done);
    s.set_state(state.as_str().into());
    s.set_states(ModelRc::new(VecModel::from(vec![
        Choice { key: "todo".into(), label: "To do".into(), note: todo.to_string().into(), ..Default::default() },
        Choice { key: "done".into(), label: "Done".into(), note: done.to_string().into(), ..Default::default() },
        Choice { key: "all".into(), label: "All".into(), note: total.to_string().into(), ..Default::default() },
    ])));
    // the families, when there's more than one to choose between
    let fams = if fam_here.len() > 1 || !family.is_empty() {
        let all: i32 = fam_counts.values().sum();
        let mut v = vec![Choice { key: "everything".into(), label: "Everything".into(), note: all.to_string().into(), ..Default::default() }];
        for (k, l) in [("videos", "Videos"), ("anime", "Anime"), ("elsewhere", "Elsewhere")] {
            let n = fam_counts.get(k).copied().unwrap_or(0);
            if fam_here.contains(&k) || family == k {
                v.push(Choice { key: k.into(), label: l.into(), note: n.to_string().into(), ..Default::default() });
            }
        }
        v
    } else {
        Vec::new()
    };
    with(|d| d.tabs = fams.iter().map(|c| c.key.to_string()).collect());
    s.set_families(ModelRc::new(VecModel::from(fams)));
    s.set_family(if family.is_empty() { "everything".into() } else { family.as_str().into() });
    s.set_oldest(oldest);
    s.set_empty(
        if total == 0 {
            "nothing"
        } else if !order.is_empty() {
            ""
        } else if state == "todo" && words.is_empty() && fam_kept {
            // nothing left to do here, of everything or of the family chosen
            "all-done"
        } else {
            "filtered"
        }
        .into(),
    );

    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_thumb);
    s.set_lines(ModelRc::from(m));
    s.set_list_height(height);

    // stay on the one you were on; if it's gone (done, removed, filtered out),
    // the one now in its place
    let (prev_order, chosen) = with(|d| (std::mem::replace(&mut d.order, order.clone()), d.chosen.clone()));
    with(|d| d.tops = tops);
    let next = if order.iter().any(|i| *i == chosen) {
        chosen
    } else {
        let at = prev_order.iter().position(|i| *i == chosen);
        match at {
            // the first of those after it that's still here, else the one before
            Some(p) => prev_order[p + 1..]
                .iter()
                .find(|i| order.contains(i))
                .or_else(|| prev_order[..p].iter().rev().find(|i| order.contains(i)))
                .cloned()
                .or_else(|| order.first().cloned())
                .unwrap_or_default(),
            None => order.first().cloned().unwrap_or_default(),
        }
    };
    choose(&next, true);
}

// ── the one you're on ───────────────────────────────────────────────────────

fn chosen_item() -> Option<Value> {
    with(|d| {
        let id = d.chosen.clone();
        d.items.iter().find(|i| i.s("id") == id).cloned()
    })
}

fn choose(id: &str, by_key: bool) {
    let changed = with(|d| d.chosen != id);
    if changed {
        flush_note();
    }
    with(|d| d.chosen = id.to_string());
    let s = sv();
    s.set_by_key(by_key);
    let Some(item) = chosen_item() else {
        s.set_has_chosen(false);
        s.set_place("".into());
        s.set_next_title("".into());
        s.set_prev_title("".into());
        return;
    };
    let (at, n, next, prev, top) = with(|d| {
        let at = d.order.iter().position(|i| i == id).unwrap_or(0);
        let title = |k: &str| d.items.iter().find(|i| i.s("id") == k).map(|i| i.s("title").to_string()).unwrap_or_default();
        let next = d.order.get(at + 1).map(|k| title(k)).unwrap_or_default();
        let prev = if at > 0 { d.order.get(at - 1).map(|k| title(k)).unwrap_or_default() } else { String::new() };
        (at, d.order.len(), next, prev, d.tops.get(id).copied().unwrap_or(0.0))
    });
    s.set_has_chosen(true);
    s.set_at_y(top);
    s.set_place(format!("{} of {}", at + 1, n).into());
    s.set_next_title(next.into());
    s.set_prev_title(prev.into());
    let mut e = entry(&item);
    // pictures already here are shown at once; the rest come by `fill_pictures`
    let old = s.get_chosen();
    if !changed && old.id == e.id {
        if old.picture_url == e.picture_url {
            e.picture = old.picture.clone();
        }
        if old.face_url == e.face_url {
            e.face = old.face.clone();
        }
    }
    s.set_chosen(e);
    if changed {
        s.set_chosen_tick(s.get_chosen_tick().wrapping_add(1));
        with(|d| d.note_for = id.to_string());
        s.set_note(item.s("note").into());
        s.set_note_state("".into());
    }
    fill_pictures(&item);
}

/// Put a picture on the table when it comes, if that entry is still there.
fn on_table(id: String, face: bool) -> impl Fn(Image) + 'static {
    move |img: Image| {
        let s = sv();
        let mut e = s.get_chosen();
        if e.id != id.as_str() {
            return;
        }
        if face {
            e.face = img;
        } else {
            e.picture = img;
        }
        s.set_chosen(e);
    }
}

fn fill_pictures(item: &Value) {
    let e = sv().get_chosen();
    let id = e.id.to_string();
    if e.picture.size().width == 0 && !e.picture_url.is_empty() {
        let main = e.picture_url.to_string();
        let fallback = {
            let p = playable(item);
            let t = p.s("thumbnail").to_string();
            if t.is_empty() { item.s("thumbnail").to_string() } else { t }
        };
        let size = if e.shape == "wide" { Size::Large } else { Size::Thumb };
        if main != fallback && !fallback.is_empty() {
            let (id2, fb) = (id.clone(), fallback.clone());
            images::when_or(&main, size, on_table(id.clone(), false), move || {
                images::when(&fb, Size::Thumb, on_table(id2, false));
            });
        } else {
            images::when(&main, size, on_table(id.clone(), false));
        }
    }
    if e.face.size().width == 0 && !e.face_url.is_empty() {
        images::when(&e.face_url, Size::Face, on_table(id, true));
    }
}

fn fact(label: &str, value: impl Into<String>) -> Option<SavedFact> {
    let v = value.into();
    (!v.trim().is_empty()).then(|| SavedFact { label: label.into(), value: v.into() })
}

/// Plain words from what a platform sent (some of it is HTML).
fn plain(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    let words: Vec<&str> = out.split_whitespace().collect();
    let mut joined = words.join(" ");
    if joined.chars().count() > max {
        joined = joined.chars().take(max).collect::<String>();
        if let Some(cut) = joined.rfind(' ') {
            joined.truncate(cut);
        }
        joined.push('…');
    }
    joined
}

fn entry(item: &Value) -> SavedEntry {
    let kind = kind_of(item);
    let extra = item.at("extra");
    let shape = shape_of(kind, item);
    let id = item.s("id").to_string();
    let source = match kind {
        "episode" => extra.s("show").to_string(),
        _ => {
            if item.s("source").is_empty() { item.s("author").to_string() } else { item.s("source").to_string() }
        }
    };
    let web = web_url(item);
    let mut facts: Vec<Option<SavedFact>> = Vec::new();
    let mut open_label = String::from("Open in the browser");
    let mut open_icon = "web";
    let mut web_label = String::new();
    let mut can_queue = false;
    let mut progress = 0.0f32;
    let mut length = String::new();
    let mut at = String::new();
    let mut picture_url = match shape {
        "letter" => String::new(),
        _ => item.s("thumbnail").to_string(),
    };
    let mut channel_id = String::new();
    let mut face_url = String::new();
    // AniList's larger copy, for the table (the index keeps the small one)
    if matches!(kind, "anime" | "character" | "staff") {
        for size in ["cover", "character", "staff"] {
            picture_url = picture_url.replace(&format!("/{size}/medium/"), &format!("/{size}/large/"));
        }
    }

    match kind {
        "video" | "moment" | "episode" => {
            let p = playable(item);
            let pid = p.s("id").to_string();
            let pex = p.at("extra");
            let dur = pex.f("length_seconds").or_else(|| pex.f("duration").map(|m| if kind == "episode" { m * 60.0 } else { m })).or_else(|| store::progress(&pid).map(|x| x.1).filter(|d| *d > 1.0));
            length = dur.map(fmt::length).unwrap_or_default();
            progress = store::ratio(&pid) as f32;
            if kind != "episode" {
                channel_id = pex.s("channel_id").to_string();
                face_url = store::sub_for(&channel_id).map(|s| s.s("thumbnail").to_string()).unwrap_or_default();
                let vid = store::video_id(&p);
                if !vid.is_empty() {
                    picture_url = format!("https://i.ytimg.com/vi/{vid}/maxresdefault.jpg");
                    web_label = "On YouTube".into();
                }
                if kind == "moment" && item.s("thumbnail").is_empty() {
                    // the still comes from the video
                    if vid.is_empty() {
                        picture_url = p.s("thumbnail").to_string();
                    }
                }
            } else {
                web_label = "On AniList".into();
            }
            if kind == "moment" {
                let t = extra.f("t").unwrap_or(0.0);
                at = fmt::length(t.max(0.0)).trim_start_matches("0:").to_string();
                if at.is_empty() {
                    at = "0:00".into();
                }
                open_label = format!("Play from {at}");
                facts.push(fact("At", at.clone()));
            } else {
                open_label = match store::progress(&pid) {
                    Some((pos, d)) if d > 0.0 && pos / d >= store::COMPLETE => "Play again".into(),
                    Some((pos, d)) if d > 0.0 && pos >= 5.0 => format!("Resume at {}", fmt::length(pos)),
                    _ => "Play".into(),
                };
                can_queue = kind == "video";
            }
            open_icon = "play";
            if kind == "episode" {
                facts.push(fact("Episode", extra.i("episode").map(|n| n.to_string()).unwrap_or_default()));
                facts.push(fact("Called", extra.s("episode_title")));
            }
            facts.push(fact("Came out", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
            facts.push(fact("Length", length.clone()));
            if let Some((pos, d)) = store::progress(&pid).filter(|(_, d)| *d > 0.0) {
                let words = if pos / d >= store::COMPLETE { "All of it".to_string() } else { format!("Up to {} of {}", fmt::length(pos), fmt::length(d)) };
                facts.push(fact("Watched", words));
            }
            facts.push(fact("Views", pex.i("view_count").filter(|n| *n > 0).map(fmt::grouped).unwrap_or_default()));
        }
        "playlist" => {
            open_label = "Open the playlist".into();
            open_icon = "open";
            web_label = "On YouTube".into();
            facts.push(fact("By", item.s("source").split(" · ").next().unwrap_or("")));
            facts.push(fact("Videos", item.s("source").split(" · ").find(|s| s.ends_with("videos")).map(|s| s.trim_end_matches(" videos")).unwrap_or("")));
        }
        "ytchannel" => {
            open_label = "Open the channel".into();
            open_icon = "open";
            web_label = "On YouTube".into();
            let followed = store::sub_for(extra.s("channel_id")).is_some();
            facts.push(fact("Following", if followed { "Yes" } else { "Not yet" }));
        }
        "anime" => {
            open_label = "Open the title".into();
            open_icon = "open";
            web_label = "On AniList".into();
            facts.push(fact("Made as", item.s("source")));
            facts.push(fact("Episodes", extra.i("episodes").filter(|n| *n > 0).map(|n| n.to_string()).unwrap_or_default()));
        }
        "character" | "staff" | "studio" => {
            open_label = match kind {
                "character" => "Open the character",
                "staff" => "Open their page",
                _ => "Open the studio",
            }
            .into();
            open_icon = "open";
            web_label = "On AniList".into();
            if kind != "studio" {
                facts.push(fact(if kind == "character" { "From" } else { "Work" }, item.s("source")));
            }
        }
        "thread" => {
            open_label = "Read the thread".into();
            open_icon = "read";
            web_label = "On AniList".into();
            facts.push(fact("Started by", item.s("source").trim_start_matches("by ")));
            facts.push(fact("Replies", item.i("comments_count").map(fmt::grouped).unwrap_or_default()));
            facts.push(fact("Started", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
        }
        "story" => {
            open_label = "Read the story".into();
            web_label = "The discussion".into();
            facts.push(fact("Site", extra.s("domain")));
            facts.push(fact("Points", item.i("score").map(fmt::grouped).unwrap_or_default()));
            facts.push(fact("Comments", item.i("comments_count").map(fmt::grouped).unwrap_or_default()));
            facts.push(fact("Posted", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
        }
        "post" => {
            open_label = "Open on Reddit".into();
            facts.push(fact("In", item.s("source")));
            facts.push(fact("By", item.s("author")));
            facts.push(fact("Points", item.i("score").map(fmt::grouped).unwrap_or_default()));
            facts.push(fact("Comments", item.i("comments_count").map(fmt::grouped).unwrap_or_default()));
            facts.push(fact("Posted", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
        }
        "subreddit" => open_label = "Open on Reddit".into(),
        "repo" | "release" | "pull" | "issue" | "commit" | "ghuser" | "event" => {
            open_label = "Open on GitHub".into();
            facts.push(fact("Where", item.s("source")));
            facts.push(fact("When", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
        }
        "podcast" => {
            open_label = "Open the episode".into();
            facts.push(fact("Show", item.s("source")));
            facts.push(fact("Length", extra.f("duration").map(fmt::length).unwrap_or_default()));
            facts.push(fact("Out", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
        }
        "file" => {
            open_label = "Open in the editor".into();
            facts.push(fact("Folder", item.s("source")));
        }
        "page" => open_label = "Open the page".into(),
        "book" => {
            open_label = "Open the book".into();
            open_icon = "open";
            facts.push(fact("Kind", match extra.s("book_kind") {
                "manga" => "Manga",
                "webtoon" => "Webtoon",
                "novel" => "Light novel",
                "webnovel" => "Web novel",
                _ => "",
            }.to_string()));
            facts.push(fact("Site", extra.s("site").to_string()));
        }
        "film" | "series" => {
            open_label = if kind == "film" { "Open the film" } else { "Open the series" }.into();
            open_icon = "open";
            facts.push(fact("Year", extra.s("year").to_string()));
        }
        "article" if item.s("platform") == "news" => {
            open_label = "Read it".into();
            open_icon = "open";
            facts.push(fact("Feed", item.s("source")));
            facts.push(fact("Site", web.as_deref().map(host_of).unwrap_or_default()));
            facts.push(fact("Posted", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
        }
        _ => {
            facts.push(fact("Site", web.as_deref().map(host_of).unwrap_or_default()));
            facts.push(fact("Posted", item.i("published_at").filter(|t| *t > 0).map(fmt::date).unwrap_or_default()));
        }
    }
    let kept = kept_at(item);
    facts.push(fact("Kept", if kept > 0 { day_words(kept, true) } else { String::new() }));
    let done_at = item.i("done_at").filter(|t| *t > 0);
    if let Some(t) = done_at {
        facts.push(fact("Done", day_words(t, false)));
    }

    let summary = [extra.s("description"), item.s("summary"), extra.s("selftext_preview"), extra.s("excerpt"), extra.s("body")]
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .map(|s| plain(s, 420))
        .unwrap_or_default();
    let native = match extra.get("native") {
        Some(Value::String(s)) if s != item.s("title") => s.clone(),
        _ => String::new(),
    };
    let site = match shape {
        "letter" => match kind {
            "subreddit" => "reddit.com".to_string(),
            "file" => "your workspace".to_string(),
            "studio" | "thread" | "anime" | "character" | "staff" | "episode" => "anilist.co".to_string(),
            "page" => "Tubcal".to_string(),
            _ => web.as_deref().map(host_of).unwrap_or_default(),
        },
        _ => String::new(),
    };
    let has_link = link_of(item).is_some();
    if web_label.is_empty() || other_web(item).is_none() {
        web_label.clear();
    }
    SavedEntry {
        id: id.into(),
        kind: kind.into(),
        kicker: kicker_of(kind).into(),
        title: item.s("title").into(),
        native: native.into(),
        source: source.into(),
        channel_id: channel_id.into(),
        face: if face_url.is_empty() { Image::default() } else { images::cached(&face_url).unwrap_or_default() },
        face_url: face_url.into(),
        picture: images::cached(&picture_url).unwrap_or_default(),
        picture_url: picture_url.into(),
        shape: shape.into(),
        letter: letter_of(item).into(),
        site: site.into(),
        summary: summary.into(),
        quote: plain(extra.s("quote"), 600).into(),
        at: at.into(),
        facts: ModelRc::new(VecModel::from(facts.into_iter().flatten().collect::<Vec<_>>())),
        done: done_at.is_some(),
        done_when: done_at.map(|t| format!("Done on {}", day_words(t, false))).unwrap_or_default().into(),
        progress,
        length: length.into(),
        open_label: open_label.into(),
        open_icon: open_icon.into(),
        can_queue,
        web_label: web_label.into(),
        has_link,
    }
}

// ── what you can do with it ─────────────────────────────────────────────────

/// Its page on the platform it came from, for "On YouTube" and the like.
fn other_web(item: &Value) -> Option<String> {
    let extra = item.at("extra");
    match kind_of(item) {
        "video" | "moment" => {
            let vid = video_id_of(item);
            if vid.is_empty() {
                return None;
            }
            let t = extra.f("t").filter(|t| *t > 0.0).map(|t| format!("&t={}s", t as i64)).unwrap_or_default();
            Some(format!("https://www.youtube.com/watch?v={vid}{t}"))
        }
        "playlist" | "ytchannel" => actions::web_of(item),
        "anime" | "episode" => Some(format!("https://anilist.co/anime/{}", anilist_id(item))),
        "character" => Some(format!("https://anilist.co/character/{}", anilist_id(item))),
        "staff" => Some(format!("https://anilist.co/staff/{}", anilist_id(item))),
        "studio" => Some(format!("https://anilist.co/studio/{}", anilist_id(item))),
        "thread" => Some(format!("https://anilist.co/forum/thread/{}", anilist_id(item))),
        "story" => extra.i("hn_id").map(|n| format!("https://news.ycombinator.com/item?id={n}")),
        _ => None,
    }
}

/// The address to copy: its page on the web.
fn link_of(item: &Value) -> Option<String> {
    match kind_of(item) {
        "subreddit" => Some(format!("https://www.reddit.com/r/{}", item.at("extra").s("subreddit"))),
        "story" | "post" | "repo" | "release" | "pull" | "issue" | "commit" | "ghuser" | "event" | "podcast" | "article" | "doc" | "link" => web_url(item),
        _ => other_web(item).or_else(|| web_url(item)),
    }
}

fn open() {
    if let Some(item) = chosen_item() {
        open_item(&item);
    }
}

/// What an entry is, in a word: "Video", "Article".
pub(crate) fn kind_word(item: &Value) -> &'static str {
    one_of(kind_of(item))
}

/// Open an entry where it belongs, or on the web when its room isn't here.
pub(crate) fn open_item(item: &Value) {
    let extra = item.at("extra");
    let id = anilist_id(item);
    let kind = kind_of(item);
    let room = |route: String| -> bool {
        let here = shell::of_page(route.split(':').next().unwrap_or_default()).is_some();
        if here {
            nav::go(&route);
        }
        here
    };
    let opened = match kind {
        "video" => {
            player::play(playable(item), None);
            true
        }
        "moment" => {
            player::play(playable(item), Some(extra.f("t").unwrap_or(0.0).max(0.0)));
            true
        }
        "episode" if shell::has("anime") => {
            player::play(playable(item), None);
            true
        }
        "playlist" => room(format!("playlist:{}", extra.s("playlist_id"))),
        "ytchannel" => room(format!("channel:{}", extra.s("channel_id"))),
        "anime" => room(format!("title:{id}")),
        "character" => room(format!("character:{id}")),
        "staff" => room(format!("person:{id}")),
        "studio" => room(format!("studio:{id}")),
        // a story, a film, a book, an episode: the room it came from knows how
        _ => shell::all().iter().any(|m| m.open_saved(item)),
    };
    if opened {
        return;
    }
    // its room isn't here, or it never had one
    let on_the_web = match kind {
        "subreddit" => Some(format!("https://www.reddit.com/r/{}", extra.s("subreddit"))),
        _ => web_url(item).or_else(|| other_web(item)),
    };
    match on_the_web {
        Some(u) => actions::open_web(&u),
        None => toast::say("There's no page to open."),
    }
}

fn open_web() {
    if let Some(u) = chosen_item().and_then(|i| other_web(&i)) {
        actions::open_web(&u);
    }
}

fn copy_link() {
    match chosen_item().and_then(|i| link_of(&i)) {
        Some(u) => {
            actions::copy(&u);
            toast::say("Link copied");
        }
        None => toast::say("There's no link to copy."),
    }
}

fn queue() {
    if let Some(item) = chosen_item().filter(|i| kind_of(i) == "video") {
        player::enqueue(playable(&item));
    }
}

/// Walk the list: `n` entries on (negative: back).
pub fn step(n: i32) {
    let next = with(|d| {
        if d.order.is_empty() {
            return None;
        }
        let at = d.order.iter().position(|i| *i == d.chosen).map(|p| p as i32).unwrap_or(-1);
        let to = (at + n).clamp(0, d.order.len() as i32 - 1) as usize;
        Some(d.order[to].clone())
    });
    if let Some(id) = next {
        choose(&id, true);
    }
}

fn set_state(k: &str) {
    if !["todo", "done", "all"].contains(&k) {
        return;
    }
    with(|d| d.state = k.to_string());
    crate::local::set("saved_state", json!(k));
    build();
}

/// Done, or not done after all. In To do a done one leaves the list and you
/// stay where it was, on the next.
fn set_done(id: String, done: bool, undoing: bool) {
    let before = with(|d| {
        let item = d.items.iter_mut().find(|i| i.s("id") == id)?;
        let was = item.get("done_at").cloned();
        item["done_at"] = if done { json!(fmt::now()) } else { Value::Null };
        Some(was)
    });
    let Some(before) = before else { return };
    build();
    let path = format!("/saved/{}", seg(&id));
    pool::bg(
        move || api().patch(&path, &json!({ "done": done })),
        move |res| match res {
            Ok(v) => {
                // the backend's own stamp
                with(|d| {
                    if let Some(item) = d.items.iter_mut().find(|i| i.s("id") == id) {
                        item["done_at"] = v.get("done_at").cloned().unwrap_or(Value::Null);
                    }
                });
                if !undoing {
                    let back = id.clone();
                    toast::offer(if done { "Done" } else { "Back in To do" }, "Undo", move || set_done(back, !done, true));
                }
            }
            Err(e) => {
                with(|d| {
                    if let Some(item) = d.items.iter_mut().find(|i| i.s("id") == id) {
                        item["done_at"] = before.unwrap_or(Value::Null);
                    }
                });
                build();
                toast::bad(&e);
            }
        },
    );
}

fn toggle_done() {
    if let Some(item) = chosen_item() {
        set_done(item.s("id").to_string(), !is_done(&item), false);
    }
}

/// Take it off Saved; Undo puts the whole entry back as it was.
fn remove() {
    let Some(item) = chosen_item() else { return };
    let id = item.s("id").to_string();
    flush_note();
    with(|d| d.items.retain(|i| i.s("id") != id));
    store::mark_saved(&id, false);
    others_know(&id);
    build();
    let path = format!("/saved/{}", seg(&id));
    pool::bg(
        move || api().delete(&path),
        move |res| match res {
            Ok(_) => toast::offer("Removed from Saved", "Undo", move || put_back(item)),
            Err(e) => {
                with(|d| d.items.push(item));
                store::mark_saved(&id, true);
                others_know(&id);
                build();
                toast::bad(&e);
            }
        },
    );
}

fn put_back(item: Value) {
    let id = item.s("id").to_string();
    with(|d| {
        d.items.retain(|i| i.s("id") != id);
        d.items.push(item.clone());
    });
    store::mark_saved(&id, true);
    others_know(&id);
    build();
    choose(&id, true);
    pool::bg(
        move || api().post("/saved", &json!({ "item": item })),
        move |res| match res {
            Ok(_) => toast::say("Back on Saved"),
            Err(e) => {
                toast::bad(&e);
                load(true);
            }
        },
    );
}

/// The other rooms' bookmarks follow.
fn others_know(id: &str) {
    store::refresh();
    for m in shell::all() {
        m.saved_changed(id);
    }
}

// ── the note ────────────────────────────────────────────────────────────────

fn note_edited(text: String) {
    let id = with(|d| d.note_for.clone());
    if id.is_empty() {
        return;
    }
    with(|d| d.note_pending = Some((id, text)));
    sv().set_note_state("writing".into());
    NOTE_TIMER.with(|t| t.start(slint::TimerMode::SingleShot, NOTE_REST, flush_note));
}

/// Send the note being written, if there is one.
fn flush_note() {
    NOTE_TIMER.with(|t| t.stop());
    let Some((id, text)) = with(|d| d.note_pending.take()) else { return };
    let text = text.trim().to_string();
    let same = with(|d| d.items.iter().find(|i| i.s("id") == id).map(|i| i.s("note").trim() == text));
    if same != Some(false) {
        if with(|d| d.note_for == id) {
            sv().set_note_state("".into());
        }
        return;
    }
    with(|d| {
        if let Some(item) = d.items.iter_mut().find(|i| i.s("id") == id) {
            item["note"] = json!(text);
        }
    });
    mark_noted(&id, !text.is_empty());
    let path = format!("/saved/{}", seg(&id));
    pool::bg(
        move || api().patch(&path, &json!({ "note": text })),
        move |res| {
            let here = with(|d| d.note_for == id);
            match res {
                Ok(_) => {
                    if here {
                        sv().set_note_state("kept".into());
                    }
                }
                Err(e) => {
                    if here {
                        sv().set_note_state("failed".into());
                    }
                    toast::bad(&e);
                }
            }
        },
    );
}

/// The index's note mark, without laying the list out again.
fn mark_noted(id: &str, on: bool) {
    let lines = sv().get_lines();
    for i in 0..lines.row_count() {
        if let Some(mut l) = lines.row_data(i) {
            if l.id == id {
                if l.noted != on {
                    l.noted = on;
                    lines.set_row_data(i, l);
                }
                break;
            }
        }
    }
}

// ── the keys ────────────────────────────────────────────────────────────────

pub fn first() {
    let id = with(|d| d.order.first().cloned());
    if let Some(id) = id {
        choose(&id, true);
    }
}

pub fn last() {
    let id = with(|d| d.order.last().cloned());
    if let Some(id) = id {
        choose(&id, true);
    }
}

/// A key on the Saved page. True when it was Saved's.
pub fn key(text: &str) -> bool {
    use slint::platform::Key;
    let is = |t: &str, k: Key| {
        let c: char = k.into();
        t.chars().eq(std::iter::once(c))
    };
    let dd = with(|d| d.pending_d.take()).is_some_and(|t| t.elapsed() < Duration::from_millis(900));
    match text {
        "j" => step(1),
        "k" => step(-1),
        "G" => last(),
        "o" => open(),
        "x" => toggle_done(),
        "n" | "i" => {
            let s = sv();
            s.set_focus_note(s.get_focus_note() + 1);
        }
        "a" => queue(),
        "y" => copy_link(),
        "w" => open_web(),
        "s" => sv().invoke_toggle_order(),
        "1" => set_state("todo"),
        "2" => set_state("done"),
        "3" => set_state("all"),
        // the next of the families the tabs show
        "f" => {
            let next = with(|d| {
                let at = if d.family.is_empty() { "everything" } else { d.family.as_str() };
                let i = d.tabs.iter().position(|k| k == at);
                i.and_then(|i| d.tabs.get((i + 1) % d.tabs.len()).cloned())
            });
            if let Some(next) = next {
                sv().invoke_set_family(next.into());
            }
        }
        "/" => {
            let s = sv();
            s.set_focus_search(s.get_focus_search() + 1);
        }
        "r" => load(true),
        "d" => {
            if dd {
                remove();
            } else {
                with(|d| d.pending_d = Some(Instant::now()));
            }
        }
        t if is(t, Key::DownArrow) => step(1),
        t if is(t, Key::UpArrow) => step(-1),
        t if is(t, Key::PageDown) => step(PAGE),
        t if is(t, Key::PageUp) => step(-PAGE),
        t if is(t, Key::Home) => first(),
        t if is(t, Key::End) => last(),
        t if is(t, Key::Return) => open(),
        t if is(t, Key::Delete) => remove(),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_from_older_entries() {
        assert_eq!(kind_of(&json!({ "platform": "youtube", "extra": {} })), "video");
        assert_eq!(kind_of(&json!({ "platform": "github", "extra": { "type": "pull" } })), "pull");
        assert_eq!(kind_of(&json!({ "platform": "anime", "extra": { "episode": 3 } })), "episode");
        assert_eq!(kind_of(&json!({ "platform": "anime", "extra": { "kind": "staff" } })), "staff");
        assert_eq!(kind_of(&json!({ "platform": "dev" })), "link");
    }

    #[test]
    fn plain_words() {
        assert_eq!(plain("<p>One &amp; two</p><p>three</p>", 100), "One & two three");
        assert_eq!(plain("aaa bbb ccc ddd", 9), "aaa bbb…");
    }

    #[test]
    fn a_moment_plays_its_video() {
        let m = json!({
            "id": "moment:yt:abc@75", "platform": "youtube", "title": "T", "note": "x", "saved_at": 5,
            "extra": { "kind": "moment", "t": 75, "video": { "id": "yt:abc", "platform": "youtube", "extra": { "video_id": "abc" } } },
        });
        let p = playable(&m);
        assert_eq!(p.s("id"), "yt:abc");
        assert!(p.get("note").is_none());
        assert_eq!(other_web(&m).as_deref(), Some("https://www.youtube.com/watch?v=abc&t=75s"));
        let bare = json!({ "id": "moment:yt:xyz@3", "platform": "youtube", "extra": { "kind": "moment", "t": 3 } });
        assert_eq!(playable(&bare).s("id"), "yt:xyz");
    }
}

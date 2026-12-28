//! The Videos room: Today, Latest, Live, History and search, a channel's page
//! and a playlist's. What the backend says is kept here as it came; the pages
//! are rebuilt from it whenever any part arrives or something you did changes
//! what they show.

pub mod share;
pub mod knows;

use crate::api::{Get, api, query, seg};
use crate::images::{self, Size};
use crate::{
    AddChannel, ChannelShelf, ChannelView, Day, HistoryView, Invite, Playlist, PlaylistView, Side, Stat, Video, Videos, WeekDay, fmt,
    local, nav, player, pool, store, toast, ui,
};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const QUIET_AFTER: i64 = 45 * 86400;
const PICKED_FIRST: usize = 20;
const PICKED_STEP: usize = 12;
const FEATURES: usize = 5;

#[derive(Default)]
struct Data {
    feed: Vec<Value>,
    feed_loaded: bool,
    feed_error: String,
    live: Vec<Value>,
    cont: Vec<Value>,
    discover: Vec<Value>,
    picked_n: usize,
    trending: Vec<Value>,
    reel_seed: u64,
    filter: String,
    hide_watched: bool,
    subs_loaded: bool,
    history: Vec<Value>,
    history_loaded: bool,
    search_token: u64,
    search_next: Option<String>,
    search_page: i64,
    search_items: Vec<Value>,
    channel: String,
    channel_token: u64,
    channel_items: Vec<Value>,
    channel_next: Option<String>,
    channel_about: Value,
    channel_playlists_for: String,
    playlist: String,
    playlist_items: Vec<Value>,
    playlist_meta: Value,
    // the big screen on Today pages through a few
    feature_at: usize,
    feature_id: String,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data { picked_n: PICKED_FIRST, ..Default::default() });
}

fn v() -> Videos<'static> {
    ui().global::<Videos>()
}

// ── randomness, for the reel and Shuffle ───────────────────────────────────

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7) | 1
}

fn shuffled<T: Clone>(items: &[T], mut s: u64) -> Vec<T> {
    let mut out = items.to_vec();
    for i in (1..out.len()).rev() {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        let j = (s % (i as u64 + 1)) as usize;
        out.swap(i, j);
    }
    out
}

// ── starting ────────────────────────────────────────────────────────────────

pub fn init() {
    let vs = v();
    vs.on_refresh(refresh);
    vs.on_add_channel(|| {
        let a = ui().global::<AddChannel>();
        a.set_text("".into());
        a.set_error("".into());
        a.set_busy(false);
        a.set_open(true);
    });
    vs.on_more_picked(|| {
        D.with(|d| d.borrow_mut().picked_n += PICKED_STEP);
        build_today();
    });
    vs.on_shuffle_reel(|| {
        D.with(|d| d.borrow_mut().reel_seed = seed());
        build_today();
    });
    vs.on_set_filter(|c| {
        D.with(|d| d.borrow_mut().filter = c.to_string());
        v().set_filter_channel(c);
        build_latest();
        nav::scroll_by(-1e7);
    });
    vs.on_toggle_hide_watched(|| {
        let on = D.with(|d| {
            let mut d = d.borrow_mut();
            d.hide_watched = !d.hide_watched;
            d.hide_watched
        });
        v().set_hide_watched(on);
        local::set("hide_watched", json!(on));
        build_latest();
    });
    vs.on_play_unwatched(|| {
        let items: Vec<Value> = latest_items().into_iter().filter(|i| !store::watched(i.s("id")) && live_of(i) == 0).take(50).collect();
        if items.is_empty() {
            toast::say("Nothing unwatched here.");
        } else {
            player::play_all(items);
        }
    });
    vs.on_mark_all_seen(|| {
        let filter = D.with(|d| d.borrow().filter.clone());
        if filter.is_empty() {
            local::mark_seen(None);
        } else {
            local::mark_seen(Some(&filter));
        }
        store::refresh();
        build_all();
        toast::say("Marked as seen");
    });
    vs.on_search(|q| search(q.trim()));
    vs.on_show_feature(|i| {
        D.with(|d| {
            let mut d = d.borrow_mut();
            d.feature_at = i.max(0) as usize;
            d.feature_id.clear();
        });
        build_today();
    });
    vs.on_invite(|key| match key.as_str() {
        "resume" => {
            let first = D.with(|d| d.borrow().cont.first().cloned());
            if let Some(item) = first {
                player::play(item, None);
            }
        }
        "live" => {
            let on_air = D.with(|d| d.borrow().live.iter().find(|i| live_of(i) == 1).cloned());
            match on_air {
                Some(item) => player::play(item, None),
                None => nav::go("live"),
            }
        }
        "latest" => nav::go("latest"),
        _ => nav::go("today"),
    });
    vs.on_more_results(more_results);

    let cv = ui().global::<ChannelView>();
    cv.on_set_tab(|t| {
        ui().global::<ChannelView>().set_tab(t.clone());
        if t == "playlists" {
            load_playlists();
        }
    });
    cv.on_set_sort(|s| {
        ui().global::<ChannelView>().set_sort(s);
        load_channel_videos(false);
    });
    cv.on_load_more(|| load_channel_videos(true));
    cv.on_search(|q| channel_search(q.trim()));
    cv.on_play_all(|| {
        let items = D.with(|d| d.borrow().channel_items.clone());
        player::play_all(items);
    });
    cv.on_toggle_subscribe(|| {
        let cv = ui().global::<ChannelView>();
        let id = cv.get_id().to_string();
        cv.set_busy(true);
        let name = cv.get_name().to_string();
        crate::actions::toggle_follow(&id.clone(), &name, move |now| {
            let cv = ui().global::<ChannelView>();
            cv.set_busy(false);
            if cv.get_id() == id.as_str() {
                cv.set_subscribed(now);
                cv.set_kicker(if now { "Following" } else { "YouTube channel" }.into());
            }
        });
    });
    cv.on_toggle_save(|| {
        let cv = ui().global::<ChannelView>();
        let id = cv.get_id().to_string();
        let thumb = D.with(|d| d.borrow().channel_about.s("thumbnail").to_string());
        let item = json!({
            "id": format!("ytch:{id}"),
            "platform": "youtube",
            "title": cv.get_name().as_str(),
            "url": format!("/youtube/c/{id}"),
            "thumbnail": thumb,
            "source": "YouTube channel",
            "extra": { "kind": "ytchannel", "channel_id": id },
        });
        store::remember(&item);
        crate::actions::toggle_save(&format!("ytch:{id}"));
    });

    let pv = ui().global::<PlaylistView>();
    pv.on_set_filter(|f| {
        ui().global::<PlaylistView>().set_filter(f);
        build_playlist();
    });
    pv.on_play_all(|| {
        let items = D.with(|d| d.borrow().playlist_items.clone());
        player::play_all(items);
    });
    pv.on_shuffle(|| {
        let items = D.with(|d| d.borrow().playlist_items.clone());
        player::play_all(shuffled(&items, seed()));
    });
    pv.on_toggle_save(|| {
        let (id, meta, first) = D.with(|d| {
            let d = d.borrow();
            (d.playlist.clone(), d.playlist_meta.clone(), d.playlist_items.first().map(|i| i.s("thumbnail").to_string()).unwrap_or_default())
        });
        let count = meta.i("video_count").unwrap_or(0);
        let author = meta.s("author");
        let source = if author.is_empty() { format!("{count} videos") } else { format!("{author} · {count} videos") };
        let item = json!({
            "id": format!("ytpl:{id}"),
            "platform": "youtube",
            "title": meta.s("title"),
            "url": format!("/youtube/playlist/{id}"),
            "thumbnail": first,
            "source": source,
            "extra": { "kind": "playlist", "playlist_id": id },
        });
        store::remember(&item);
        crate::actions::toggle_save(&format!("ytpl:{id}"));
    });

    let hv = ui().global::<HistoryView>();
    hv.on_set_filter(|f| {
        ui().global::<HistoryView>().set_filter(f);
        build_history();
    });
    hv.on_remove(|id| {
        let id = id.to_string();
        D.with(|d| d.borrow_mut().history.retain(|h| h.s("item_id") != id));
        build_history();
        let q = query(&[("item_id", &id)]);
        pool::bg(move || api().delete(&format!("/history{q}")), |res| {
            if let Err(e) = res {
                toast::bad(&e);
            }
        });
    });
    hv.on_clear_all(|| {
        toast::offer("Forget every video you've watched here?", "Forget", || {
            pool::bg(
                || api().delete("/history?platform=youtube"),
                |res| match res {
                    Ok(_) => {
                        D.with(|d| d.borrow_mut().history.clear());
                        build_history();
                        toast::say("History cleared");
                    }
                    Err(e) => toast::bad(&e),
                },
            );
        });
    });

    let ac = ui().global::<AddChannel>();
    ac.on_close(|| {
        ui().global::<AddChannel>().set_open(false);
        crate::take_keys();
    });
    ac.on_submit(|t| add_channel(t.trim()));

    let on = local::get("hide_watched").as_bool().unwrap_or(false);
    D.with(|d| d.borrow_mut().hide_watched = on);
    v().set_hide_watched(on);
}

/// The database opens: read everything the room needs.
pub fn start() {
    v().set_loading(true);
    subs_changed(|| {});
    load_feeds();
    load_history();
}

fn load_feeds() {
    pool::bg(|| api().get("/feed/youtube?source=curated"), |res| {
        D.with(|d| {
            let mut d = d.borrow_mut();
            d.feed_loaded = true;
            match res {
                Ok(f) => {
                    d.feed = f.list("items").to_vec();
                    d.feed_error.clear();
                }
                Err(e) => d.feed_error = e,
            }
        });
        let vs = v();
        vs.set_loading(false);
        vs.set_refreshing(false);
        build_all();
    });
    pool::bg(|| api().get("/youtube/live"), |res| {
        if let Ok(l) = res {
            D.with(|d| d.borrow_mut().live = l.list("items").to_vec());
            build_all();
        }
    });
    pool::bg(|| api().get("/youtube/continue"), |res| {
        if let Ok(c) = res {
            D.with(|d| d.borrow_mut().cont = c.list("items").to_vec());
            build_today();
        }
    });
    pool::bg(|| api().get("/youtube/discover"), |res| {
        if let Ok(c) = res {
            D.with(|d| d.borrow_mut().discover = c.list("items").to_vec());
            build_today();
        }
    });
    v().set_reel_loading(true);
    pool::bg(|| api().get("/youtube/trending"), |res| {
        v().set_reel_loading(false);
        if let Ok(c) = res {
            D.with(|d| {
                let mut d = d.borrow_mut();
                d.trending = c.list("items").to_vec();
                d.reel_seed = seed();
            });
            build_today();
        }
    });
}

fn refresh() {
    let vs = v();
    if vs.get_refreshing() {
        return;
    }
    vs.set_refreshing(true);
    pool::bg(|| api().post("/refresh?scope=youtube&keep=1", &json!({})), |_| {
        load_feeds();
        if nav::current() == "history" {
            load_history();
        }
    });
}

/// Who you follow changed (or is read for the first time).
pub fn subs_changed(done: impl FnOnce() + 'static) {
    pool::bg(|| api().get("/subscriptions"), move |res| {
        if let Ok(s) = res {
            store::set_subs(s.list("youtube").to_vec());
            D.with(|d| d.borrow_mut().subs_loaded = true);
            let cv = ui().global::<ChannelView>();
            let id = cv.get_id().to_string();
            if !id.is_empty() {
                cv.set_subscribed(store::sub_for(&id).is_some());
            }
            build_all();
        }
        done();
        // a new channel's uploads
        pool::bg(|| api().get("/feed/youtube?source=curated"), |res| {
            if let Ok(f) = res {
                D.with(|d| {
                    let mut d = d.borrow_mut();
                    d.feed = f.list("items").to_vec();
                    d.feed_loaded = true;
                });
                v().set_loading(false);
                build_all();
            }
        });
    });
}

/// Esc closes the sheet for a new channel; typing in it goes on.
pub fn sheet_key(text: &str) -> Option<bool> {
    let ac = ui().global::<AddChannel>();
    ac.get_open().then(|| {
        let esc = crate::keys::is(text, slint::platform::Key::Escape);
        if esc {
            ac.invoke_close();
        }
        esc
    })
}

/// These work from any room that has no use for them itself.
pub fn key(text: &str) -> bool {
    match text {
        "/" => {
            let page = nav::current();
            if !crate::INFO.tabs.contains(&page.split(':').next().unwrap_or_default()) {
                nav::go("today");
            }
            let v = v();
            v.set_focus_search(v.get_focus_search() + 1);
        }
        "1" => nav::go("today"),
        "2" => nav::go("latest"),
        "3" => nav::go("live"),
        "4" => nav::go("history"),
        "r" => v().invoke_refresh(),
        _ => return false,
    }
    true
}

/// The route on screen changed (`again`: you picked the place you're at).
pub fn show(route: &str, again: bool) {
    let (page, arg) = route.split_once(':').unwrap_or((route, ""));
    match page {
        "history" => {
            let loaded = D.with(|d| d.borrow().history_loaded);
            if !loaded || again {
                load_history();
            }
        }
        "channel" => open_channel(arg, again),
        "playlist" => open_playlist(arg, again),
        "search" => {
            let vs = v();
            if vs.get_searched().is_empty() {
                vs.set_focus_search(vs.get_focus_search() + 1);
            }
        }
        _ => {}
    }
}

pub fn saved_changed(id: &str) {
    let cv = ui().global::<ChannelView>();
    if let Some(c) = id.strip_prefix("ytch:") {
        if cv.get_id() == c {
            cv.set_saved(store::is_saved(id));
        }
    }
    let pv = ui().global::<PlaylistView>();
    if let Some(p) = id.strip_prefix("ytpl:") {
        if pv.get_id() == p {
            pv.set_saved(store::is_saved(id));
        }
    }
}

// ── what's what ─────────────────────────────────────────────────────────────

fn live_of(item: &Value) -> i32 {
    match item.at("extra").s("live_status") {
        "is_live" => 1,
        "is_upcoming" => 2,
        _ => 0,
    }
}

fn first_paragraph(text: &str, max: usize) -> String {
    let p = text.split("\n\n").map(str::trim).find(|p| !p.is_empty() && !p.starts_with("http")).unwrap_or("");
    let p = p.replace('\n', " ");
    if p.chars().count() <= max {
        return p;
    }
    let cut: String = p.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut);
    format!("{}…", cut.trim_end_matches([',', '.', ';', ':', ' ']))
}

fn left_note(id: &str) -> Option<String> {
    let (p, d) = store::progress(id)?;
    (d > 0.0 && p < d).then(|| fmt::left(d - p))
}

/// Your channels, freshest first, with what's new from each.
struct Roster {
    sub: Value,
    latest: i64,
    fresh: i32,
    count: usize,
}

fn roster(feed: &[Value]) -> Vec<Roster> {
    let mut latest: HashMap<&str, i64> = HashMap::new();
    let mut fresh: HashMap<&str, i32> = HashMap::new();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for it in feed {
        let c = it.at("extra").s("channel_id");
        let t = it.i("published_at").unwrap_or(0);
        let e = latest.entry(c).or_insert(0);
        *e = (*e).max(t);
        *count.entry(c).or_insert(0) += 1;
        if store::is_fresh(it) {
            *fresh.entry(c).or_insert(0) += 1;
        }
    }
    let mut out: Vec<Roster> = store::subs()
        .into_iter()
        .map(|s| {
            let id = s.s("source_id").to_string();
            Roster {
                latest: latest.get(id.as_str()).copied().unwrap_or(0),
                fresh: fresh.get(id.as_str()).copied().unwrap_or(0),
                count: count.get(id.as_str()).copied().unwrap_or(0),
                sub: s,
            }
        })
        .collect();
    out.sort_by(|a, b| b.latest.cmp(&a.latest));
    out
}

fn chan(r: &Roster, note: String) -> crate::Channel {
    store::channel(r.sub.s("source_id"), r.sub.s("display_name"), r.sub.s("thumbnail"), r.fresh, note)
}

// ── building the pages ──────────────────────────────────────────────────────

pub fn build_all() {
    build_side();
    build_today();
    build_latest();
    build_live();
}

fn build_side() {
    let feed = D.with(|d| d.borrow().feed.clone());
    let mut r = roster(&feed);
    r.sort_by_key(|x| x.sub.s("display_name").to_lowercase());
    let rows: Vec<crate::Channel> = r
        .iter()
        .map(|x| {
            let mut c = chan(x, String::new());
            c.when = fmt::short_ago(x.latest).into();
            c
        })
        .collect();
    let fresh: i32 = r.iter().map(|x| x.fresh).sum();
    let vs = v();
    vs.set_has_subs(!r.is_empty() || !D.with(|d| d.borrow().subs_loaded));
    vs.set_fresh_count(fresh);
    ui().global::<Side>().set_channels(store::channels(rows));
}

fn build_today() {
    let d = D.with(|d| {
        let d = d.borrow();
        (
            d.feed.clone(),
            d.live.clone(),
            d.cont.clone(),
            d.discover.clone(),
            d.picked_n,
            d.trending.clone(),
            d.reel_seed,
            d.feed_error.clone(),
            d.feed_loaded,
        )
    });
    let (feed, live, cont, discover, picked_n, trending, reel_seed, error, loaded) = d;
    let vs = v();
    vs.set_error(if loaded && feed.is_empty() { error.into() } else { "".into() });

    let on_air: Vec<&Value> = live.iter().filter(|i| live_of(i) == 1).collect();
    let mut soon: Vec<&Value> = live.iter().filter(|i| live_of(i) == 2).collect();
    soon.sort_by_key(|i| i.at("extra").i("scheduled_at").unwrap_or(i64::MAX));
    let live_ids: HashSet<&str> = live.iter().map(|i| i.s("id")).collect();

    // the big screen: the newest uploads you haven't finished, a few to page through
    let candidates: Vec<&Value> = feed
        .iter()
        .filter(|i| live_of(i) == 0 && !store::watched(i.s("id")) && !live_ids.contains(i.s("id")))
        .take(FEATURES)
        .collect();
    let at = D.with(|d| {
        let mut d = d.borrow_mut();
        // keep showing the same one when the list moves under it
        if let Some(p) = candidates.iter().position(|c| !d.feature_id.is_empty() && c.s("id") == d.feature_id) {
            d.feature_at = p;
        }
        if d.feature_at >= candidates.len() {
            d.feature_at = 0;
        }
        d.feature_at
    });
    vs.set_feature_count(candidates.len() as i32);
    vs.set_feature_at(at as i32);
    let feature = candidates.get(at).copied();
    match feature {
        Some(f) => {
            let mut fv = store::video(f, None);
            let fid = fv.id.clone();
            D.with(|d| d.borrow_mut().feature_id = fid.to_string());
            let mut bits = Vec::new();
            if !fv.length.is_empty() {
                bits.push(fv.length.to_string());
            }
            if !fv.views.is_empty() {
                bits.push(fv.views.to_string());
            }
            fv.meta = bits.join("  ·  ").into();
            let kicker = if fv.fresh { format!("New for you  ·  {}", fv.when) } else { format!("Not watched yet  ·  {}", fv.when) };
            vs.set_feature_kicker(kicker.into());
            let big = fv.thumb_url.replace("/mqdefault.jpg", "/maxresdefault.jpg");
            let hq = f.s("thumbnail").to_string();
            let same = vs.get_has_feature() && vs.get_feature().id == fid;
            if same {
                fv.thumb = vs.get_feature().thumb;
            } else if let Some(img) = images::cached(&big).or_else(|| images::cached(&hq)) {
                fv.thumb = img;
            }
            vs.set_feature(fv);
            vs.set_has_feature(true);
            vs.set_feature_desc(first_paragraph(f.at("extra").s("description"), 260).into());
            let set = move |img: Image| {
                let vs = v();
                let mut cur = vs.get_feature();
                if cur.id == fid {
                    cur.thumb = img;
                    vs.set_feature(cur);
                }
            };
            let set2 = set.clone();
            images::when_or(&big, Size::Large, set, move || images::when(&hq, Size::Large, set2));
            // the channel's face, on the card
            let face = vs.get_feature().face_url.to_string();
            if !face.is_empty() {
                let fid = vs.get_feature().id.clone();
                images::when(&face, Size::Face, move |img| {
                    let vs = v();
                    let mut cur = vs.get_feature();
                    if cur.id == fid {
                        cur.face = img;
                        vs.set_feature(cur);
                    }
                });
            }
        }
        None => vs.set_has_feature(false),
    }
    let shown: HashSet<&str> = candidates.iter().map(|c| c.s("id")).collect();
    let just_in: Vec<Video> = feed
        .iter()
        .filter(|i| !shown.contains(i.s("id")) && !live_ids.contains(i.s("id")) && live_of(i) == 0)
        .take(4)
        .map(|i| store::video(i, None))
        .collect();
    vs.set_just_in(store::videos(just_in));
    vs.set_on_air_now(store::videos(on_air.iter().map(|i| store::video(i, Some("On air now".into()))).collect()));
    vs.set_soon_note(match soon.first() {
        Some(s) => {
            let who = if s.s("source").is_empty() { s.s("author") } else { s.s("source") };
            let when = s.at("extra").i("scheduled_at").map(fmt::until).unwrap_or_else(|| "soon".into());
            let more = if soon.len() > 1 { format!("  ·  {} more", soon.len() - 1) } else { String::new() };
            format!("{who} goes live {when}{more}").into()
        }
        None => "".into(),
    });

    // pick up where you left off
    let resume: Vec<Video> = cont
        .iter()
        .take(14)
        .map(|i| {
            let note = left_note(i.s("id"));
            store::video(i, note)
        })
        .collect();
    vs.set_resume(store::videos(resume));

    // picked for you
    let picked: Vec<Video> = discover
        .iter()
        .take(picked_n)
        .map(|i| {
            let views = i.at("extra").i("view_count").filter(|n| *n > 0).map(|n| format!("{} views", fmt::count(n)));
            let when = fmt::ago(i.i("published_at").unwrap_or(0));
            let meta = [views.unwrap_or_default(), when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            store::video(i, Some(meta))
        })
        .collect();
    vs.set_picked(store::videos(picked));
    vs.set_picked_more(discover.len() > picked_n);

    // a shelf per channel, freshest first; the quiet ones at the end
    let cutoff = fmt::now() - QUIET_AFTER;
    let r = roster(&feed);
    let mut by_channel: HashMap<&str, Vec<&Value>> = HashMap::new();
    for it in &feed {
        by_channel.entry(it.at("extra").s("channel_id")).or_default().push(it);
    }
    let shelves: Vec<ChannelShelf> = r
        .iter()
        .filter(|x| x.latest > cutoff)
        .map(|x| {
            let id = x.sub.s("source_id");
            let note = format!("Last upload {}  ·  {} in your feed", fmt::ago(x.latest), x.count);
            let vids: Vec<Video> =
                by_channel.get(id).map(|v| v.iter().take(8).map(|i| store::video(i, None)).collect()).unwrap_or_default();
            ChannelShelf { channel: chan(x, note), videos: store::videos(vids) }
        })
        .collect();
    vs.set_shelves(ModelRc::new(VecModel::from(shelves)));
    let quiet: Vec<crate::Channel> = r
        .iter()
        .filter(|x| x.latest <= cutoff)
        .map(|x| {
            let note = if x.latest > 0 { format!("Last upload {}", fmt::ago(x.latest)) } else { "Nothing lately".into() };
            chan(x, note)
        })
        .collect();
    vs.set_quiet(store::channels(quiet));

    // something different
    let reel: Vec<Video> = shuffled(&trending, reel_seed)
        .iter()
        .take(8)
        .map(|i| {
            let views = i.at("extra").i("view_count").filter(|n| *n > 0).map(|n| format!("{} views", fmt::count(n))).unwrap_or_default();
            store::video(i, Some(views))
        })
        .collect();
    vs.set_reel(store::videos(reel));

    let live_count = live.len() as i32;
    vs.set_live_count(live_count);
    vs.set_on_air(!on_air.is_empty());

    // three suggestions under the big screen, and the sentence under the title
    let fresh: Vec<&Value> = feed.iter().filter(|i| store::is_fresh(i)).collect();
    let invites = invites(&cont, &on_air, &soon, &fresh);
    vs.set_invites(ModelRc::new(VecModel::from(invites)));
    vs.set_summary(summary(fresh.len(), cont.len(), on_air.len(), soon.len()).into());
}

fn who(item: &Value) -> &str {
    if item.s("source").is_empty() { item.s("author") } else { item.s("source") }
}

/// "Ado, Eve and 2 more".
fn names(mut list: Vec<String>) -> String {
    list.dedup();
    let mut seen = HashSet::new();
    list.retain(|n| seen.insert(n.clone()));
    match list.len() {
        0 => String::new(),
        1 => list[0].clone(),
        2 => format!("{} and {}", list[0], list[1]),
        n => format!("{}, {} and {} more", list[0], list[1], n - 2),
    }
}

fn invites(cont: &[Value], on_air: &[&Value], soon: &[&Value], fresh: &[&Value]) -> Vec<Invite> {
    let mut out = Vec::new();
    if let Some(c) = cont.first() {
        let left = left_note(c.s("id")).unwrap_or_else(|| "Partly watched".into());
        out.push(Invite {
            key: "resume".into(),
            kicker: "Pick up where you left off".into(),
            title: c.s("title").into(),
            body: format!("{}  ·  {left}", who(c)).into(),
            paper: true,
        });
    }
    let fresh_names = names(fresh.iter().map(|i| who(i).to_string()).collect());
    out.push(Invite {
        key: "latest".into(),
        kicker: "Since you last looked".into(),
        title: if fresh.is_empty() { "All caught up".into() } else { fmt::plural_of(fresh.len(), "new upload", "new uploads").into() },
        body: if fresh.is_empty() {
            "Nothing new from your channels. Every upload is in Latest.".into()
        } else {
            format!("From {fresh_names}.").into()
        },
        paper: cont.is_empty(),
    });
    let live = match (on_air.first(), soon.first()) {
        (Some(l), _) => Invite {
            key: "live".into(),
            kicker: "On air now".into(),
            title: format!("{} is live", who(l)).into(),
            body: if on_air.len() > 1 {
                format!("{}  ·  and {} more on air", l.s("title"), on_air.len() - 1).into()
            } else {
                l.s("title").into()
            },
            paper: false,
        },
        (None, Some(s)) => {
            let when = s.at("extra").i("scheduled_at").map(fmt::until).unwrap_or_else(|| "soon".into());
            Invite {
                key: "live".into(),
                kicker: "Coming up".into(),
                title: format!("{} goes live {when}", who(s)).into(),
                body: s.s("title").into(),
                paper: false,
            }
        }
        _ => Invite {
            key: "live".into(),
            kicker: "Live".into(),
            title: "Nothing live".into(),
            body: "Streams and premieres from your channels show up here.".into(),
            paper: false,
        },
    };
    out.push(live);
    out
}

/// "2 new uploads, 3 videos to finish and a stream coming up."
fn summary(fresh: usize, unfinished: usize, on_air: usize, soon: usize) -> String {
    let mut parts = Vec::new();
    if fresh > 0 {
        parts.push(fmt::plural_of(fresh, "new upload", "new uploads"));
    }
    if unfinished > 0 {
        parts.push(format!("{} to finish", fmt::plural_of(unfinished, "video", "videos")));
    }
    if on_air > 0 {
        parts.push(format!("{} on air now", fmt::plural_of(on_air, "stream", "streams")));
    } else if soon > 0 {
        parts.push(if soon == 1 { "a stream coming up".to_string() } else { format!("{soon} streams coming up") });
    }
    let text = match parts.len() {
        0 => return "Nothing new since you last looked.".into(),
        1 => parts[0].clone(),
        _ => {
            let last = parts.pop().unwrap_or_default();
            format!("{} and {last}", parts.join(", "))
        }
    };
    let mut c = text.chars();
    match c.next() {
        Some(f) => format!("{}{}.", f.to_uppercase(), c.as_str()),
        None => text,
    }
}

fn latest_items() -> Vec<Value> {
    D.with(|d| {
        let d = d.borrow();
        d.feed
            .iter()
            .filter(|i| d.filter.is_empty() || i.at("extra").s("channel_id") == d.filter)
            .filter(|i| !d.hide_watched || !store::watched(i.s("id")))
            .cloned()
            .collect()
    })
}

fn build_latest() {
    let (feed, filter, hide) = D.with(|d| {
        let d = d.borrow();
        (d.feed.clone(), d.filter.clone(), d.hide_watched)
    });
    let vs = v();
    let r = roster(&feed);
    let rows: Vec<crate::Channel> =
        r.iter().filter(|x| x.count > 0).map(|x| chan(x, format!("{}", x.count))).collect();
    vs.set_roster(store::channels(rows));
    let items = latest_items();
    let mut days: Vec<(String, Vec<&Value>)> = Vec::new();
    for it in &items {
        let label = fmt::day_label(it.i("published_at").unwrap_or(0));
        match days.last_mut() {
            Some((l, v)) if *l == label => v.push(it),
            _ => days.push((label, vec![it])),
        }
    }
    let rows: Vec<Day> = days
        .into_iter()
        .map(|(label, vids)| Day {
            label: label.into(),
            note: fmt::plural_of(vids.len(), "video", "videos").into(),
            videos: store::videos(vids.iter().map(|i| store::video(i, None)).collect()),
        })
        .collect();
    vs.set_days(ModelRc::new(VecModel::from(rows)));
    vs.set_latest_total(items.len() as i32);
    vs.set_latest_empty(
        if !items.is_empty() {
            ""
        } else if hide {
            "You've watched everything here."
        } else if !filter.is_empty() {
            "Nothing from this channel yet."
        } else {
            "No uploads yet."
        }
        .into(),
    );
}

fn build_live() {
    let mut live = D.with(|d| d.borrow().live.clone());
    live.sort_by_key(|i| (live_of(i) != 1, i.at("extra").i("scheduled_at").unwrap_or(0)));
    let rows: Vec<Video> = live
        .iter()
        .map(|i| {
            let note = if live_of(i) == 1 {
                "On air now".to_string()
            } else {
                i.at("extra").i("scheduled_at").map(|t| format!("Starts {}", fmt::until(t))).unwrap_or_else(|| "Scheduled".into())
            };
            store::video(i, Some(note))
        })
        .collect();
    v().set_live_items(store::videos(rows));
}

// ── search ──────────────────────────────────────────────────────────────────

fn search_meta(i: &Value) -> String {
    let views = i.at("extra").i("view_count").filter(|n| *n > 0).map(|n| format!("{} views", fmt::count(n))).unwrap_or_default();
    let when = fmt::ago(i.i("published_at").unwrap_or(0));
    [views, when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn search(q: &str) {
    let vs = v();
    if q.is_empty() {
        vs.set_searched("".into());
        if nav::current() == "search" {
            nav::go("today");
        }
        return;
    }
    // a link to a video plays it; a link to a channel opens it
    if let Some(id) = video_link(q) {
        player::open_video(&id, None);
        return;
    }
    let token = D.with(|d| {
        let mut d = d.borrow_mut();
        d.search_token += 1;
        d.search_items.clear();
        d.search_next = None;
        d.search_page = 1;
        d.search_token
    });
    vs.set_searched(q.into());
    vs.set_searching(true);
    vs.set_search_error("".into());
    vs.set_results(ModelRc::default());
    vs.set_results_more(false);
    if nav::current() != "search" {
        nav::go("search");
    }
    let path = format!("/youtube/search{}", query(&[("q", q), ("page", "1")]));
    pool::bg(move || api().get(&path), move |res| got_results(token, res));
}

fn more_results() {
    let vs = v();
    if vs.get_searching() || vs.get_searching_more() || !vs.get_results_more() {
        return;
    }
    let (token, next, page) = D.with(|d| {
        let d = d.borrow();
        (d.search_token, d.search_next.clone(), d.search_page + 1)
    });
    let q = vs.get_searched().to_string();
    let page = page.to_string();
    let mut pairs = vec![("q", q.as_str()), ("page", page.as_str())];
    if let Some(c) = next.as_deref() {
        pairs.push(("continuation", c));
    }
    let path = format!("/youtube/search{}", query(&pairs));
    vs.set_searching_more(true);
    pool::bg(move || api().get(&path), move |res| got_results(token, res));
}

fn got_results(token: u64, res: Result<Value, String>) {
    if D.with(|d| d.borrow().search_token) != token {
        return;
    }
    let vs = v();
    vs.set_searching(false);
    vs.set_searching_more(false);
    match res {
        Ok(r) => {
            let items: Vec<Value> = r.list("items").iter().filter(|i| i.s("id").starts_with("yt:")).cloned().collect();
            let all = D.with(|d| {
                let mut d = d.borrow_mut();
                let known: HashSet<String> = d.search_items.iter().map(|i| i.s("id").to_string()).collect();
                d.search_items.extend(items.into_iter().filter(|i| !known.contains(i.s("id"))));
                d.search_next = r.get("continuation").and_then(Value::as_str).map(str::to_string);
                d.search_page = r.i("page").unwrap_or(d.search_page);
                d.search_items.clone()
            });
            vs.set_results(store::videos(all.iter().map(|i| store::video(i, Some(search_meta(i)))).collect()));
            vs.set_results_more(r.b("has_more") || r.get("continuation").is_some_and(|c| c.is_string()));
        }
        Err(e) => vs.set_search_error(e.into()),
    }
}

fn video_link(q: &str) -> Option<String> {
    let u = url::Url::parse(q).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").trim_start_matches("m.");
    let id = match host {
        "youtube.com" if u.path() == "/watch" => u.query_pairs().find(|(k, _)| k == "v").map(|(_, v)| v.to_string()),
        "youtu.be" => u.path_segments().and_then(|mut s| s.next()).map(str::to_string),
        "youtube.com" if u.path().starts_with("/shorts/") || u.path().starts_with("/live/") => {
            u.path_segments().and_then(|mut s| s.nth(1)).map(str::to_string)
        }
        _ => None,
    }?;
    (id.len() == 11).then_some(id)
}

// ── history ─────────────────────────────────────────────────────────────────

fn load_history() {
    let hv = ui().global::<HistoryView>();
    hv.set_loading(true);
    hv.set_error("".into());
    pool::bg(|| api().get("/history?platform=youtube"), |res| {
        let hv = ui().global::<HistoryView>();
        hv.set_loading(false);
        match res {
            Ok(h) => {
                D.with(|d| {
                    let mut d = d.borrow_mut();
                    d.history = h.list("items").to_vec();
                    d.history_loaded = true;
                });
                build_history();
            }
            Err(e) => hv.set_error(e.into()),
        }
    });
}

fn history_item(h: &Value) -> Value {
    let id = h.s("item_id");
    if let Some(known) = store::item(id) {
        return known;
    }
    json!({
        "id": id,
        "platform": "youtube",
        "title": h.s("title"),
        "url": h.s("url"),
        "thumbnail": h.s("thumbnail"),
        "source": h.s("source_name"),
        "published_at": 0,
        "extra": {
            "video_id": id.strip_prefix("yt:").unwrap_or(""),
            "channel_id": h.s("source_id"),
            "length_seconds": h.f("duration"),
        },
    })
}

fn build_history() {
    let hv = ui().global::<HistoryView>();
    let filter = hv.get_filter().to_lowercase();
    let all = D.with(|d| d.borrow().history.clone());
    let shown: Vec<&Value> = all
        .iter()
        .filter(|h| h.s("item_id").starts_with("yt:"))
        .filter(|h| filter.is_empty() || h.s("title").to_lowercase().contains(&filter) || h.s("source_name").to_lowercase().contains(&filter))
        .collect();
    let mut days: Vec<(String, Vec<Video>)> = Vec::new();
    for h in &shown {
        let at = h.i("watched_at").unwrap_or(0);
        let label = fmt::day_label(at);
        let n = h.i("watch_count").unwrap_or(1);
        let mut meta = format!("Watched at {}", fmt::clock_at(at));
        if n > 1 {
            meta.push_str(&format!(" · {n} times"));
        }
        let video = store::video(&history_item(h), Some(meta));
        match days.last_mut() {
            Some((l, v)) if *l == label => v.push(video),
            _ => days.push((label, vec![video])),
        }
    }
    let rows: Vec<Day> = days
        .into_iter()
        .map(|(label, vids)| Day { note: fmt::plural_of(vids.len(), "video", "videos").into(), label: label.into(), videos: store::videos(vids) })
        .collect();
    hv.set_days(ModelRc::new(VecModel::from(rows)));
    let total = all.iter().filter(|h| h.s("item_id").starts_with("yt:")).count();
    hv.set_empty(total == 0);
    hv.set_stats(ModelRc::new(VecModel::from(history_stats(&all))));
    build_week(&all);
    let open = ui().global::<ChannelView>().get_id().to_string();
    if !open.is_empty() {
        channel_stats(&open);
    }
    hv.set_note(
        if !filter.is_empty() {
            format!("{} of {}", shown.len(), fmt::plural_of(total, "video", "videos"))
        } else {
            fmt::plural_of(total, "video watched", "videos watched")
        }
        .into(),
    );
}

/// Today, this week, the time it came to, everything.
fn history_stats(all: &[Value]) -> Vec<Stat> {
    let yt: Vec<&Value> = all.iter().filter(|h| h.s("item_id").starts_with("yt:")).collect();
    let today = fmt::day_start(0);
    let week = fmt::day_start(6);
    let at = |h: &&Value| h.i("watched_at").unwrap_or(0);
    let n_today = yt.iter().filter(|h| at(h) >= today).count();
    let this_week: Vec<&&Value> = yt.iter().filter(|h| at(h) >= week).collect();
    let secs: f64 = this_week.iter().map(|h| h.f("position").unwrap_or(0.0).max(0.0)).sum();
    let stat = |value: String, label: &str| Stat { value: value.into(), label: label.into() };
    vec![
        stat(n_today.to_string(), "today"),
        stat(this_week.len().to_string(), "this week"),
        stat(fmt::span_short(secs), "watched this week"),
        stat(yt.len().to_string(), "in all"),
    ]
}

/// The last seven days, a bar each, for the sidebar.
fn build_week(all: &[Value]) {
    let mut counts = [0i32; 7];
    let mut secs = 0.0;
    for h in all.iter().filter(|h| h.s("item_id").starts_with("yt:")) {
        let at = h.i("watched_at").unwrap_or(0);
        for (k, back) in (0..7i64).rev().enumerate() {
            let from = fmt::day_start(back);
            let to = if back == 0 { i64::MAX } else { fmt::day_start(back - 1) };
            if at >= from && at < to {
                counts[k] += 1;
                secs += h.f("position").unwrap_or(0.0).max(0.0);
            }
        }
    }
    let top = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
    let days: Vec<WeekDay> = (0..7i64)
        .rev()
        .enumerate()
        .map(|(k, back)| WeekDay {
            label: fmt::weekday_letter(back).into(),
            count: counts[k],
            share: counts[k] as f32 / top,
            today: back == 0,
        })
        .collect();
    let n: i32 = counts.iter().sum();
    let side = ui().global::<Side>();
    side.set_week(ModelRc::new(VecModel::from(days)));
    side.set_week_note(
        if n == 0 { "nothing yet".to_string() } else { format!("{}  ·  {}", fmt::plural_of(n as usize, "video", "videos"), fmt::span(secs)) }
            .into(),
    );
}

/// What this app knows of a channel: its uploads in your feed, the last one,
/// what's new, what you've watched of it.
fn channel_stats(id: &str) {
    let (feed, history) = D.with(|d| {
        let d = d.borrow();
        (
            d.feed.iter().filter(|i| i.at("extra").s("channel_id") == id).cloned().collect::<Vec<_>>(),
            d.history.iter().filter(|h| h.s("source_id") == id && h.s("item_id").starts_with("yt:")).count(),
        )
    });
    let stat = |value: String, label: &str| Stat { value: value.into(), label: label.into() };
    let mut out = Vec::new();
    if let Some(latest) = feed.iter().filter_map(|i| i.i("published_at")).max() {
        let short = fmt::short_ago(latest);
        out.push(stat(if short == "now" { "just now".into() } else { format!("{short} ago") }, "last upload"));
    }
    if !feed.is_empty() {
        out.push(stat(feed.len().to_string(), "in your feed"));
        let week = fmt::now() - 7 * 86400;
        let recent = feed.iter().filter(|i| i.i("published_at").unwrap_or(0) >= week).count();
        out.push(stat(recent.to_string(), "this week"));
    }
    if history > 0 {
        out.push(stat(history.to_string(), "watched here"));
    }
    ui().global::<ChannelView>().set_stats(ModelRc::new(VecModel::from(out)));
}

// ── a channel ───────────────────────────────────────────────────────────────

fn open_channel(id: &str, again: bool) {
    let cv = ui().global::<ChannelView>();
    let same = D.with(|d| d.borrow().channel == id);
    if same && !again && cv.get_error().is_empty() {
        return;
    }
    let sub = store::sub_for(id);
    // what's new here, counted before it's marked seen
    let fresh = D.with(|d| d.borrow().feed.iter().filter(|i| i.at("extra").s("channel_id") == id && store::is_fresh(i)).count());
    local::mark_seen(Some(id));
    store::refresh();
    build_side();
    build_latest();

    D.with(|d| {
        let mut d = d.borrow_mut();
        d.channel = id.to_string();
        d.channel_items.clear();
        d.channel_next = None;
        d.channel_about = Value::Null;
        d.channel_playlists_for.clear();
    });
    let known_name = sub.as_ref().map(|s| s.s("display_name").to_string()).unwrap_or_else(|| {
        D.with(|d| {
            d.borrow()
                .feed
                .iter()
                .chain(d.borrow().search_items.iter())
                .find(|i| i.at("extra").s("channel_id") == id)
                .map(|i| i.s("source").to_string())
                .unwrap_or_default()
        })
    });
    cv.set_id(id.into());
    cv.set_name(known_name.into());
    cv.set_avatar(Image::default());
    cv.set_subscribed(sub.is_some());
    cv.set_saved(store::is_saved(&format!("ytch:{id}")));
    cv.set_kicker(if sub.is_some() { "Following" } else { "YouTube channel" }.into());
    cv.set_note(if fresh > 0 { format!("{fresh} new since you last looked") } else { String::new() }.into());
    channel_stats(id);
    cv.set_tab("videos".into());
    cv.set_sort("newest".into());
    cv.set_query("".into());
    cv.set_found(ModelRc::default());
    cv.set_found_note("".into());
    cv.set_videos(ModelRc::default());
    cv.set_playlists(ModelRc::default());
    cv.set_error("".into());
    if let Some(s) = &sub {
        let cid = id.to_string();
        images::when(s.s("thumbnail"), Size::Face, move |img| {
            let cv = ui().global::<ChannelView>();
            if cv.get_id() == cid.as_str() {
                cv.set_avatar(img);
            }
        });
    }
    let cid = id.to_string();
    pool::bg(
        {
            let cid = cid.clone();
            move || api().get(&format!("/youtube/channel/{}/about", seg(&cid)))
        },
        move |res| {
            let Ok(about) = res else { return };
            let cv = ui().global::<ChannelView>();
            if cv.get_id() != cid.as_str() {
                return;
            }
            if !about.s("title").is_empty() {
                cv.set_name(about.s("title").into());
            }
            let c2 = cid.clone();
            images::when(about.s("thumbnail"), Size::Face, move |img| {
                let cv = ui().global::<ChannelView>();
                if cv.get_id() == c2.as_str() {
                    cv.set_avatar(img);
                }
            });
            D.with(|d| d.borrow_mut().channel_about = about);
        },
    );
    load_channel_videos(false);
}

fn load_channel_videos(more: bool) {
    let cv = ui().global::<ChannelView>();
    let id = cv.get_id().to_string();
    let sort = cv.get_sort().to_string();
    let (token, next) = D.with(|d| {
        let mut d = d.borrow_mut();
        if !more {
            d.channel_token += 1;
            d.channel_items.clear();
            d.channel_next = None;
        }
        (d.channel_token, d.channel_next.clone())
    });
    if more {
        if next.is_none() || cv.get_loading_more() {
            return;
        }
        cv.set_loading_more(true);
    } else {
        cv.set_loading(true);
        cv.set_videos(ModelRc::default());
    }
    let mut pairs = vec![("sort", sort.as_str())];
    if let Some(n) = next.as_deref() {
        pairs.push(("continuation", n));
    }
    let path = format!("/youtube/channel/{}/videos{}", seg(&id), query(&pairs));
    pool::bg(move || api().get(&path), move |res| {
        if D.with(|d| d.borrow().channel_token) != token {
            return;
        }
        let cv = ui().global::<ChannelView>();
        cv.set_loading(false);
        cv.set_loading_more(false);
        match res {
            Ok(r) => {
                let all = D.with(|d| {
                    let mut d = d.borrow_mut();
                    let known: HashSet<String> = d.channel_items.iter().map(|i| i.s("id").to_string()).collect();
                    let new: Vec<Value> = r.list("items").iter().filter(|i| !known.contains(i.s("id"))).cloned().collect();
                    d.channel_items.extend(new);
                    d.channel_next = r.get("continuation").and_then(Value::as_str).map(str::to_string);
                    d.channel_items.clone()
                });
                cv.set_more(D.with(|d| d.borrow().channel_next.is_some()));
                let rows: Vec<Video> = all.iter().map(|i| store::video(i, Some(search_meta(i)))).collect();
                cv.set_videos(store::videos(rows));
            }
            Err(e) => {
                if !more {
                    cv.set_error(e.into());
                } else {
                    toast::bad(&e);
                }
            }
        }
    });
}

fn load_playlists() {
    let cv = ui().global::<ChannelView>();
    let id = cv.get_id().to_string();
    if D.with(|d| d.borrow().channel_playlists_for == id) {
        return;
    }
    D.with(|d| d.borrow_mut().channel_playlists_for = id.clone());
    cv.set_loading(true);
    let path = format!("/youtube/channel/{}/playlists", seg(&id));
    pool::bg(move || api().get(&path), move |res| {
        let cv = ui().global::<ChannelView>();
        if cv.get_id() != id.as_str() {
            return;
        }
        cv.set_loading(false);
        match res {
            Ok(r) => {
                let rows: Vec<Playlist> = r
                    .list("items")
                    .iter()
                    .map(|p| {
                        let thumb = store::tile_thumb(p.s("thumbnail"));
                        let pid = p.s("playlist_id");
                        let item = json!({
                            "id": format!("ytpl:{pid}"),
                            "platform": "youtube",
                            "title": p.s("title"),
                            "url": format!("/youtube/playlist/{pid}"),
                            "thumbnail": p.s("thumbnail"),
                            "source": format!("{} · {} videos", p.s("author"), p.i("video_count").unwrap_or(0)),
                            "extra": { "kind": "playlist", "playlist_id": pid },
                        });
                        store::remember(&item);
                        Playlist {
                            id: pid.into(),
                            title: p.s("title").into(),
                            thumb: images::get(&thumb, Size::Thumb),
                            thumb_url: thumb.into(),
                            count: p.i("video_count").map(|n| fmt::plural_of(n as usize, "video", "videos")).unwrap_or_default().into(),
                            saved: store::is_saved(&format!("ytpl:{pid}")),
                        }
                    })
                    .collect();
                let m = Rc::new(VecModel::from(rows));
                images::watch_model(&m, |p: &mut Playlist, url, img| {
                    if p.thumb_url == url {
                        p.thumb = img.clone();
                        true
                    } else {
                        false
                    }
                });
                cv.set_playlists(ModelRc::from(m));
            }
            Err(e) => toast::bad(&e),
        }
    });
}

fn channel_search(q: &str) {
    let cv = ui().global::<ChannelView>();
    if q.is_empty() {
        cv.set_found(ModelRc::default());
        cv.set_found_note("".into());
        cv.set_finding(false);
        return;
    }
    let id = cv.get_id().to_string();
    cv.set_finding(true);
    let path = format!("/youtube/channel/{}/search{}", seg(&id), query(&[("q", q)]));
    let asked = q.to_string();
    pool::bg(move || api().get(&path), move |res| {
        let cv = ui().global::<ChannelView>();
        if cv.get_id() != id.as_str() || cv.get_query().trim() != asked {
            return;
        }
        cv.set_finding(false);
        match res {
            Ok(r) => {
                let items = r.list("items");
                cv.set_found_note(if items.is_empty() {
                    "Nothing here matches.".to_string()
                } else {
                    fmt::plural_of(items.len(), "video matches", "videos match")
                }
                .into());
                cv.set_found(store::videos(items.iter().map(|i| store::video(i, Some(search_meta(i)))).collect()));
            }
            Err(e) => cv.set_found_note(e.into()),
        }
    });
}

// ── a playlist ──────────────────────────────────────────────────────────────

fn open_playlist(id: &str, again: bool) {
    let pv = ui().global::<PlaylistView>();
    let same = D.with(|d| d.borrow().playlist == id);
    if same && !again && pv.get_error().is_empty() {
        return;
    }
    D.with(|d| {
        let mut d = d.borrow_mut();
        d.playlist = id.to_string();
        d.playlist_items.clear();
        d.playlist_meta = Value::Null;
    });
    let known = store::item(&format!("ytpl:{id}"));
    pv.set_id(id.into());
    pv.set_title(known.as_ref().map(|k| k.s("title").to_string()).unwrap_or_default().into());
    pv.set_kicker("Playlist".into());
    pv.set_note("".into());
    pv.set_cover(Image::default());
    pv.set_items(ModelRc::default());
    pv.set_filter("".into());
    pv.set_error("".into());
    pv.set_loading(true);
    pv.set_saved(store::is_saved(&format!("ytpl:{id}")));
    let pid = id.to_string();
    let path = format!("/youtube/playlist/{}", seg(id));
    pool::bg(move || api().get(&path), move |res| {
        let pv = ui().global::<PlaylistView>();
        if pv.get_id() != pid.as_str() {
            return;
        }
        pv.set_loading(false);
        match res {
            Ok(r) => {
                let items = r.list("items").to_vec();
                let count = r.i("video_count").unwrap_or(items.len() as i64);
                pv.set_title(r.s("title").into());
                pv.set_kicker(if r.s("author").is_empty() { "Playlist".into() } else { format!("Playlist · {}", r.s("author")).into() });
                let total: f64 = items.iter().filter_map(|i| i.at("extra").f("length_seconds")).sum();
                let mut note = fmt::plural_of(count as usize, "video", "videos");
                if total > 0.0 {
                    note.push_str(&format!(" · {}", fmt::left(total).trim_end_matches(" left")));
                }
                pv.set_note(note.into());
                if let Some(first) = items.first() {
                    let p2 = pid.clone();
                    images::when(first.s("thumbnail"), Size::Large, move |img| {
                        let pv = ui().global::<PlaylistView>();
                        if pv.get_id() == p2.as_str() {
                            pv.set_cover(img);
                        }
                    });
                }
                D.with(|d| {
                    let mut d = d.borrow_mut();
                    d.playlist_items = items;
                    d.playlist_meta = r;
                });
                build_playlist();
            }
            Err(e) => pv.set_error(e.into()),
        }
    });
}

fn build_playlist() {
    let pv = ui().global::<PlaylistView>();
    let filter = pv.get_filter().to_lowercase();
    let items = D.with(|d| d.borrow().playlist_items.clone());
    let rows: Vec<Video> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| filter.is_empty() || i.s("title").to_lowercase().contains(&filter))
        .map(|(n, i)| {
            let mut v = store::video(i, left_note(i.s("id")).or_else(|| Some(String::new())));
            v.number = n as i32 + 1;
            v
        })
        .collect();
    pv.set_items(store::videos(rows));
}

// ── following a channel ─────────────────────────────────────────────────────

fn add_channel(text: &str) {
    let ac = ui().global::<AddChannel>();
    if text.is_empty() {
        ac.set_error("Paste a channel's link, its @handle or its name.".into());
        return;
    }
    ac.set_busy(true);
    ac.set_error("".into());
    let body = json!({ "platform": "youtube", "input": text });
    pool::bg(move || api().post("/subscriptions", &body), |res| {
        let ac = ui().global::<AddChannel>();
        ac.set_busy(false);
        match res {
            Ok(row) => {
                ac.set_open(false);
                crate::take_keys();
                let name = row.s("display_name").to_string();
                toast::say(&if name.is_empty() { "Following".to_string() } else { format!("Following {name}") });
                v().set_refreshing(true);
                subs_changed(|| v().set_refreshing(false));
            }
            Err(e) => ac.set_error(
                if e.contains("Already") { "You already follow this channel.".to_string() } else { e }.into(),
            ),
        }
    });
}

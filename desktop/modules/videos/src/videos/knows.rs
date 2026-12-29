//! What Videos can tell somebody who asks: what the channels you follow put
//! out, what you've watched, and where you stopped; and on YouTube, any video,
//! channel or playlist: what's in it, how it's going, and what people say under it.

use super::*;
use tubcal_core::ask::{self, Ask, Done, Found, List, Page, Source, Whole, Wish, around, fit, ranked, short};

pub struct Knows;

fn who(i: &Value) -> &str {
    if i.s("source").is_empty() { i.s("author") } else { i.s("source") }
}

fn about(i: &Value) -> &str {
    let d = i.at("extra").s("description");
    if d.is_empty() { i.s("summary") } else { d }
}

fn long(i: &Value) -> String {
    let x = i.at("extra");
    x.f("length_seconds").or(x.f("duration")).filter(|d| *d > 0.0).map(|d| format!("{} long", fmt::length(d))).unwrap_or_default()
}

fn views(i: &Value) -> String {
    i.at("extra").i("view_count").filter(|n| *n > 0).map(|n| format!("{} views", fmt::count(n))).unwrap_or_default()
}

fn lined<const N: usize>(all: [String; N], between: &str) -> String {
    all.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(between)
}

fn found(i: &Value, words: &[String], score: f32) -> Found {
    let id = i.s("id");
    let left = store::progress(id).filter(|(p, d)| *d > 0.0 && *p > 20.0 && p / d < 0.95).map(|(p, d)| format!("{} left", fmt::span(d - p)));
    let on = match i.at("extra").s("live_status") {
        "is_live" => "live now",
        "is_upcoming" => "not out yet",
        _ => "",
    };
    Found {
        id: id.to_string(),
        title: short(i.s("title"), 140),
        from: who(i).to_string(),
        at: i.i("published_at").unwrap_or(0),
        words: lined([long(i), views(i), around(words, about(i), 160)], ". "),
        note: lined([on.to_string(), left.unwrap_or_else(|| if store::ratio(id) >= 0.95 { "watched".into() } else { String::new() })], ", "),
        score,
    }
}

/// From a list of YouTube's own: it says "3 weeks ago", and a day worked out from
/// that would be made up.
fn listed(i: &Value, score: f32) -> Found {
    let when = fmt::ago_rough(i.i("published_at").unwrap_or(0));
    let f = found(i, &[], score);
    Found { at: 0, words: lined([if when.is_empty() { when } else { format!("Published {when}") }, f.words.clone()], ". "), ..f }
}

fn of_channel(c: &Value, score: f32) -> Found {
    let id = c.s("channel_id");
    Found {
        id: format!("channel:{id}"),
        title: c.s("title").into(),
        from: "YouTube channel".into(),
        words: lined([c.s("subscribers").to_string(), short(c.s("about"), 160)], ". "),
        note: if store::sub_for(id).is_some() { "followed".into() } else { String::new() },
        score,
        ..Default::default()
    }
}

fn of_playlist(p: &Value, score: f32) -> Found {
    Found { id: format!("playlist:{}", p.s("playlist_id")), title: p.s("title").into(), from: lined(["playlist".into(), p.s("author").into()], " by "), words: p.s("count").into(), score, ..Default::default() }
}

/// What's known here, each video once.
fn all() -> Vec<Value> {
    D.with(|d| {
        let d = d.borrow();
        let mut seen = HashSet::new();
        d.live.iter().chain(&d.cont).chain(&d.feed).chain(&d.history).filter(|i| i.s("id").starts_with("yt:") && seen.insert(i.s("id"))).cloned().collect()
    })
}

fn known(id: &str) -> Option<Value> {
    store::item(id).or_else(|| all().into_iter().find(|i| i.s("id") == id))
}

// ── asking YouTube ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort {
    Newest,
    Popular,
    Oldest,
}

impl Sort {
    fn key(self) -> &'static str {
        match self {
            Sort::Newest => "newest",
            Sort::Popular => "popular",
            Sort::Oldest => "oldest",
        }
    }
    fn words(self) -> &'static str {
        match self {
            Sort::Newest => "the newest first",
            Sort::Popular => "the most watched first",
            Sort::Oldest => "the oldest first",
        }
    }
}

#[derive(Debug, PartialEq)]
enum Plan {
    /// The videos of one channel.
    Of(String, Sort),
    Channels(String),
    Playlists(String),
    Any(String),
}

fn sort_of(w: &mut Wish) -> Option<Sort> {
    if w.any(&["most popular", "most viewed", "most watched", "popular", "biggest", "best"]) {
        Some(Sort::Popular)
    } else if w.any(&["oldest", "first ever", "first", "earliest"]) {
        Some(Sort::Oldest)
    } else if w.any(&["most recent", "newest", "latest", "recent", "last", "new"]) {
        Some(Sort::Newest)
    } else {
        None
    }
}

fn plan(words: &str) -> Plan {
    let mut w = Wish::of(words);
    w.any(&["on youtube", "youtube"]);
    let said = ask::fold(words).contains("youtube");
    let bare = w.rest();
    let whole = if bare.is_empty() || !said { words.trim().to_string() } else { bare };
    if w.any(&["playlists", "playlist"]) && !w.rest().is_empty() {
        w.any(&["by", "from", "of", "about"]);
        return Plan::Playlists(w.rest());
    }
    // about something: YouTube knows better which of all the videos
    let mut own = w.clone();
    if !["about", "how", "why", "explained", "tutorial"].iter().any(|x| own.has(x))
        && let Some(sort) = sort_of(&mut own)
    {
        let said = own.any(&["videos", "video", "uploads", "upload"]);
        own.any(&["channel"]);
        let by = own.after(&["from", "by", "of"], &[]);
        if said || by.is_some() {
            let name = by.unwrap_or_else(|| own.name());
            let name = name.trim_end_matches("'s").trim_end_matches("’s").to_string();
            if !name.is_empty() {
                return Plan::Of(name, sort);
            }
        }
    }
    if w.any(&["channels", "channel"]) && !w.rest().is_empty() {
        w.any(&["by", "from", "of", "about", "called", "the"]);
        return Plan::Channels(w.name());
    }
    Plan::Any(whole)
}

fn ask_youtube(q: &str, kind: &str) -> Result<Value, String> {
    api().get(&format!("/youtube/find{}", query(&[("q", q), ("kind", kind)])))
}

/// A channel's videos, the newest with their day.
fn videos_of(cid: &str, sort: Sort) -> Result<Vec<Value>, String> {
    let get = |tail: &str| api().get(&format!("/youtube/channel/{}/{tail}", seg(cid)));
    if sort != Sort::Newest {
        let v = get(&format!("videos{}", query(&[("sort", sort.key())])))?;
        // the newest, told as the most watched, would be a lie
        if v["sorted"] == json!(false) {
            return Err("YouTube doesn't give this channel's videos in that order just now.".into());
        }
        return Ok(v.list("items").to_vec());
    }
    // one knows when, the other how long
    let (page, feed) = std::thread::scope(|s| {
        let page = s.spawn(|| get("videos?sort=newest"));
        (page.join().unwrap_or_else(|_| Err("It stopped.".into())), get("newest"))
    });
    let feed = feed.ok().and_then(|f| f.as_array().cloned()).unwrap_or_default();
    let mut items = match page {
        Ok(p) => p.list("items").to_vec(),
        Err(_) if !feed.is_empty() => return Ok(feed),
        Err(e) => return Err(e),
    };
    for i in &mut items {
        if let Some(f) = feed.iter().find(|f| f.s("id") == i.s("id")) {
            i["published_at"] = f["published_at"].clone();
            i["extra"]["description"] = f["extra"]["description"].clone();
            i["exact"] = json!(true);
        }
    }
    Ok(items)
}

/// One of a channel's or a list's videos.
fn row(i: &Value) -> Found {
    let mut i = i.clone();
    let exact = i["exact"].as_bool().unwrap_or(false);
    if let Some(o) = i.as_object_mut() {
        o.remove("exact");
    }
    store::remember(&i);
    if exact { found(&i, &[], 1.0) } else { listed(&i, 1.0) }
}

/// The channel some words name, and how surely.
fn channel_called(name: &str) -> Result<Option<Value>, String> {
    let all = ask_youtube(name, "channel")?;
    let all = all.list("channels");
    let hit = all.iter().find(|c| ask::same(c.s("title"), name)).or_else(|| all.iter().take(3).find(|c| ask::named(name, c.s("title")) || ask::named(c.s("title"), name)));
    Ok(hit.cloned())
}

enum Answer {
    Channel(Value, Sort, Vec<Value>),
    Mixed(String, Value),
}

fn search_for(words: &str) -> Result<Answer, String> {
    Ok(match plan(words) {
        Plan::Of(name, sort) => match channel_called(&name)? {
            Some(c) => {
                let videos = videos_of(c.s("channel_id"), sort)?;
                Answer::Channel(c, sort, videos)
            }
            None => Answer::Mixed(words.into(), ask_youtube(words, "")?),
        },
        Plan::Channels(q) => {
            let found = ask_youtube(&q, "channel")?;
            Answer::Mixed(q, found)
        }
        Plan::Playlists(q) => {
            let found = ask_youtube(&q, "playlist")?;
            Answer::Mixed(q, found)
        }
        Plan::Any(q) => {
            let found = ask_youtube(&q, "")?;
            Answer::Mixed(q, found)
        }
    })
}

/// A channel that goes by the very name, then the videos, then the rest.
fn mixed(q: &str, v: &Value) -> Vec<Found> {
    let videos = v.list("items");
    let (first, rest): (Vec<&Value>, Vec<&Value>) = v.list("channels").iter().partition(|c| ask::same(c.s("title"), q));
    let mut out: Vec<Found> = first.into_iter().take(1).map(|c| of_channel(c, 3.0)).collect();
    out.extend(videos.iter().take(6).map(|i| {
        store::remember(i);
        listed(i, 2.0)
    }));
    let more = if videos.is_empty() { 6 } else { 1 };
    out.extend(rest.into_iter().take(more).map(|c| of_channel(c, 1.0)));
    out.extend(v.list("playlists").iter().take(more).map(|p| of_playlist(p, 1.0)));
    out
}

/// What goes by a name, each as surely as it does. A channel of that very name comes
/// before a video of it.
/// `follows`: the channels the user follows, whose own video comes before another's
/// copy of it.
fn by_name_of(name: &str, all: &Value, channels: &Value, follows: &[String]) -> Vec<Found> {
    let bare = {
        let mut w = Wish::of(name);
        if w.any(&["youtube channel", "channel", "youtube playlist", "playlist"]) { w.name() } else { name.to_string() }
    };
    // "go on doll from 9Lana": whose it is counts, and isn't in the title
    let whose = [" from ", " by "].iter().find_map(|w| ask::fold(&bare).rfind(w).and_then(|i| Some((bare.get(..i)?.trim().to_string(), bare.get(i + w.len()..)?.trim().to_string()))));
    let called = |t: &str| ask::called(t, name).max(ask::called(t, &bare));
    let video = |i: &Value| {
        let own = whose.as_ref().filter(|(_, by)| ask::sound::alike(who(i), by) >= 0.85).map_or(0.0, |(t, _)| if ask::called(i.s("title"), t) >= 2.0 { 3.6 } else { 0.0 });
        let near = called(i.s("title")).max(own);
        if near >= 2.0 && follows.iter().any(|f| f.eq_ignore_ascii_case(who(i))) { near + 0.2 } else { near }
    };
    let mut out: Vec<Found> = Vec::new();
    for c in channels.list("channels").iter().chain(all.list("channels")).take(8) {
        out.push(of_channel(c, called(c.s("title")) + 0.1));
    }
    for i in all.list("items").iter().take(8) {
        store::remember(i);
        out.push(listed(i, video(i)));
    }
    for p in all.list("playlists").iter().take(4) {
        out.push(of_playlist(p, called(p.s("title"))));
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|f| seen.insert(f.id.clone()));
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out.truncate(6);
    out
}

// ── reading ─────────────────────────────────────────────────────────────────

/// What a page wrote, as plain words.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.replace("<br>", " ").chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    html_escape::decode_html_entities(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sheet(v: &Value, known: &Value) -> String {
    let pick = |k: &str, other: &str| if v.s(k).is_empty() { other.to_string() } else { v.s(k).to_string() };
    let mut out = vec![pick("title", known.s("title")), format!("A YouTube video by {}.", pick("author", who(known)))];
    let at = v.i("published_at").unwrap_or(0);
    let facts = [
        if at > 0 { format!("Published {} ({})", fmt::date(at), fmt::ago(at)) } else { String::new() },
        v.f("duration").filter(|d| *d > 0.0).map(|d| format!("{} long", fmt::length(d))).unwrap_or_else(|| long(known)),
        v.i("view_count").map(|n| format!("{} views", fmt::count(n))).unwrap_or_else(|| views(known)),
        v.i("like_count").map(|n| format!("{} likes", fmt::count(n))).unwrap_or_default(),
        v.i("comment_count").map(|n| format!("{} comments", fmt::count(n))).unwrap_or_default(),
        v.i("channel_followers").map(|n| format!("the channel has {} subscribers", fmt::count(n))).unwrap_or_default(),
    ];
    let facts = lined(facts, ", ");
    if !facts.is_empty() {
        out.push(format!("{facts}."));
    }
    if v.s("live_status") == "is_live" {
        out.push("It's live now.".into());
    }
    let chapters = v.list("chapters");
    if !chapters.is_empty() {
        let all: Vec<String> = chapters.iter().take(40).map(|c| format!("{} {}", c.f("start").filter(|s| *s > 0.0).map_or("0:00".into(), fmt::length), c.s("title"))).collect();
        out.push(format!("Chapters: {}.", all.join("; ")));
    }
    out.push(format!("Its description:\n{}", pick("description", about(known))));
    out.join("\n")
}

fn comments(v: &Value) -> String {
    let all: Vec<String> = v.list("comments").iter().take(12).map(|c| format!("- {} ({} likes): {}", c.s("author"), fmt::count(c.i("score").unwrap_or(0)), short(&plain(c.s("body_html")), 260))).collect();
    if all.is_empty() { "It has no comments to show.".into() } else { format!("What people wrote under it, the most liked first:\n{}", all.join("\n")) }
}

fn read_video(id: &str, about: &str, done: Done<Whole>) {
    let mut w = Wish::of(about);
    let talk = w.any(&["comments", "comment", "people say", "people think", "reactions", "opinions"]);
    let near = w.any(&["related", "similar", "like it", "like this"]);
    let known = known(id).unwrap_or(Value::Null);
    let bare = seg(id.strip_prefix("yt:").unwrap_or(id));
    pool::interactive(
        move || {
            let video = api().get(&format!("/youtube/video/{bare}"));
            let said = talk.then(|| api().get(&format!("/youtube/comments/{bare}?sort=top")).map(|v| comments(&v)).unwrap_or_else(|e| format!("Its comments can't be read: {e}")));
            let more = if near { api().get(&format!("/youtube/related/{bare}")).ok().map(|v| v.list("items").to_vec()) } else { None };
            (video, said, more.unwrap_or_default())
        },
        move |(video, said, more): (Result<Value, String>, Option<String>, Vec<Value>)| {
            let text = match video {
                Ok(v) => sheet(&v, &known),
                Err(e) if known.is_null() => return done(Err(e)),
                Err(_) => sheet(&Value::Null, &known),
            };
            done(Ok(Whole { text: lined([said.unwrap_or_default(), text], "\n\n"), within: more.iter().take(8).map(row).collect() }));
        },
    );
}

fn read_channel(cid: &str, about: &str, done: Done<Whole>) {
    let sort = sort_of(&mut Wish::of(about)).unwrap_or(Sort::Newest);
    let sub = store::sub_for(cid);
    let cid = cid.to_string();
    pool::interactive(
        move || videos_of(&cid, sort),
        move |r: Result<Vec<Value>, String>| {
            done(r.map(|all| {
                let name = sub.as_ref().map(|s| s.s("display_name").to_string()).or_else(|| all.first().map(|i| who(i).to_string())).unwrap_or_default();
                Whole {
                    text: format!("{name}, a YouTube channel{}. Its videos, {}, are listed after this.", if sub.is_some() { " the user follows" } else { " the user doesn't follow" }, sort.words()),
                    within: all.iter().take(10).map(row).collect(),
                }
            }))
        },
    );
}

fn read_playlist(pid: &str, done: Done<Whole>) {
    let path = format!("/youtube/playlist/{}", seg(pid));
    pool::interactive(
        move || api().get(&path),
        move |r: Result<Value, String>| {
            done(r.map(|v| {
                let all = v.list("items");
                let sum: f64 = all.iter().filter_map(|i| i.at("extra").f("length_seconds")).sum();
                Whole {
                    text: format!("{}, a YouTube playlist by {}: {}, {} in all. The first are listed after this, in order.", v.s("title"), v.s("author"), fmt::plural_of(all.len(), "video", "videos"), fmt::span(sum)),
                    within: all.iter().take(10).map(row).collect(),
                }
            }))
        },
    );
}

/// The first of some videos, on the player.
fn play_first(what: String, asked: impl FnOnce() -> Result<Vec<Value>, String> + Send + 'static, done: Done<String>) {
    pool::interactive(asked, move |r: Result<Vec<Value>, String>| {
        done(match r.map(|all| all.into_iter().find(|i| !matches!(i.at("extra").s("live_status"), "is_upcoming"))) {
            Ok(Some(i)) => {
                let said = format!("\"{}\" by {} is playing: {what}.", i.s("title"), who(&i));
                row(&i);
                player::play(i, None);
                Ok(said)
            }
            Ok(None) => Err("There's no video in it to play.".into()),
            Err(e) => Err(e),
        });
    });
}

impl Source for Knows {
    fn dated(&self) -> &'static str {
        "published "
    }
    fn holds(&self) -> &'static str {
        "YouTube: new videos from the channels they follow and what they watched; any other video, channel or playlist, with its description, chapters and comments"
    }
    fn also(&self) -> &'static str {
        "youtube, video, channel, clip, playlist"
    }
    fn names(&self) -> Vec<String> {
        store::subs().iter().map(|s| s.s("display_name").to_string()).filter(|n| !n.is_empty()).collect()
    }
    fn lists(&self) -> &'static [List] {
        const LISTS: [List; 3] = [
            List { key: "channels", name: "the channels they follow", also: "channels, subscribed channels, subscriptions, subscribed, subscribed to, followed channels, follow, following, creators, youtubers" },
            List { key: "history", name: "the videos they watched, the last one first", also: "history, watch history, watched, seen, been watching" },
            List { key: "unfinished", name: "the videos they're part way through", also: "unfinished, continue, continue watching, part way, half watched, left off" },
        ];
        &LISTS
    }
    fn list(&self, key: &str, most: usize, done: Done<Whole>) {
        let name = self.lists().iter().find(|l| l.key == key).map_or("", |l| l.name);
        match key {
            "channels" => {
                let mut all: Vec<Found> = store::subs()
                    .iter()
                    .filter(|s| s.s("source_id").starts_with("UC"))
                    .map(|s| Found { note: String::new(), ..of_channel(&json!({ "channel_id": s.s("source_id"), "title": s.s("display_name") }), 1.0) })
                    .collect();
                all.sort_by_key(|f| f.title.to_lowercase());
                done(Ok(Whole::list(name, all, most)));
            }
            "history" => pool::interactive(
                || api().get("/history?platform=youtube").map(|h| h.list("items").iter().map(|h| (h.i("watched_at").unwrap_or(0), history_item(h))).collect::<Vec<_>>()),
                move |r| {
                    done(r.map(|all: Vec<(i64, Value)>| {
                        let all = all.iter().map(|(at, i)| Found { note: format!("watched {}", fmt::ago(*at)), ..listed(i, 1.0) }).collect();
                        Whole::list(name, all, most)
                    }))
                },
            ),
            _ => {
                let all = D.with(|d| d.borrow().cont.iter().map(|i| found(i, &[], 1.0)).collect());
                done(Ok(Whole::list(name, all, most)));
            }
        }
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        let all = all();
        let words = ask.words.clone();
        let channels: Vec<Found> = store::subs()
            .iter()
            .filter(|s| s.s("source_id").starts_with("UC"))
            .map(|s| (fit(&ask.words, s.s("display_name"), "channel", ""), s))
            .filter(|(score, s)| *score > 0.0 && ask.words.iter().any(|w| fit(std::slice::from_ref(w), s.s("display_name"), "", "") > 0.0))
            .map(|(score, s)| of_channel(&json!({ "channel_id": s.s("source_id"), "title": s.s("display_name") }), score))
            .collect();
        pool::interactive(
            move || {
                // what was watched is only here once its page was opened
                let watched = api().get("/history?platform=youtube").map(|h| h.list("items").to_vec()).unwrap_or_default();
                let mut hits: Vec<(f32, Value)> = all.into_iter().map(|i| (fit(&words, i.s("title"), who(&i), about(&i)), i)).filter(|(s, _)| *s > 0.0).collect();
                let old: Vec<(f32, Value)> = watched
                    .into_iter()
                    .filter(|h| !hits.iter().any(|(_, i)| i.s("id") == h.s("item_id")))
                    .map(|h| (fit(&words, h.s("title"), h.s("source_name"), ""), h))
                    .filter(|(s, _)| *s > 0.0)
                    .collect();
                hits.sort_by(|a, b| b.0.total_cmp(&a.0));
                hits.truncate(40);
                (hits, old)
            },
            move |(hits, old): (Vec<(f32, Value)>, Vec<(f32, Value)>)| {
                let mut out = channels;
                for (s, i) in &hits {
                    store::remember(i);
                    out.push(found(i, &ask.words, *s));
                }
                for (s, h) in &old {
                    let when = h.i("watched_at").unwrap_or(0);
                    let f = listed(&history_item(h), *s);
                    out.push(Found { note: lined([if when > 0 { format!("watched {}", fmt::ago(when)) } else { "watched".into() }, f.note.replace("watched", "")], ", "), ..f });
                }
                done(Ok(ranked(out, &ask)));
            },
        );
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // on air now, what you're part way through, then what's new
        let (live, cont, mut new) = D.with(|d| {
            let d = d.borrow();
            (d.live.clone(), d.cont.clone(), d.feed.clone())
        });
        new.retain(|i| i.i("published_at").unwrap_or(0) >= ask.since && store::ratio(i.s("id")) < 0.05);
        new.sort_by_key(|i| std::cmp::Reverse(i.i("published_at").unwrap_or(0)));
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for i in live.iter().take(2).chain(cont.iter().take(2)).chain(&new) {
            if out.len() < ask.most && seen.insert(i.s("id").to_string()) {
                store::remember(i);
                out.push(found(i, &[], 1.0));
            }
        }
        done(Ok(out));
    }
    fn read(&self, id: &str, about: &str, done: Done<Whole>) {
        match id.split_once(':') {
            Some(("channel", cid)) => read_channel(cid, about, done),
            Some(("playlist", pid)) => read_playlist(pid, done),
            _ => read_video(id, about, done),
        }
    }
    /// A video has no page but the player.
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        if id.starts_with("channel:") || id.starts_with("playlist:") {
            nav::go(id);
            return Ok(());
        }
        match known(id) {
            Some(i) => player::play(i, None),
            None => player::open_video(id.strip_prefix("yt:").unwrap_or(id), None),
        }
        Ok(())
    }
    fn play(&self, id: &str, _which: Option<i64>, done: Done<String>) {
        match id.split_once(':') {
            Some(("channel", cid)) => {
                let cid = cid.to_string();
                play_first("the channel's newest video".into(), move || videos_of(&cid, Sort::Newest), done);
            }
            Some(("playlist", pid)) => {
                let path = format!("/youtube/playlist/{}", seg(pid));
                play_first("the first of the playlist".into(), move || api().get(&path).map(|v| v.list("items").to_vec()), done);
            }
            _ => done(self.open(id, "").map(|()| match known(id) {
                Some(i) => format!("\"{}\" by {} is playing.", i.s("title"), who(&i)),
                None => "The video is playing.".into(),
            })),
        }
    }
    fn pages(&self) -> Vec<Page> {
        vec![
            Page::at("Today", "videos, home, start, youtube", "today"),
            Page::at("Latest videos", "latest, new videos, newest videos, subscriptions, uploads", "latest"),
            Page::at("Live videos", "live, live now, streams, on air", "live"),
            Page::at("Watch history", "history, watched, watched videos", "history"),
            Page::with("Search YouTube", "search, find, results, search results, youtube search, youtube search results, search videos", "what to search for", |_, rest| {
                let mut w = Wish::of(rest);
                w.any(&["youtube", "results"]);
                search(&w.rest());
            }),
        ]
    }
    fn keep(&self, id: &str) -> Option<Value> {
        known(id)
    }
    fn afar(&self, id: &str) -> Option<Value> {
        if id.starts_with("channel:") || id.starts_with("playlist:") {
            return Some(json!({ "route": id }));
        }
        let v = id.strip_prefix("yt:").unwrap_or(id);
        self.keep(id).or_else(|| Some(json!({ "id": format!("yt:{v}"), "platform": "youtube", "url": format!("https://www.youtube.com/watch?v={v}"), "extra": { "video_id": v } })))
    }
    fn site(&self) -> Option<&'static str> {
        Some("YouTube")
    }
    fn facts(&self) -> &'static str {
        "subscribers, youtuber, youtube channel"
    }
    fn asks(&self) -> &'static str {
        "how tides work, newest videos from Veritasium, pottery channels, a lo-fi playlist"
    }
    fn by_name(&self, name: &str, done: Done<Vec<Found>>) {
        // "the video go on doll" isn't called "the video"
        let mut w = Wish::of(name);
        let video = w.any(&["the video", "video", "the clip", "clip", "the song"]);
        let name = if video && !w.name().is_empty() { w.name() } else { name.to_string() };
        let follows = self.names();
        pool::interactive(
            move || {
                // "the newest Veritasium video" is one video
                if let Plan::Of(channel, sort) = plan(&name)
                    && let Some(c) = channel_called(&channel)?
                    && let Some(first) = videos_of(c.s("channel_id"), sort)?.first()
                {
                    return Ok(vec![Found { score: 4.5, ..row(first) }]);
                }
                // among all it has, YouTube often leaves out the channel itself
                let channels = std::thread::spawn({
                    let name = name.clone();
                    move || if video { Ok(Value::Null) } else { ask_youtube(&name, "channel") }
                });
                let all = ask_youtube(&name, "");
                let channels = channels.join().unwrap_or_else(|_| Err("It stopped.".into()));
                match (all, channels) {
                    (Err(e), Err(_)) => Err(e),
                    (all, channels) => Ok(by_name_of(&name, &all.unwrap_or_default(), &channels.unwrap_or_default(), &follows)),
                }
            },
            done,
        );
    }
    fn look_up(&self, words: &str, done: Done<Whole>) {
        let words = words.to_string();
        pool::interactive(
            move || search_for(&words),
            move |r: Result<Answer, String>| {
                done(r.map(|a| match a {
                    Answer::Channel(c, sort, videos) => {
                        let mut within = vec![of_channel(&c, 3.0)];
                        within.extend(videos.iter().take(8).map(row));
                        Whole { text: format!("The channel {} ({}) and its videos, {}:", c.s("title"), c.s("subscribers"), sort.words()), within }
                    }
                    Answer::Mixed(q, v) => {
                        let within = mixed(&q, &v);
                        // "the newest" of these isn't the first
                        let text = match within.first() {
                            Some(c) if c.id.starts_with("channel:") && within.len() > 1 => format!("The channel, then videos YouTube finds for its name, in no order of time. For its newest, look up \"newest videos from {}\".", c.title),
                            _ => String::new(),
                        };
                        Whole { text, within }
                    }
                }))
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_is_understood() {
        assert_eq!(plan("newest video from Veritasium"), Plan::Of("Veritasium".into(), Sort::Newest));
        assert_eq!(plan("Veritasium's latest videos"), Plan::Of("Veritasium".into(), Sort::Newest));
        assert_eq!(plan("most popular videos of Tom Scott"), Plan::Of("Tom Scott".into(), Sort::Popular));
        assert_eq!(plan("pottery channels"), Plan::Channels("pottery".into()));
        assert_eq!(plan("a lo-fi playlist on YouTube"), Plan::Playlists("lo fi".into()));
        for q in ["latest news about the eclipse", "how to make the best bread video", "First Man trailer", "new year in Kyoto"] {
            assert_eq!(plan(q), Plan::Any(q.into()));
        }
    }

    #[test]
    fn a_video_is_told_in_sentences() {
        let v = json!({ "title": "A bowl", "author": "Clay", "published_at": 1_600_000_000, "duration": 632.0, "view_count": 12345, "description": "On the wheel.",
            "chapters": [{ "start": 0.0, "title": "Clay" }, { "start": 95.0, "title": "Glaze" }] });
        let t = sheet(&v, &Value::Null);
        for part in ["A YouTube video by Clay.", "10:32 long, 12K views", "Chapters: 0:00 Clay; 1:35 Glaze.", "On the wheel."] {
            assert!(t.contains(part), "no {part:?} in\n{t}");
        }
        let c = json!({ "comments": [{ "author": "Ada", "score": 4, "body_html": "So <b>good</b>!<br>Tom &amp; I" }] });
        assert!(comments(&c).ends_with("- Ada (4 likes): So good! Tom & I"));
    }

    #[test]
    fn a_name_is_the_channel_before_a_video_about_it() {
        let all = json!({ "items": [{ "video_id": "aaaaaaaaaaa", "id": "yt:aaaaaaaaaaa", "title": "Why I left Kiln Notes", "author": "Someone" }], "channels": [], "playlists": [] });
        let channels = json!({ "items": [], "channels": [{ "channel_id": "UC1", "title": "Kiln Notes", "subscribers": "2K subscribers", "about": "" }], "playlists": [] });
        let f = by_name_of("Kiln Notes channel", &all, &channels, &[]);
        assert_eq!((f[0].id.as_str(), f[0].score > 4.0), ("channel:UC1", true));
        assert!(f[1].score < 3.0);
    }

    #[test]
    fn a_channel_they_follow_comes_before_a_copy() {
        let video = |id: &str, title: &str, by: &str| json!({ "video_id": id, "id": format!("yt:{id}"), "title": title, "author": by });
        let all = json!({ "items": [video("aaaaaaaaaaa", "Ada 'Kiln Song' lyrics", "Lyrics"), video("bbbbbbbbbbb", "[MV] Kiln Song / Ada", "Ada")], "channels": [], "playlists": [] });
        let first = |follows: &[String]| by_name_of("kiln song", &all, &Value::Null, follows)[0].from.clone();
        assert_eq!((first(&[]), first(&["Ada".into()])), ("Lyrics".to_string(), "Ada".to_string()));
    }

    #[test]
    fn a_channel_of_that_name_comes_first() {
        let v = json!({ "channels": [{ "channel_id": "UC1", "title": "Clay em casa" }, { "channel_id": "UC2", "title": "Clay" }] });
        let all = mixed("clay", &v);
        assert_eq!(all.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["channel:UC2", "channel:UC1"]);
    }
}

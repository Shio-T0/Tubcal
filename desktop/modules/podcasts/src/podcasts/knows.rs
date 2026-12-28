//! What Podcasts can tell somebody who asks: the shows you follow, their
//! episodes and notes, the transcripts kept here, and the moments you marked;
//! and any other show or episode that's in Apple's directory.
//!
//! An id is an episode's number, "show:<number>", "feed:<address>" for a show of
//! the directory's, or "in:<address>␟<guid>" for an episode there.

use super::*;
use crate::backend::{self, Episode, Show, Wanted};
use tubcal_core::ask::{self, Ask, Done, Found, List, Page, Source, Whole, Wish, around, fit, ranked, short};

pub struct Knows;

fn found(e: &Episode, words: String, score: f32) -> Found {
    Found {
        id: e.id.to_string(),
        title: short(&e.title, 140),
        from: e.show.clone(),
        at: e.published_at,
        words,
        note: if e.heard {
            "heard".into()
        } else if e.position > 30.0 && e.duration > 0.0 {
            format!("{} left", fmt::span((e.duration - e.position).max(0.0)))
        } else if e.fresh {
            "new".into()
        } else {
            String::new()
        },
        score,
    }
}

/// What an id is of.
#[derive(Clone, Debug, PartialEq)]
enum Thing {
    Episode(i64),
    Show(i64),
    Feed(String),
    Listed(String, String),
}

fn thing(id: &str) -> Result<Thing, String> {
    let gone = || "That isn't a podcast.".to_string();
    match id.split_once(':') {
        Some(("show", n)) => n.parse().map(Thing::Show).map_err(|_| gone()),
        Some(("feed", url)) => Ok(Thing::Feed(url.into())),
        Some(("in", rest)) => rest.split_once('\u{1f}').map(|(f, g)| Thing::Listed(f.into(), g.into())).ok_or_else(gone),
        _ => id.parse().map(Thing::Episode).map_err(|_| gone()),
    }
}

impl Thing {
    /// What it is in the database, once its feed was read if it wasn't yet. Off the
    /// interface thread.
    fn here(self) -> Result<Thing, String> {
        Ok(match self {
            Thing::Feed(url) => Thing::Show(api().podcast_open(&url, false)?),
            Thing::Listed(url, guid) => {
                let show = api().podcast_open(&url, false)?;
                match api().episode_by_guid(show, &guid)? {
                    Some(id) => Thing::Episode(id),
                    None => Thing::Show(show),
                }
            }
            t => t,
        })
    }
}

fn of_show(s: &Show, score: f32) -> Found {
    Found {
        id: format!("show:{}", s.id),
        title: s.title.clone(),
        from: s.author.clone(),
        words: [fmt::plural_of(s.episodes.max(0) as usize, "episode", "episodes"), if s.latest_at > 0 { format!("the last one {}", fmt::ago(s.latest_at)) } else { String::new() }, short(&backend::plain(&s.about), 160)]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(". "),
        note: if s.followed { "a podcast they follow".into() } else { "a podcast".into() },
        score,
        ..Default::default()
    }
}

fn read_episode(id: i64) -> Result<Whole, String> {
    let e = api().episode(id)?;
    let mut out = format!("{} ({}), published {}, {} long\n\n{}", e.title, e.show, fmt::date(e.published_at), fmt::span(e.duration), backend::plain(&api().episode_notes(id)?.0));
    for m in api().podcast_marks(Some(id))? {
        out.push_str(&format!("\n\nYou marked {}: {} {}", fmt::length(m.at), m.note, m.said));
    }
    // only a transcript that's kept here already
    if let Some(words) = api().transcript_kept(id)? {
        out.push_str(&format!("\n\nWhat was said:\n{words}"));
    }
    Ok(out.into())
}

fn read_show(id: i64, about: &str) -> Result<Whole, String> {
    let s = api().podcast(id)?;
    let mut w = Wish::of(about);
    let wanted = Wanted { oldest_first: w.any(&["oldest", "first", "beginning", "start"]), unheard: w.any(&["unheard", "not heard"]), ..Default::default() };
    let (all, _) = api().podcast_episodes(id, &wanted, 0, 10)?;
    let text = format!(
        "{}, a podcast by {}{}. {}{}.\n{}\nIts episodes, the {} first, are listed after this.",
        s.title,
        if s.author.is_empty() { "somebody not named" } else { &s.author },
        if s.followed { " the user follows" } else { " the user doesn't follow" },
        fmt::plural_of(s.episodes.max(0) as usize, "episode", "episodes"),
        if s.followed { format!(", {} not heard", s.unheard) } else { String::new() },
        short(&backend::plain(&s.about), 900),
        if wanted.oldest_first { "oldest" } else { "newest" },
    );
    Ok(Whole { text, within: all.iter().map(|e| found(e, short(&e.gist, 140), 1.0)).collect() })
}

/// Words for the directory, and whether an episode is wanted and not a show.
fn plan(words: &str) -> (String, bool) {
    let mut w = Wish::of(words);
    let episodes = w.any(&["episodes", "episode"]);
    let about = w.after(&["podcasts about", "podcast about", "podcasts on", "shows about", "about", "on"], &[]);
    w.any(&["podcasts", "podcast", "shows", "show"]);
    let rest = about.unwrap_or_else(|| w.name());
    (if rest.is_empty() { words.trim().to_string() } else { rest }, episodes)
}

/// "the newest episode of Radiolab": the show it's of.
fn newest_of(words: &str) -> Option<String> {
    let mut w = Wish::of(words);
    if !w.any(&["newest", "latest", "most recent", "last", "new"]) || w.has("about") {
        return None;
    }
    w.any(&["episodes", "episode"]);
    w.any(&["the podcast", "podcast", "show"]);
    w.any(&["of", "from", "by", "on"]);
    Some(w.name()).filter(|n| !n.is_empty())
}

/// The show a name means, and others called the same. Many have the name of a known
/// one: that has the most episodes, or the latest, when the directory's order doesn't say.
fn the_one(all: Vec<backend::Found>, name: &str) -> Option<(backend::Found, Vec<String>)> {
    let best = all.iter().map(|s| ask::called(&s.title, name)).fold(0.0, f32::max);
    if best < 2.0 {
        return None;
    }
    let mut same: Vec<backend::Found> = all.into_iter().filter(|s| ask::called(&s.title, name) >= best).collect();
    same.sort_by_key(|s| std::cmp::Reverse(weight(s.episodes, s.latest_at)));
    let first = same.remove(0);
    Some((first, same.iter().take(3).map(|s| format!("{} by {}", s.title, s.author)).collect()))
}

/// How much of a podcast it is: one that still comes out, and has for long.
fn weight(episodes: i64, latest_at: i64) -> i64 {
    let alive = latest_at > fmt::now() - 120 * 86_400;
    episodes.min(3000) + if alive { 100 } else { 0 }
}

fn directory(words: &str, country: &str) -> Result<Whole, String> {
    if let Some(name) = newest_of(words)
        && let Some((s, more)) = the_one(api().directory_search(&name, country)?, &name)
        && let Thing::Show(id) = Thing::Feed(s.feed_url).here()?
    {
        let mut w = read_show(id, "")?;
        if !more.is_empty() {
            w.text.push_str(&format!("\n(Other podcasts go by that name too: {}.)", more.join("; ")));
        }
        return Ok(w);
    }
    let (q, episodes) = plan(words);
    if episodes {
        let all = api().directory_episodes(&q, country)?;
        let within = all.into_iter().take(8).map(|e| Found { id: format!("in:{}\u{1f}{}", e.feed_url, e.guid), title: short(&e.title, 140), from: e.show, at: e.published_at, words: format!("{} long. {}", fmt::span(e.duration), short(&e.about, 180)), note: String::new(), score: 1.0 }).collect();
        return Ok(Whole { text: String::new(), within });
    }
    let mut all = api().directory_search(&q, country)?;
    all.sort_by_key(|s| if ask::same(&s.title, &q) { -1 - weight(s.episodes, s.latest_at) } else { 0 });
    let within = all
        .into_iter()
        .take(8)
        .map(|s| Found {
            id: format!("feed:{}", s.feed_url),
            title: s.title,
            from: s.author,
            words: [s.genre, fmt::plural_of(s.episodes.max(0) as usize, "episode", "episodes"), if s.latest_at > 0 { format!("the last one {}", fmt::ago(s.latest_at)) } else { String::new() }].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "),
            note: "a podcast".into(),
            score: 1.0,
            ..Default::default()
        })
        .collect();
    Ok(Whole { text: String::new(), within })
}

impl Source for Knows {
    fn dated(&self) -> &'static str {
        "published "
    }
    fn holds(&self) -> &'static str {
        "podcasts: the shows they follow, episodes, what was said in them, marked moments; and any other podcast there is"
    }
    fn at_once(&self) -> bool {
        true
    }
    fn also(&self) -> &'static str {
        "podcast, episode"
    }
    fn names(&self) -> Vec<String> {
        api().podcasts().map(|all| all.into_iter().filter(|s| s.followed).map(|s| s.title).collect()).unwrap_or_default()
    }
    fn lists(&self) -> &'static [List] {
        const LISTS: [List; 2] = [
            List { key: "shows", name: "the podcasts they follow", also: "shows, follow, following, followed, subscribed, subscribed to, subscriptions" },
            List { key: "started", name: "the episodes they've begun, the last one heard first", also: "started, begun, unfinished, continue, been hearing, been listening, listening, hearing, history" },
        ];
        &LISTS
    }
    fn list(&self, key: &str, most: usize, done: Done<Whole>) {
        let shows = key == "shows";
        let name = self.lists().iter().find(|l| l.key == key).map_or("", |l| l.name);
        pool::interactive(
            move || {
                let all = if shows { api().podcasts()?.iter().filter(|s| s.followed).map(|s| of_show(s, 1.0)).collect() } else { api().episodes_started()?.iter().map(|e| found(e, short(&e.gist, 100), 1.0)).collect() };
                Ok(Whole::list(name, all, most))
            },
            done,
        );
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        pool::interactive(
            move || {
                let hits = api().episodes_about(&ask.words, ask.since, ask.most * 3)?;
                let mut out: Vec<Found> = hits.iter().map(|(e, text)| found(e, around(&ask.words, text, 240), fit(&ask.words, &e.title, &e.show, text))).collect();
                // a show asked for by its name comes before its episodes
                for s in api().podcasts()?.iter().filter(|s| s.followed) {
                    let score = fit(&ask.words, &s.title, &format!("{} podcast show", s.author), "");
                    if ask.words.iter().any(|w| fit(std::slice::from_ref(w), &s.title, "", "") > 0.0) {
                        out.push(of_show(s, score + 0.2));
                    }
                }
                Ok(ranked(out, &ask))
            },
            done,
        );
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        pool::interactive(
            move || {
                // the one you were hearing, then what's new
                let mut all = api().episodes_started()?;
                all.truncate(2);
                for e in api().episodes_new()? {
                    if !all.iter().any(|x| x.id == e.id) && e.published_at >= ask.since {
                        all.push(e);
                    }
                }
                all.truncate(ask.most);
                Ok(all.iter().map(|e| found(e, short(&e.gist, 140), 1.0)).collect())
            },
            done,
        );
    }
    fn read(&self, id: &str, about: &str, done: Done<Whole>) {
        let (t, about) = (thing(id), about.to_string());
        pool::interactive(
            move || match t?.here()? {
                Thing::Show(id) => read_show(id, &about),
                Thing::Episode(id) => read_episode(id),
                _ => Err("It can't be read.".into()),
            },
            done,
        );
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        let go = |t: &Thing| match t {
            Thing::Show(id) => nav::go(&format!("podcast:{id}")),
            Thing::Episode(id) => nav::go(&format!("listening:{id}")),
            _ => {}
        };
        match thing(id)? {
            t @ (Thing::Show(_) | Thing::Episode(_)) => go(&t),
            t => {
                let from = nav::current();
                pool::interactive(
                    move || t.here(),
                    move |r| match r {
                        // you may have gone somewhere else while it was read
                        Ok(t) if nav::current() == from => go(&t),
                        Ok(_) => {}
                        Err(e) => toast::bad(&e),
                    },
                );
            }
        }
        Ok(())
    }
    fn play(&self, id: &str, which: Option<i64>, done: Done<String>) {
        let t = thing(id);
        pool::interactive(
            move || {
                let id = match t?.here()? {
                    Thing::Episode(id) => id,
                    Thing::Show(show) => {
                        let (all, _) = api().podcast_episodes(show, &Wanted::default(), 0, if which.is_some() { 5000 } else { 1 })?;
                        match which {
                            Some(n) => all.iter().find(|e| e.number == n).ok_or_else(|| format!("The show has no episode numbered {n}."))?.id,
                            None => all.first().ok_or("The show has no episodes yet.")?.id,
                        }
                    }
                    _ => return Err("It can't be played.".to_string()),
                };
                api().episode(id)
            },
            move |r: Result<Episode, String>| {
                done(r.map(|e| {
                    sound::play(e.id, None);
                    format!("The episode \"{}\" of {}, published {}, is playing.", e.title, e.show, fmt::date(e.published_at))
                }))
            },
        );
    }
    fn afar(&self, id: &str) -> Option<Value> {
        let (feed, guid) = match thing(id).ok()? {
            Thing::Show(n) => (api().podcast(n).ok()?.feed_url, String::new()),
            Thing::Episode(n) => api().episode_ref(n).ok()?,
            Thing::Feed(url) => (url, String::new()),
            Thing::Listed(url, guid) => (url, guid),
        };
        // one that's read from a folder here has no address
        feed.starts_with("http").then(|| json!({ "platform": "podcast", "extra": { "kind": "podcast", "feed": feed, "guid": guid } }))
    }
    fn pages(&self) -> Vec<Page> {
        vec![
            Page::at("Podcasts", "home, new episodes, start", "podcasts"),
            Page::at("Podcast shows", "shows, followed shows, followed podcasts, subscriptions", "podcasts-shows"),
            Page::at("Marked moments", "moments, marks, notes", "podcasts-moments"),
            Page::at("Kept episodes", "kept, downloads, downloaded episodes", "podcasts-kept"),
            Page::with("Find podcasts", "find, search, search podcasts, directory, popular podcasts, top podcasts", "what to search for", |_, rest| {
                let mut w = Wish::of(rest);
                w.any(&["podcasts", "podcast"]);
                find::look_for(&w.rest());
            }),
        ]
    }
    fn site(&self) -> Option<&'static str> {
        Some("Apple's podcast directory")
    }
    fn asks(&self) -> &'static str {
        "podcasts about history, episodes about sleep"
    }
    fn by_name(&self, name: &str, done: Done<Vec<Found>>) {
        let name = name.to_string();
        self.look_up(
            &name.clone(),
            Box::new(move |r| {
                done(r.map(|w| {
                    let newest = newest_of(&name).is_some() && !w.text.is_empty();
                    let mut all = w.within;
                    for (i, f) in all.iter_mut().enumerate() {
                        // "the newest episode of Radiolab" is one episode
                        f.score = if newest && i == 0 { 4.5 } else { ask::called(&f.title, &name) };
                    }
                    all.sort_by(|a, b| b.score.total_cmp(&a.score));
                    all
                }))
            }),
        );
    }
    fn look_up(&self, words: &str, done: Done<Whole>) {
        let (words, country) = (words.to_string(), prefs().country.to_lowercase());
        pool::interactive(move || directory(&words, &country), done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_is_understood() {
        assert_eq!(plan("podcasts about the Roman empire"), ("the Roman empire".into(), false));
        assert_eq!(plan("episodes about sleep"), ("sleep".into(), true));
        assert_eq!(plan("Hardcore History"), ("Hardcore History".into(), false));
    }

    #[test]
    fn the_newest_is_of_a_show() {
        assert_eq!(newest_of("newest episode of the podcast Radiolab").as_deref(), Some("Radiolab"));
        assert_eq!(newest_of("Radiolab latest episode").as_deref(), Some("Radiolab"));
        assert_eq!((newest_of("Radiolab"), newest_of("new episodes about sleep")), (None, None));
    }

    #[test]
    fn an_id_says_what_it_is_of() {
        assert_eq!(thing("12"), Ok(Thing::Episode(12)));
        assert_eq!(thing("show:3"), Ok(Thing::Show(3)));
        assert_eq!(thing("feed:https://a.example/rss"), Ok(Thing::Feed("https://a.example/rss".into())));
        assert_eq!(thing("in:https://a.example/rss\u{1f}g:1"), Ok(Thing::Listed("https://a.example/rss".into(), "g:1".into())));
        assert!(thing("show:x").is_err());
    }
}

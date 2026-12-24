//! Finding shows: Apple's directory (search, and what's listened to most in a
//! country), a feed's own address, and OPML files from other podcast apps.

use super::{art, g, lists, prefs, set_pref, ss, sync, vm};
use crate::api::api;
use crate::images::{self, Size};
use crate::{Choice as Pick, PodFound, PodFoundEpisode, fmt, local, nav, pool, toast, ui};
use serde_json::json;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use crate::backend::{Found, FoundEpisode, GENRES, opml_feeds};

#[derive(Default)]
struct Data {
    token: u64,
    words: String,
    what: String,
    genre: i64,
    episodes: Vec<FoundEpisode>,
    /// What's listed now, so coming back doesn't ask again.
    shown: String,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data { what: "shows".into(), ..Default::default() });
    static FOUND: Rc<VecModel<PodFound>> = lists::watched(|r: &mut PodFound, url, img| lists::fill(&r.picture_url, &mut r.picture, url, img));
    static EPISODES: Rc<VecModel<PodFoundEpisode>> = lists::watched(|r: &mut PodFoundEpisode, url, img| lists::fill(&r.picture_url, &mut r.picture, url, img));
    static TYPING: slint::Timer = slint::Timer::default();
}

fn with<T>(f: impl FnOnce(&mut Data) -> T) -> T {
    D.with(|d| f(&mut d.borrow_mut()))
}

/// What was typed, when it's an address and not words to look for.
fn address(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    if ["http://", "https://", "feed://", "feed:", "pcast://", "podcast://", "itpc://"].iter().any(|p| t.to_lowercase().starts_with(p)) {
        return Some(t.to_string());
    }
    // example.org/feed, without its https://
    let (host, path) = t.split_once('/')?;
    (host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && !path.is_empty()).then(|| format!("https://{t}"))
}

/// The page, with these words looked for.
pub fn look_for(words: &str) {
    with(|d| d.words = words.trim().to_string());
    g().set_find_text(ss(words.trim()));
    if nav::current() == "podcasts-find" { list() } else { nav::go("podcasts-find") }
}

fn country_name(code: &str) -> String {
    crate::regions::region_name(code)
}

pub fn show(again: bool) {
    let pods = g();
    if again {
        pods.set_focus_find(pods.get_focus_find() + 1);
    }
    if pods.get_genres().row_count() == 0 {
        let pick = |k: String, l: &str| Pick { key: ss(k), label: ss(l), ..Default::default() };
        let mut rows = vec![pick("0".into(), "Everything")];
        rows.extend(GENRES.iter().map(|(id, n)| pick(id.to_string(), n)));
        pods.set_genres(vm(rows));
        pods.set_countries(vm(crate::regions::regions().into_iter().map(|(c, n)| pick(c, &n)).collect()));
    }
    country_shown();
    follows_shown();
    list();
}

fn country_shown() {
    let c = prefs().country;
    let pods = g();
    pods.set_country_name(ss(crate::regions::regions().into_iter().find(|x| x.0 == c).map(|x| x.1).unwrap_or_else(|| c.clone())));
    pods.set_country(ss(c));
}

/// Which of the shows listed you follow.
fn follows_shown() {
    FOUND.with(|m| {
        for i in 0..m.row_count() {
            let Some(mut r) = m.row_data(i) else { continue };
            let on = lists::followed(&r.feed);
            if r.followed != on {
                r.followed = on;
                m.set_row_data(i, r);
            }
        }
    });
}

enum Answer {
    Shows(Vec<Found>, bool),
    Episodes(Vec<FoundEpisode>),
}

/// Ask for what the page should list: the chart, or what the words find.
fn list() {
    let (words, what, genre) = with(|d| (d.words.trim().to_string(), d.what.clone(), d.genre));
    let country = prefs().country;
    let pods = g();
    let typed = address(&words);
    pods.set_address(ss(typed.as_deref().unwrap_or("")));
    pods.set_address_error(ss(""));
    if typed.is_some() {
        pods.set_finding(false);
        return;
    }
    let key = format!("{words}\n{what}\n{genre}\n{country}");
    if with(|d| d.shown == key) && pods.get_find_error().is_empty() {
        return;
    }
    let token = with(|d| {
        d.token += 1;
        d.shown = key;
        d.token
    });
    pods.set_finding(true);
    pods.set_find_error(ss(""));
    let chart = words.is_empty();
    let (w, c) = (words.clone(), country.to_lowercase());
    pool::interactive(
        move || match (chart, what.as_str()) {
            (true, _) => api().directory_top(&c, genre).map(|l| Answer::Shows(l, true)),
            (_, "episodes") => api().directory_episodes(&w, &c).map(Answer::Episodes),
            _ => api().directory_search(&w, &c).map(|l| Answer::Shows(l, false)),
        },
        move |r| {
            if with(|d| d.token) != token {
                return;
            }
            let pods = g();
            pods.set_finding(false);
            match r {
                Ok(Answer::Shows(list, ranked)) => {
                    let n = list.len();
                    pods.set_find_note(ss(if ranked {
                        format!("Listened to most in {}", country_name(&country))
                    } else if n == 0 {
                        format!("No shows for “{words}” in {}", country_name(&country))
                    } else {
                        format!("{} for “{words}”", fmt::plural_of(n, "show", "shows"))
                    }));
                    EPISODES.with(|m| m.set_vec(Vec::new()));
                    FOUND.with(|m| sync(m, list.iter().enumerate().map(|(i, f)| found_row(f, if ranked { i + 1 } else { 0 })).collect()));
                }
                Ok(Answer::Episodes(list)) => {
                    let n = list.len();
                    pods.set_find_note(ss(if n == 0 { format!("No episodes for “{words}”") } else { format!("{} for “{words}”", fmt::plural_of(n, "episode", "episodes")) }));
                    FOUND.with(|m| m.set_vec(Vec::new()));
                    EPISODES.with(|m| sync(m, list.iter().map(episode_row).collect()));
                    with(|d| d.episodes = list);
                }
                Err(e) => {
                    pods.set_find_error(ss(e));
                    with(|d| d.shown.clear());
                }
            }
        },
    );
}

fn found_row(f: &Found, rank: usize) -> PodFound {
    let picture = art(&f.image);
    let mut note = Vec::new();
    if !f.genre.is_empty() {
        note.push(f.genre.clone());
    }
    if f.episodes > 0 {
        note.push(fmt::plural_of(f.episodes as usize, "episode", "episodes"));
    }
    if f.latest_at > 0 && fmt::now() - f.latest_at > 200 * 86400 {
        note.push(format!("quiet since {}", fmt::date(f.latest_at)));
    }
    PodFound {
        feed: ss(&f.feed_url),
        title: ss(&f.title),
        author: ss(&f.author),
        picture: images::get(&picture, Size::Thumb),
        picture_url: ss(picture),
        note: ss(note.join(", ")),
        rank: rank as i32,
        followed: lists::followed(&f.feed_url),
        busy: false,
    }
}

fn episode_row(e: &FoundEpisode) -> PodFoundEpisode {
    let picture = art(&e.image);
    let mut note = vec![fmt::ago(e.published_at)];
    if e.duration > 0.0 {
        note.push(fmt::span(e.duration));
    }
    note.retain(|n| !n.is_empty());
    PodFoundEpisode {
        title: ss(&e.title),
        show: ss(&e.show),
        about: ss(&e.about),
        picture: images::get(&picture, Size::Thumb),
        picture_url: ss(picture),
        note: ss(note.join(", ")),
        busy: false,
    }
}

fn busy(feed: &str, on: bool) {
    FOUND.with(|m| {
        for i in 0..m.row_count() {
            if let Some(mut r) = m.row_data(i).filter(|r| r.feed == feed) {
                r.busy = on;
                m.set_row_data(i, r);
            }
        }
    });
}

/// Read a feed and open the show's page.
fn open_found(feed: String) {
    busy(&feed, true);
    let asked = feed.clone();
    pool::interactive(
        move || api().podcast_open(&asked, false),
        move |r| {
            busy(&feed, false);
            match r {
                // you may have gone somewhere else while it was read
                Ok(id) if ui().global::<crate::Nav>().get_page() == "podcasts-find" => nav::go(&format!("podcast:{id}")),
                Ok(_) => {}
                Err(e) => toast::bad(&e),
            }
        },
    );
}

fn follow_found(feed: String) {
    let on = !lists::followed(&feed);
    busy(&feed, true);
    let asked = feed.clone();
    pool::interactive(
        move || {
            let id = api().podcast_open(&asked, false)?;
            api().podcast_follow(id, on)?;
            api().podcast(id)
        },
        move |r| {
            busy(&feed, false);
            match r {
                Ok(show) => {
                    FOUND.with(|m| {
                        for i in 0..m.row_count() {
                            if let Some(mut r) = m.row_data(i).filter(|r| r.feed == feed) {
                                r.followed = on;
                                m.set_row_data(i, r);
                            }
                        }
                    });
                    lists::reload();
                    toast::say(&if on { format!("You follow {}", show.title) } else { format!("You no longer follow {}", show.title) });
                }
                Err(e) => toast::bad(&e),
            }
        },
    );
}

fn open_found_episode(i: i32) {
    let Some(e) = with(|d| d.episodes.get(i.max(0) as usize).cloned()) else { return };
    let mark = move |on: bool| {
        EPISODES.with(|m| {
            if let Some(mut r) = m.row_data(i as usize) {
                r.busy = on;
                m.set_row_data(i as usize, r);
            }
        })
    };
    mark(true);
    pool::interactive(
        move || {
            let show = api().podcast_open(&e.feed_url, false)?;
            Ok::<_, String>((show, api().episode_by_guid(show, &e.guid)?))
        },
        move |r| {
            mark(false);
            match r {
                Ok(_) if ui().global::<crate::Nav>().get_page() != "podcasts-find" => {}
                Ok((_, Some(id))) => nav::go(&format!("listening:{id}")),
                Ok((show, None)) => {
                    toast::say("The show's feed doesn't list this episode.");
                    nav::go(&format!("podcast:{show}"));
                }
                Err(e) => toast::bad(&e),
            }
        },
    );
}

fn open_address() {
    let pods = g();
    let url = pods.get_address().to_string();
    if url.is_empty() || pods.get_address_busy() {
        return;
    }
    pods.set_address_busy(true);
    pods.set_address_error(ss(""));
    pool::interactive(
        move || api().podcast_open(&url, true),
        |r| {
            let pods = g();
            pods.set_address_busy(false);
            match r {
                Ok(id) => nav::go(&format!("podcast:{id}")),
                Err(e) => pods.set_address_error(ss(e)),
            }
        },
    );
}

fn import_opml() {
    std::thread::spawn(|| {
        let Some(path) = rfd::FileDialog::new().set_title("Shows from another podcast app").add_filter("OPML", &["opml", "xml"]).pick_file() else { return };
        let tell = |t: String| {
            let _ = slint::invoke_from_event_loop(move || g().set_opml_note(ss(t)));
        };
        let small = path.metadata().is_ok_and(|m| m.is_file() && m.len() < 8 << 20);
        let text = small.then(|| std::fs::read(&path).ok()).flatten().map(|b| String::from_utf8_lossy(&b).into_owned());
        let feeds = text.as_deref().map(opml_feeds).unwrap_or_default();
        if feeds.is_empty() {
            tell("That file lists no shows.".into());
            return;
        }
        let n = feeds.len();
        let (next, done, bad) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..n.min(6) {
                s.spawn(|| {
                    while let Some(feed) = feeds.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let ok = api().podcast_open(feed, true).and_then(|id| api().podcast_follow(id, true));
                        if ok.is_err() {
                            bad.fetch_add(1, Ordering::Relaxed);
                        }
                        tell(format!("Reading {} of {n}", done.fetch_add(1, Ordering::Relaxed) + 1));
                    }
                });
            }
        });
        let bad = bad.into_inner();
        let mut said = format!("You follow {} from that file.", fmt::plural_of(n - bad, "show", "shows"));
        if bad > 0 {
            said.push_str(&format!(" {} couldn't be read.", fmt::plural_of(bad, "feed", "feeds")));
        }
        tell(said);
        let _ = slint::invoke_from_event_loop(|| {
            lists::reload();
            follows_shown();
        });
    });
}

fn export_opml() {
    pool::bg(
        || {
            let text = api().podcasts_opml()?;
            let downloads = local::home().join("Downloads");
            let dir = if downloads.is_dir() { downloads } else { local::home() };
            let path = dir.join("tubcal-podcasts.opml");
            std::fs::write(&path, text).map_err(|_| "The file couldn't be written.".to_string())?;
            Ok::<_, String>(path.to_string_lossy().replace(&*local::home().to_string_lossy(), "~"))
        },
        |r| g().set_opml_note(ss(r.map(|p| format!("Saved as {p}.")).unwrap_or_else(|e| e))),
    );
}

pub fn init() {
    let pods = g();
    pods.set_found(ModelRc::from(FOUND.with(Rc::clone)));
    pods.set_found_episodes(ModelRc::from(EPISODES.with(Rc::clone)));
    pods.on_find(|t, now| {
        with(|d| d.words = t.to_string());
        g().set_find_text(t);
        if now && !g().get_address().is_empty() {
            open_address();
            return;
        }
        let wait = if now { 0 } else { 420 };
        TYPING.with(|x| x.start(slint::TimerMode::SingleShot, Duration::from_millis(wait), list));
    });
    pods.on_pick_what(|k| {
        with(|d| d.what = k.to_string());
        g().set_find_what(k);
        list();
    });
    pods.on_pick_genre(|k| {
        with(|d| d.genre = k.parse().unwrap_or(0));
        g().set_genre(k);
        list();
    });
    pods.on_pick_country(|k| {
        set_pref("country", json!(k.as_str()));
        country_shown();
        super::settings_shown();
        list();
    });
    pods.on_open_found(|f| open_found(f.to_string()));
    pods.on_follow_found(|f| follow_found(f.to_string()));
    pods.on_open_found_episode(open_found_episode);
    pods.on_open_address(open_address);
    pods.on_import_opml(import_opml);
    pods.on_export_opml(export_opml);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_told_from_words() {
        for yes in ["https://example.org/feed", "http://a.b/x.xml", "feed://a.org/rss", "pcast://a.org/rss"] {
            assert_eq!(address(yes).as_deref(), Some(yes));
        }
        assert_eq!(address(" example.org/feed.xml ").as_deref(), Some("https://example.org/feed.xml"));
        for no in ["", "history", "the daily", "9/11", "ac/dc", "example.org", "a.b c/d", "./x", "x./y"] {
            assert_eq!(address(no), None, "{no}");
        }
    }
}

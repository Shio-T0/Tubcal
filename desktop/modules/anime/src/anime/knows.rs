//! What Anime can tell somebody who asks: your AniList list, where you are in
//! each show, and what airs when.

use super::*;
use tubcal_core::ask::{Ask, Done, Found, Source, around, fit, ranked};

pub struct Knows;

fn shelf_word(status: &str) -> &'static str {
    match status {
        "CURRENT" => "watching",
        "PLANNING" => "planned",
        "COMPLETED" => "finished",
        "PAUSED" => "paused",
        "DROPPED" => "dropped",
        "REPEATING" => "watching again",
        _ => "",
    }
}

/// "watched 5 of 12, episode 7 is out, episode 8 airs on Friday at 17:30".
fn stands(m: &Value) -> (String, String, Watch) {
    let (status, w, _) = watch_of(m);
    let mut out = Vec::new();
    if w.watched > 0 {
        out.push(if w.total > 0 { format!("watched {} of {}", w.watched, w.total) } else { format!("watched {}", w.watched) });
    }
    if w.left > 0 && status == "CURRENT" {
        out.push(format!("{} to watch, next is episode {}", fmt::plural_of(w.left as usize, "episode", "episodes"), w.next_n));
    }
    if w.airing_at > 0 {
        out.push(format!("episode {} airs {} at {}", w.airing_ep, fmt::day_label(w.airing_at), fmt::clock_at(w.airing_at)));
    }
    (shelf_word(&status).to_string(), out.join(", "), w)
}

fn found(m: &Value, words: &[String], score: f32) -> Found {
    let (shelf, stands, w) = stands(m);
    let when = m.i("year").or(m.i("start_year")).map(|y| y.to_string()).unwrap_or_default();
    Found {
        id: m.i("id").unwrap_or(0).to_string(),
        title: m.s("title").to_string(),
        from: [shape::format_word(m.s("format")).to_string(), when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "),
        // nothing is "too old" to be on a list
        at: 0,
        words: if stands.is_empty() { around(words, &shape::plain(m.s("description")), 160) } else { stands },
        note: if w.left > 0 && shelf == "watching" { "episodes to watch".into() } else { shelf },
        score,
    }
}

/// Your list's titles, each once.
fn listed() -> Vec<Value> {
    with(|d| d.entries.iter().map(|e| e.at("media").clone()).collect())
}

fn names(m: &Value) -> String {
    let genres = m.list("genres").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
    format!("{} {} {genres} anime", m.s("title_romaji"), m.s("title_native"))
}

fn number(id: &str) -> Result<i64, String> {
    id.parse().map_err(|_| "That isn't a title.".to_string())
}

/// A title by its id: the one known here, or AniList's.
fn title_of(id: i64, with: impl FnOnce(Result<Value, String>) + 'static) {
    if let Some(m) = with_details(id) {
        return with(Ok(m));
    }
    pool::interactive(move || api().get(&format!("/anime/media/{id}")), move |r: Result<Value, String>| {
        if let Ok(m) = &r {
            remember_media(m);
        }
        with(r)
    });
}

fn with_details(id: i64) -> Option<Value> {
    with(|d| d.details.get(&id).cloned())
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their anime list: where they are in each show, what they plan to watch, when episodes air"
    }
    fn trouble(&self) -> Option<String> {
        (!connected()).then(|| "AniList isn't linked (Settings → Anime), so there's no list to look at.".into())
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        let all = listed();
        let hits = all
            .iter()
            .map(|m| {
                let score = fit(&ask.words, &format!("{} {}", m.s("title"), m.s("title_romaji")), &names(m), "");
                (score, m)
            })
            .filter(|(s, _)| *s > 0.0)
            .map(|(s, m)| found(m, &ask.words, s))
            .collect();
        done(Ok(ranked(hits, &ask)));
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // what's out and not seen, then what airs soon
        let now = fmt::now();
        let mut all: Vec<(bool, i64, Found)> = listed()
            .iter()
            .filter_map(|m| {
                let (status, w, _) = watch_of(m);
                let soon = w.airing_at > now && w.airing_at < now + 7 * 86400;
                (matches!(status.as_str(), "CURRENT" | "REPEATING") && (w.left > 0 || soon)).then(|| (w.left == 0, if w.airing_at > 0 { w.airing_at } else { i64::MAX }, found(m, &[], 1.0)))
            })
            .collect();
        all.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        done(Ok(all.into_iter().take(ask.most).map(|(_, _, f)| f).collect()));
    }
    fn read(&self, id: &str, done: Done<String>) {
        let Ok(id) = number(id) else { return done(Err("That isn't a title.".into())) };
        title_of(id, move |r| {
            done(r.map(|m| {
                let (shelf, stands, _) = stands(&m);
                let genres = m.list("genres").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
                let studios = m.list("studios").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
                let mut out = format!("{} ({})\n{}, {genres}. By {studios}. AniList's score: {}%.", m.s("title"), m.s("title_romaji"), shape::format_word(m.s("format")), m.i("score").unwrap_or(0));
                if let Some(n) = m.i("episodes") {
                    out.push_str(&format!(" {n} episodes of {} minutes.", m.i("duration").unwrap_or(24)));
                }
                if !shelf.is_empty() || !stands.is_empty() {
                    out.push_str(&format!("\nYou and it: {}", [shelf, stands].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")));
                }
                out.push_str(&format!("\n\n{}", shape::plain(m.s("description"))));
                out
            }))
        });
    }
    fn open(&self, id: &str) -> Result<(), String> {
        nav::go(&format!("title:{}", number(id)?));
        Ok(())
    }
    /// Its next episode.
    fn play(&self, id: &str) -> Result<(), String> {
        let id = number(id)?;
        if media_of(id).is_none() {
            nav::go(&format!("title:{id}"));
            return Ok(());
        }
        play_next(id);
        Ok(())
    }
    fn keep(&self, id: &str) -> Option<Value> {
        media_of(id.parse().ok()?).map(|m| shape::title_item(&m))
    }
    fn site(&self) -> Option<&'static str> {
        Some("AniList")
    }
    fn look_up(&self, ask: Ask, done: Done<Vec<Found>>) {
        let path = format!("/anime/search{}", query(&[("q", &ask.words.join(" "))]));
        pool::interactive(
            move || api().get(&path),
            move |r: Result<Value, String>| {
                done(r.map(|v| {
                    v.list("items")
                        .iter()
                        .take(ask.most)
                        .enumerate()
                        .map(|(i, m)| {
                            if let Some(id) = m.i("id") {
                                with(|d| {
                                    d.known.entry(id).or_insert_with(|| m.clone());
                                });
                            }
                            // AniList's own order
                            found(m, &ask.words, 2.0 - i as f32 * 0.1)
                        })
                        .collect()
                }))
            },
        );
    }
}

//! What Films can tell somebody who asks: your watchlist, what you've seen and
//! what you thought of it. A film that isn't in your lists is Wikipedia's.

use super::*;
use tubcal_core::ask::{Ask, Done, Found, Source, around, fit, ranked, short};

pub struct Knows;

/// How a film stands with you: "on your watchlist, you gave it 8/10".
fn stands(d: &store::Data, id: i64) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = d.places.get(&id).filter(|p| p.dur > 60.0) {
        out.push(format!("stopped with {} left", fmt::span((p.dur - p.pos).max(0.0))));
    }
    if d.watchlist.iter().any(|m| m.id == id) {
        out.push("on your watchlist".into());
    }
    if let Some(at) = d.watched.get(&id).and_then(|w| w.iter().max()) {
        out.push(format!("watched {}", fmt::date(*at)));
    }
    if let Some(m) = d.ratings.iter().find(|m| m.id == id) {
        out.push(format!("you gave it {}/10", m.value));
    }
    if d.favourites.iter().any(|m| m.id == id) {
        out.push("a favourite".into());
    }
    out
}

/// When you last did something about it.
fn touched(d: &store::Data, id: i64) -> i64 {
    let marks = d.watchlist.iter().chain(&d.ratings).chain(&d.favourites).filter(|m| m.id == id).map(|m| m.at);
    marks.chain(d.places.get(&id).map(|p| p.at)).chain(d.watched.get(&id).into_iter().flatten().copied()).max().unwrap_or(0)
}

fn mine(d: &store::Data) -> Vec<i64> {
    let mut ids: Vec<i64> = d.places.keys().chain(d.watched.keys()).copied().chain(d.watchlist.iter().chain(&d.ratings).chain(&d.favourites).map(|m| m.id)).collect();
    ids.extend(d.files.iter().map(|f| f.id).filter(|id| *id != 0));
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn found(d: &store::Data, id: i64, words: &[String]) -> Option<Found> {
    let b = d.briefs.get(&id)?;
    let stands = stands(d, id);
    let about = format!("{} {} {}", b.genres.join(" "), stands.join(" "), b.year);
    Some(Found {
        id: id.to_string(),
        title: if b.year.is_empty() { b.title.clone() } else { format!("{} ({})", b.title, b.year) },
        from: b.director.clone(),
        at: touched(d, id),
        words: [b.genres.join(", "), if b.runtime > 0 { fmt::span(b.runtime as f64 * 60.0) } else { String::new() }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        note: stands.join(", "),
        score: fit(words, &b.title, &b.director, &about),
    })
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "their films: the watchlist, what they watched and when, their ratings"
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        done(Ok(ranked(store::read(|d| mine(d).into_iter().filter_map(|id| found(d, id, &ask.words)).collect()), &ask)));
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // what you're in the middle of, then the watchlist, the newest first
        let all = store::read(|d| {
            let mut ids: Vec<(bool, i64, i64)> = d.places.iter().map(|(id, p)| (false, -p.at, *id)).chain(d.watchlist.iter().map(|m| (true, -m.at, m.id))).collect();
            ids.sort_unstable();
            let mut seen = HashSet::new();
            ids.into_iter().filter(|(_, _, id)| seen.insert(*id)).filter_map(|(_, _, id)| found(d, id, &[])).take(ask.most).collect()
        });
        done(Ok(all));
    }
    fn read(&self, id: &str, done: Done<String>) {
        let Ok(n) = id.parse::<i64>() else { return done(Err("That isn't a film.".into())) };
        let f = known_or_brief(n);
        let yours = store::read(|d| stands(d, n)).join(", ");
        pool::interactive(
            move || {
                let words = if f.wiki.is_empty() { f.overview.clone() } else { lookup::intros(std::slice::from_ref(&f.wiki)).remove(&f.wiki).unwrap_or(f.overview.clone()) };
                let mut out = format!("{} ({}), directed by {}. {}", f.title, f.year, if f.maker.is_empty() { "someone not named here" } else { &f.maker }, f.genres.join(", "));
                if f.minutes > 0 {
                    out.push_str(&format!(". {} minutes", f.minutes));
                }
                if !yours.is_empty() {
                    out.push_str(&format!("\nYou and it: {yours}"));
                }
                out.push_str(&format!("\n\n{words}"));
                Ok(out)
            },
            done,
        );
    }
    fn open(&self, id: &str) -> Result<(), String> {
        nav::go(&format!("film:{id}"));
        Ok(())
    }
    fn play(&self, id: &str) -> Result<(), String> {
        title::play_best(id.parse().map_err(|_| "That isn't a film.")?);
        Ok(())
    }
    fn keep(&self, id: &str) -> Option<Value> {
        let f = known_or_brief(id.parse().ok()?);
        (!f.title.is_empty()).then(|| saved_item(&f))
    }
    fn site(&self) -> Option<&'static str> {
        Some("Wikipedia's films")
    }
    fn look_up(&self, ask: Ask, done: Done<Vec<Found>>) {
        let q = ask.words.join(" ");
        pool::interactive(
            move || lookup::films_named(&q, 0).map(|(films, _)| films),
            move |r| {
                done(r.map(|films| {
                    films
                        .into_iter()
                        .take(ask.most)
                        .enumerate()
                        .map(|(i, f)| {
                            let out = Found {
                                id: f.id.to_string(),
                                title: if f.year.is_empty() { f.title.clone() } else { format!("{} ({})", f.title, f.year) },
                                from: f.maker.clone(),
                                words: around(&ask.words, &f.overview, 200),
                                note: short(&store::read(|d| stands(d, f.id)).join(", "), 80),
                                // Wikipedia's own order
                                score: 2.0 - i as f32 * 0.1,
                                ..Default::default()
                            };
                            // its page and its place in Saved start from what's known
                            with(|d| {
                                d.known.entry(f.id).or_insert(f);
                            });
                            out
                        })
                        .collect()
                }))
            },
        );
    }
}

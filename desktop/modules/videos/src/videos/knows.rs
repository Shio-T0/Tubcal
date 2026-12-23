//! What Videos can tell somebody who asks: what the channels you follow put
//! out, what you've watched, and where you stopped. Anything else is YouTube's.

use super::*;
use tubcal_core::ask::{Ask, Done, Found, Source, around, fit, ranked, short};

pub struct Knows;

fn who(i: &Value) -> &str {
    if i.s("source").is_empty() { i.s("author") } else { i.s("source") }
}

fn about(i: &Value) -> &str {
    let d = i.at("extra").s("description");
    if d.is_empty() { i.s("summary") } else { d }
}

fn found(i: &Value, words: &[String], score: f32) -> Found {
    let id = i.s("id");
    let left = store::progress(id).filter(|(p, d)| *d > 0.0 && *p > 20.0 && p / d < 0.95).map(|(p, d)| format!("{} left", fmt::span(d - p)));
    let long = i.at("extra").f("duration").filter(|d| *d > 0.0).map(fmt::span).unwrap_or_default();
    Found {
        id: id.to_string(),
        title: short(i.s("title"), 140),
        from: who(i).to_string(),
        at: i.i("published_at").or(i.i("watched_at")).unwrap_or(0),
        words: [long, around(words, about(i), 160)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". "),
        note: left.unwrap_or_else(|| if store::ratio(id) >= 0.95 { "watched".into() } else { String::new() }),
        score,
    }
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

impl Source for Knows {
    fn dated(&self) -> &'static str {
        "published "
    }
    fn holds(&self) -> &'static str {
        "YouTube: new videos from the channels they follow, and what they watched"
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        let all = all();
        let words = ask.words.clone();
        pool::interactive(
            move || {
                let mut hits: Vec<(f32, Value)> = all.into_iter().map(|i| (fit(&words, i.s("title"), who(&i), about(&i)), i)).filter(|(s, _)| *s > 0.0).collect();
                hits.sort_by(|a, b| b.0.total_cmp(&a.0));
                hits.truncate(40);
                hits
            },
            move |hits| {
                for (_, i) in &hits {
                    store::remember(i);
                }
                done(Ok(ranked(hits.iter().map(|(s, i)| found(i, &ask.words, *s)).collect(), &ask)));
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
    fn read(&self, id: &str, done: Done<String>) {
        let known = known(id);
        let bare = id.strip_prefix("yt:").unwrap_or(id).to_string();
        let path = format!("/youtube/video/{}", seg(&bare));
        pool::interactive(
            move || api().get(&path),
            move |r: Result<Value, String>| {
                let known = known.unwrap_or(Value::Null);
                done(match r {
                    Ok(v) => {
                        let pick = |k: &str, other: &str| if v.s(k).is_empty() { other.to_string() } else { v.s(k).to_string() };
                        Ok(format!("{}\nBy {}\n\n{}", pick("title", known.s("title")), pick("author", who(&known)), pick("description", about(&known))))
                    }
                    Err(e) if known.is_null() => Err(e),
                    Err(_) => Ok(format!("{}\nBy {}\n\n{}", known.s("title"), who(&known), about(&known))),
                });
            },
        );
    }
    /// A video has no page but the player.
    fn open(&self, id: &str) -> Result<(), String> {
        self.play(id)
    }
    fn play(&self, id: &str) -> Result<(), String> {
        match known(id) {
            Some(i) => player::play(i, None),
            None => player::open_video(id.strip_prefix("yt:").unwrap_or(id), None),
        }
        Ok(())
    }
    fn keep(&self, id: &str) -> Option<Value> {
        known(id)
    }
    fn site(&self) -> Option<&'static str> {
        Some("YouTube")
    }
    fn look_up(&self, ask: Ask, done: Done<Vec<Found>>) {
        let path = format!("/youtube/search{}", query(&[("q", &ask.words.join(" ")), ("page", "1")]));
        pool::interactive(
            move || api().get(&path),
            move |r: Result<Value, String>| {
                done(r.map(|v| {
                    let items: Vec<&Value> = v.list("items").iter().filter(|i| i.s("id").starts_with("yt:")).take(ask.most).collect();
                    // YouTube's own order
                    items
                        .iter()
                        .enumerate()
                        .map(|(n, i)| {
                            store::remember(i);
                            found(i, &ask.words, 2.0 - n as f32 * 0.1)
                        })
                        .collect()
                }))
            },
        );
    }
}

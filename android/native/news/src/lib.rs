//! News on Android: the desktop room's feeds, stories and reader, and the calls
//! Kotlin makes to them (rooms/news).
#![allow(dead_code)]

use tubcal_core::*;

#[path = "../../../../desktop/modules/news/src/news"]
mod news {
    pub mod article;
    pub mod feeds;
    pub mod gather;
    pub mod share;
    pub mod store;
    pub(crate) use crate::web as net;
}

use bridge::{Answer, n, s, yes};
use news::{article, feeds, gather, share, store};
use serde_json::{Value, json};
use std::sync::Mutex;

phone!("tubcal/news/Lib", open, call);

fn open() -> Result<(), String> {
    article::prune();
    Ok(())
}

static LOOKING: Mutex<()> = Mutex::new(());

fn row(st: &store::Store, x: &store::Story) -> Value {
    json!({
        "id": x.id, "feed": x.feed, "source": st.feed(&x.feed).map(store::Feed::shown).unwrap_or_default(), "title": x.title, "dek": x.summary,
        "link": x.link, "comments": x.comments, "author": x.author, "at": x.at, "counts": x.counts,
        // one the feed says is small isn't shown large
        "image": x.image, "small": (1..600).contains(&x.image_w), "read": st.is_read(&x.id),
    })
}

fn rows(st: &store::Store, ids: &[String]) -> Vec<Value> {
    ids.iter().filter_map(|id| st.story(id)).map(|x| row(st, x)).collect()
}

fn feed_row(st: &store::Store, f: &store::Feed) -> Value {
    let stories = st.stories.iter().filter(|x| x.feed == f.id).count();
    json!({ "id": f.id, "url": f.url, "name": f.shown(), "title": f.title, "site": f.site, "error": f.error, "checked": f.checked, "unread": st.unread_in(&f.id), "stories": stories })
}

fn feeds_now(st: &store::Store) -> Vec<Value> {
    st.feeds.iter().map(|f| feed_row(st, f)).collect()
}

fn found(res: Result<gather::Found, String>, keep: i64) -> Answer {
    match res? {
        gather::Found::One(url, p, etag, modified) => {
            if store::lock().has_url(&url) {
                return Err("That feed is in your list already.".into());
            }
            let count = p.stories.len();
            let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
            let title = if p.title.is_empty() { host } else { p.title.clone() };
            {
                let mut st = store::lock();
                let id = st.add_feed(&url, &title, &p.site);
                let now = fmt::now();
                if let Some(f) = st.feeds.iter_mut().find(|f| f.id == id) {
                    f.checked = now;
                    f.fetched = now;
                    f.etag = etag;
                    f.modified = modified;
                }
                st.take(&id, &title, &p.site, p.stories, keep);
            }
            store::save_kept();
            store::save_stories();
            Ok(json!({ "name": title, "stories": count }))
        }
        gather::Found::Many(list) => {
            let mut added = 0;
            {
                let mut st = store::lock();
                for (u, name) in &list {
                    if !st.has_url(u) {
                        st.add_named(u, name);
                        added += 1;
                    }
                }
            }
            store::save_kept();
            Ok(json!({ "feeds": added }))
        }
    }
}

fn call(what: &str, a: Value) -> Answer {
    let keep = n(&a, "keep").max(7);
    match what {
        // the whole paper: the front page, laid out now, and the feeds
        "paper" => {
            let st = store::lock();
            let f = gather::lay_out(&st);
            let parts: Vec<Value> = f
                .parts
                .iter()
                .filter_map(|(id, lead, side, under)| {
                    let feed = st.feed(id)?;
                    Some(json!({ "feed": feed_row(&st, feed), "lead": lead.as_deref().and_then(|l| st.story(l)).map(|x| row(&st, x)), "rest": rows(&st, side), "under": rows(&st, under) }))
                })
                .collect();
            Ok(json!({
                "lede": f.lede.as_deref().and_then(|l| st.story(l)).map(|x| row(&st, x)), "brief": rows(&st, &f.brief), "parts": parts,
                "feeds": feeds_now(&st), "unread": st.feeds.iter().map(|f| st.unread_in(&f.id)).sum::<usize>(), "stories": st.stories.len(),
            }))
        }
        "feeds" => Ok(json!(feeds_now(&store::lock()))),
        "list" => {
            let st = store::lock();
            let (feed, unread) = (s(&a, "feed"), yes(&a, "unread"));
            let words = s(&a, "words").to_lowercase();
            let mut v: Vec<&store::Story> = st
                .stories
                .iter()
                .filter(|x| feed.is_empty() || x.feed == feed)
                .filter(|x| !unread || !st.is_read(&x.id))
                .filter(|x| words.is_empty() || words.split_whitespace().all(|w| x.title.to_lowercase().contains(w) || x.summary.to_lowercase().contains(w)))
                .collect();
            v.sort_by_key(|x| -x.at);
            Ok(json!(v.iter().take(500).map(|x| row(&st, x)).collect::<Vec<_>>()))
        }
        // these again, as they are now
        "rows" => {
            let ids: Vec<String> = a["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            Ok(json!(rows(&store::lock(), &ids)))
        }
        "story" => {
            let st = store::lock();
            Ok(st.story(s(&a, "id")).map(|x| row(&st, x)).unwrap_or(Value::Null))
        }
        // its text: the feed's own, or the page's
        "article" => {
            let id = s(&a, "id");
            let kept = store::lock().story(id).cloned();
            // a saved story that isn't among the feeds' any more
            let story = kept.unwrap_or_else(|| store::Story { id: id.into(), link: s(&a, "link").into(), title: s(&a, "title").into(), ..Default::default() });
            let whole = article::Whole::from_key(s(&a, "whole"));
            let x = article::read(&story, whole)?;
            let mut v = serde_json::to_value(&x).map_err(|_| "This story couldn't be read.")?;
            v["minutes"] = json!(if x.words > 0 { article::minutes(x.words) } else { 0 });
            Ok(v)
        }
        "read" => {
            let changed = store::lock().set_read(s(&a, "id"), yes(&a, "on"));
            if changed {
                store::save_kept();
            }
            Ok(json!(changed))
        }
        "mark" => {
            let ids: Vec<String> = {
                let mut st = store::lock();
                let feed = s(&a, "feed");
                let ids: Vec<String> = st.stories.iter().filter(|x| feed.is_empty() || x.feed == feed).filter(|x| !st.is_read(&x.id)).map(|x| x.id.clone()).collect();
                for id in &ids {
                    st.set_read(id, true);
                }
                ids
            };
            store::save_kept();
            Ok(json!(ids))
        }
        "unmark" => {
            {
                let mut st = store::lock();
                for id in a["ids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    st.set_read(id, false);
                }
            }
            store::save_kept();
            Ok(Value::Null)
        }
        // a look at the feeds: `every` seconds since the last one, 0 for all of them now
        "look" => {
            let Ok(_one) = LOOKING.try_lock() else { return Ok(json!(0)) };
            let every = n(&a, "every");
            let due = gather::due(yes(&a, "force"), (every > 0).then_some(every));
            if due.is_empty() {
                return Ok(json!(0));
            }
            bridge::tell(json!({ "looking": due.len() }));
            let fresh = gather::gather(due, keep);
            bridge::tell(json!({ "looked": fresh }));
            Ok(json!(fresh))
        }
        "ahead" => {
            let Ok(_one) = LOOKING.try_lock() else { return Ok(Value::Null) };
            gather::read_ahead();
            Ok(Value::Null)
        }
        "add" => {
            let input: String = s(&a, "url").chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
            // only an address here: a file comes as its text
            let input = if input.contains("://") { input } else { format!("https://{input}") };
            found(gather::find_feed(&input), keep)
        }
        "opml" => {
            let list = feeds::opml(s(&a, "text"));
            found(if list.is_empty() { Err("There are no feeds in that file.".into()) } else { Ok(gather::Found::Many(list)) }, keep)
        }
        "to_opml" => {
            let list: Vec<(String, String, String)> = store::lock().feeds.iter().map(|f| (f.url.clone(), f.shown(), f.site.clone())).collect();
            Ok(json!(feeds::to_opml(&list)))
        }
        "ideas" => Ok(json!(gather::IDEAS.iter().map(|(u, name, words)| json!({ "url": u, "name": name, "words": words, "here": store::lock().has_url(u) })).collect::<Vec<_>>())),
        "remove" => {
            store::lock().remove_feed(s(&a, "id"));
            store::save_kept();
            store::save_stories();
            Ok(Value::Null)
        }
        "rename" => {
            {
                let mut st = store::lock();
                let name = feeds::squash(s(&a, "name"));
                if let Some(f) = st.feeds.iter_mut().find(|f| f.id == s(&a, "id")) {
                    f.name = if name == f.title { String::new() } else { name };
                }
            }
            store::save_kept();
            Ok(Value::Null)
        }
        // the feeds in this order
        "order" => {
            {
                let ids: Vec<&str> = a["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                store::lock().feeds.sort_by_key(|f| ids.iter().position(|i| *i == f.id).unwrap_or(usize::MAX));
            }
            store::save_kept();
            Ok(Value::Null)
        }
        // what was read in a private session is new again once it's over
        "private" => {
            if !yes(&a, "on") {
                store::lock().forget_quiet();
            }
            Ok(Value::Null)
        }
        // what's kept in step with the computer
        "shares" => Ok(Value::Object(share::all(s(&a, "kind")))),
        "take" => {
            share::take(s(&a, "kind"), a["changes"].as_object().unwrap_or(&Default::default()));
            Ok(Value::Null)
        }
        _ => Err(format!("News doesn't know \"{what}\".")),
    }
}

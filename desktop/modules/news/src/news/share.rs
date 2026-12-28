//! What the phone and the computer keep in step: your feeds, and which stories
//! you've read. A feed's name is its address, a story's the same on both.

use super::store;
use crate::web;
use serde_json::{Map, Value, json};

type Records = Map<String, Value>;

pub const KINDS: [&str; 2] = ["news.feeds", "news.read"];

pub fn all(kind: &str) -> Records {
    let st = store::lock();
    match kind {
        "news.feeds" => st.feeds.iter().map(|f| (f.url.clone(), json!({ "title": f.title, "name": f.name, "site": f.site }))).collect(),
        "news.read" => st.read.iter().filter(|(id, _)| !st.is_quiet(id)).map(|(id, at)| (id.clone(), json!({ "at": at }))).collect(),
        _ => Records::new(),
    }
}

/// Null is one that's gone on the other side.
pub fn take(kind: &str, changes: &Records) {
    let word = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let mut st = store::lock();
    for (id, v) in changes {
        match kind {
            "news.feeds" if v.is_null() => st.remove_feed(&store::feed_id(id)),
            "news.feeds" if web::web_address(id).is_some() => {
                let feed = st.add_feed(id, &word(v, "title"), &word(v, "site"));
                if let Some(f) = st.feeds.iter_mut().find(|f| f.id == feed) {
                    f.name = word(v, "name");
                }
            }
            "news.read" => {
                if st.set_read(id, !v.is_null())
                    && let (Some(at), Some(t)) = (v["at"].as_i64(), st.read.get_mut(id))
                {
                    *t = at;
                }
            }
            _ => {}
        }
    }
    drop(st);
    store::save_kept();
}

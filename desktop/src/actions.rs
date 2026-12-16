//! Things you can do to anything on screen: save it, follow its channel, copy
//! or open its link.

use crate::api::{Get, api, seg};
use crate::{pool, store, toast};
use serde_json::{Value, json};

/// Save, or take off Saved (with Undo).
pub fn toggle_save(id: &str) {
    let Some(item) = store::item(id) else { return };
    let id = id.to_string();
    if store::is_saved(&id) {
        store::mark_saved(&id, false);
        changed(&id);
        let path = format!("/saved/{}", seg(&id));
        let back = item.clone();
        pool::bg(
            move || api().delete(&path),
            move |res| match res {
                Ok(_) => toast::offer("Taken off Saved", "Undo", move || save(back, true)),
                Err(e) => {
                    store::mark_saved(&id, true);
                    changed(&id);
                    toast::bad(&e);
                }
            },
        );
    } else {
        save(item, false);
    }
}

fn save(item: Value, undoing: bool) {
    let id = item.s("id").to_string();
    store::mark_saved(&id, true);
    changed(&id);
    let mut body = item.clone();
    if let Some(o) = body.as_object_mut() {
        o.retain(|k, _| !k.starts_with('_'));
    }
    pool::bg(
        move || api().post("/saved", &json!({ "item": body })),
        move |res| match res {
            Ok(_) => toast::say(if undoing { "Back on Saved" } else { "Saved" }),
            Err(e) => {
                store::mark_saved(&id, false);
                changed(&id);
                toast::bad(&e);
            }
        },
    );
}

fn changed(id: &str) {
    store::refresh();
    crate::player::saved_changed(id);
    crate::videos::saved_changed(id);
    crate::anime::saved_changed(id);
    crate::saved::changed(id);
    crate::news::saved_changed(id);
    crate::films::saved_changed(id);
    crate::read::saved_changed(id);
}

/// Follow a channel, or stop. `done` hears whether you follow it now.
pub fn toggle_follow(channel_id: &str, name: &str, done: impl FnOnce(bool) + 'static) {
    let cid = channel_id.to_string();
    let name = if name.is_empty() { "this channel".to_string() } else { name.to_string() };
    match store::sub_for(&cid) {
        Some(sub) => {
            let sid = sub.i("id").unwrap_or(0);
            pool::bg(
                move || api().delete(&format!("/subscriptions/{sid}")),
                move |res| match res {
                    Ok(_) => {
                        toast::say(&format!("You no longer follow {name}"));
                        crate::videos::subs_changed(move || done(false));
                    }
                    Err(e) => {
                        toast::bad(&e);
                        done(true);
                    }
                },
            );
        }
        None => {
            pool::bg(
                move || api().post_slow("/subscriptions", &json!({ "platform": "youtube", "input": cid }), 40),
                move |res| match res {
                    Ok(_) => {
                        toast::say(&format!("Following {name}"));
                        crate::videos::subs_changed(move || done(true));
                    }
                    Err(e) => {
                        toast::bad(&e);
                        done(false);
                    }
                },
            );
        }
    }
}

pub fn copy(text: &str) {
    if !crate::player::clipboard_set(text) {
        toast::bad("The clipboard isn't available.");
    }
}

/// Only web addresses go to the browser (a link from a comment could be anything).
pub fn open_web(url: &str) {
    let ok = url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
    if !ok {
        return;
    }
    if open::that_detached(url).is_err() {
        toast::bad("No browser answered.");
    }
}

pub fn web_of(item: &Value) -> Option<String> {
    let u = item.s("url");
    if u.starts_with("https://") || u.starts_with("http://") {
        return Some(u.to_string());
    }
    let extra = item.at("extra");
    match extra.s("kind") {
        "playlist" => Some(format!("https://www.youtube.com/playlist?list={}", extra.s("playlist_id"))),
        "ytchannel" => Some(format!("https://www.youtube.com/channel/{}", extra.s("channel_id"))),
        "anime" => Some(format!("https://anilist.co/anime/{}", extra.i("anilist_id").unwrap_or(0))),
        _ => None,
    }
}

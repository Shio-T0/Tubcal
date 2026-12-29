//! Things you can do to anything on screen: save it, follow its channel, copy
//! or open its link.

use crate::api::{Get, api, seg};
use crate::{Act, nav, player, pool, shell, store, toast, ui};
use serde_json::{Value, json};
use slint::ComponentHandle;
use std::cell::RefCell;

pub(crate) fn init() {
    let act = ui().global::<Act>();
    act.on_play(|id| match store::item(&id) {
        Some(item) => player::play(item, None),
        None => {
            if let Some(v) = id.strip_prefix("yt:") {
                player::open_video(v, None);
            }
        }
    });
    act.on_queue(|id| {
        if let Some(item) = store::item(&id) {
            player::enqueue(item);
        }
    });
    act.on_toggle_save(|id| toggle_save(&id));
    act.on_open_channel(|id| {
        if id.is_empty() {
            return;
        }
        if !shell::has("videos") {
            open_web(&format!("https://www.youtube.com/channel/{}", seg(&id)));
            return;
        }
        player::minimize();
        nav::go(&format!("channel:{id}"));
    });
    act.on_open_playlist(|id| nav::go(&format!("playlist:{id}")));
    act.on_copy(|t| {
        copy(&t);
        toast::say("Copied");
    });
    act.on_open_web(|u| open_web(&u));
    act.on_take_keys(crate::take_keys);
}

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
                Ok(_) => toast::offer("Removed from Saved", "Undo", move || save(back, true)),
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

pub(crate) fn changed(id: &str) {
    store::refresh();
    crate::saved::changed(id);
    for m in shell::all() {
        m.saved_changed(id);
    }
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
                        follows_changed(move || done(false));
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
                move || api().post("/subscriptions", &json!({ "platform": "youtube", "input": cid })),
                move |res| match res {
                    Ok(_) => {
                        toast::say(&format!("Following {name}"));
                        follows_changed(move || done(true));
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

/// The module that lists what you follow reads it again, and says when it has.
fn follows_changed(done: impl FnOnce() + 'static) {
    let mut done: Option<Box<dyn FnOnce()>> = Some(Box::new(done));
    for m in shell::all() {
        done = match done {
            Some(done) => m.follows_changed(done),
            None => return,
        };
    }
    if let Some(done) = done {
        done();
    }
}

thread_local! {
    static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
}

fn clipboard_set(text: &str) -> bool {
    CLIPBOARD.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = arboard::Clipboard::new().ok();
        }
        c.as_mut().is_some_and(|c| c.set_text(text.to_string()).is_ok())
    })
}

/// The picture on the clipboard, if that's what is there: its size and pixels.
pub fn clipboard_picture() -> Option<(u32, u32, Vec<u8>)> {
    CLIPBOARD.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = arboard::Clipboard::new().ok();
        }
        let c = c.as_mut()?;
        // words that come with a picture (a table, a page) are words
        if c.get_text().is_ok_and(|t| !t.trim().is_empty()) {
            return None;
        }
        let i = c.get_image().ok()?;
        Some((u32::try_from(i.width).ok()?, u32::try_from(i.height).ok()?, i.bytes.into_owned()))
    })
}

pub fn copy(text: &str) {
    if !clipboard_set(text) {
        toast::bad("The clipboard isn't available.");
    }
}

fn web_address(input: &str) -> Option<url::Url> {
    if input.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return None;
    }
    let url = url::Url::parse(input).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host() && url.username().is_empty() && url.password().is_none()).then_some(url)
}

/// Pass the checked, canonical web address to the OS, including for links
/// from mail, comments and provider responses.
pub fn open_web(url: &str) {
    let Some(address) = web_address(url) else { return };
    if open::that_detached(address.as_str()).is_err() {
        toast::bad("No browser could be opened.");
    }
}

#[test]
fn external_links_are_web_addresses_without_credentials() {
    for bad in ["file:///tmp/file", "data:text/plain,x", "https://name@example.org", "https://example.org/\n", "https://example.org/\u{202e}test"] {
        assert!(web_address(bad).is_none());
    }
    assert_eq!(web_address("https://example.org/a b?lang=pt#x").unwrap().as_str(), "https://example.org/a%20b?lang=pt#x");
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

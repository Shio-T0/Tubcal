//! The emoji you can pick, by group or by name.

use super::gather::{GROUPS, USUAL, emoji_fits};
use super::*;
use crate::{ChatEmoji, Choice, Pen};
use serde_json::json;

fn recent() -> Vec<String> {
    let mut l: Vec<String> = local::get("chat_emoji").as_array().map(|a| a.iter().filter_map(|x| x.as_str()).filter(|s| emojis::get(s).is_some()).map(String::from).collect()).unwrap_or_default();
    for u in USUAL {
        if !l.iter().any(|x| x == u) {
            l.push(u.into());
        }
    }
    l.truncate(40);
    l
}

pub fn used(sign: &str) {
    if local::private() {
        return;
    }
    let mut l: Vec<String> = local::get("chat_emoji").as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    l.retain(|x| x != sign);
    l.insert(0, sign.to_string());
    l.truncate(24);
    local::set("chat_emoji", json!(l));
}

fn row(e: &emojis::Emoji) -> ChatEmoji {
    ChatEmoji { sign: e.as_str().into(), name: e.name().into() }
}

fn show(l: Vec<ChatEmoji>) {
    ui().global::<Pen>().set_emoji(model_rc(l));
}

pub fn group(key: &str) {
    ui().global::<Pen>().set_emoji_group(key.into());
    match GROUPS.iter().find(|g| g.0 == key) {
        Some(g) => show(g.3.iter().flat_map(|g| g.emojis()).map(row).collect()),
        None => show(recent().iter().filter_map(|s| emojis::get(s)).map(row).collect()),
    }
}

pub fn find(typed: &str) {
    let want = typed.trim().trim_matches(':').to_lowercase();
    if want.is_empty() {
        return group("recent");
    }
    let mut l: Vec<(u8, &emojis::Emoji)> = emojis::iter().filter_map(|e| emoji_fits(e, &want).map(|f| (f, e))).collect();
    l.sort_by_key(|x| x.0);
    show(l.into_iter().take(80).map(|x| row(x.1)).collect());
}

pub fn init() {
    ui().global::<Pen>().set_emoji_font(ss(tubcal_core::fonts::emoji()));
    let mut l = vec![Choice { key: "recent".into(), label: "Used lately".into(), note: "🕓".into(), ..Default::default() }];
    l.extend(GROUPS.iter().map(|g| Choice { key: g.0.into(), label: g.1.into(), note: g.2.into(), ..Default::default() }));
    ui().global::<Pen>().set_emoji_groups(model_rc(l));
}

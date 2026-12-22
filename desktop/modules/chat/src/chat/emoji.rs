//! The emoji you can pick, by group or by name.

use super::*;
use crate::{ChatEmoji, Choice, Pen};
use emojis::Group;
use serde_json::json;

const GROUPS: [(&str, &str, &str, &[Group]); 8] = [
    ("faces", "Faces", "🙂", &[Group::SmileysAndEmotion]),
    ("people", "People", "👋", &[Group::PeopleAndBody]),
    ("nature", "Nature", "🌿", &[Group::AnimalsAndNature]),
    ("food", "Food", "🍵", &[Group::FoodAndDrink]),
    ("places", "Places", "🚲", &[Group::TravelAndPlaces]),
    ("play", "Activities", "🎏", &[Group::Activities]),
    ("things", "Things", "💡", &[Group::Objects]),
    ("signs", "Signs and flags", "💮", &[Group::Symbols, Group::Flags]),
];
const USUAL: [&str; 24] =
    ["👍", "❤️", "😂", "😊", "🙏", "👏", "🎉", "😮", "😢", "🤔", "👀", "🔥", "✨", "😅", "🥲", "😌", "🌸", "🍵", "🌙", "☀️", "✅", "👋", "💮", "🍀"];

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

/// How well an emoji answers to a word: its short name first.
fn fits(e: &emojis::Emoji, want: &str) -> Option<u8> {
    let codes = || e.shortcodes();
    if codes().any(|c| c == want) {
        Some(0)
    } else if codes().any(|c| c.starts_with(want)) || e.name().starts_with(want) {
        Some(1)
    } else if e.name().split([' ', '-']).any(|w| w.starts_with(want)) {
        Some(2)
    } else if e.name().contains(want) || codes().any(|c| c.contains(want)) {
        Some(3)
    } else {
        None
    }
}

pub fn find(typed: &str) {
    let want = typed.trim().trim_matches(':').to_lowercase();
    if want.is_empty() {
        return group("recent");
    }
    let mut l: Vec<(u8, &emojis::Emoji)> = emojis::iter().filter_map(|e| fits(e, &want).map(|f| (f, e))).collect();
    l.sort_by_key(|x| x.0);
    show(l.into_iter().take(80).map(|x| row(x.1)).collect());
}

pub fn init() {
    ui().global::<Pen>().set_emoji_font(ss(tubcal_core::fonts::emoji()));
    let mut l = vec![Choice { key: "recent".into(), label: "Used lately".into(), note: "🕓".into(), ..Default::default() }];
    l.extend(GROUPS.iter().map(|g| Choice { key: g.0.into(), label: g.1.into(), note: g.2.into(), ..Default::default() }));
    ui().global::<Pen>().set_emoji_groups(model_rc(l));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_ones_exist_and_words_find_them() {
        for u in USUAL.iter().chain(GROUPS.iter().map(|g| &g.2)) {
            assert!(emojis::get(u).is_some(), "{u}");
        }
        let best = |w: &str| emojis::iter().filter_map(|e| fits(e, w).map(|f| (f, e.as_str()))).min_by_key(|x| x.0).map(|x| x.1);
        assert_eq!(best("tea"), Some("🍵"));
        assert_eq!(best("heart"), Some("❤️"));
        assert_eq!(best("zzzz"), None);
    }
}

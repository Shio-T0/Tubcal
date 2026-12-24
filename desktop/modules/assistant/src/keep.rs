//! The conversations, each a file of its own in the state folder that only you can
//! read. They quote your mail and your messages, so they never go anywhere, and a
//! private session writes none.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use tubcal_core::ask::{self, Found};
use tubcal_core::local;

/// Kept at most; the oldest go.
const MOST: usize = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    #[default]
    You,
    It,
    /// What was done: "Sent to Anna."
    Note,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub who: Who,
    pub text: String,
    pub at: i64,
    /// What's behind an answer, by the numbers in `Talk::refs`.
    pub refs: Vec<usize>,
    /// What went between the question and the answer, as the model had it.
    pub steps: Vec<Value>,
    /// Names of the user's own that were heard as something else.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// For the model alone: how a letter fared, what a search brought.
    pub aside: String,
}

/// Something a room found, by its number (the first is 1).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ref {
    pub room: String,
    pub id: String,
    pub title: String,
    pub from: String,
    pub at: i64,
    /// From a site on the web.
    pub online: bool,
}

impl Ref {
    pub fn of(room: &str, f: &Found, online: bool) -> Ref {
        Ref { room: room.into(), id: f.id.clone(), title: ask::short(&f.title, 120), from: ask::short(&f.from, 60), at: f.at, online }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Talk {
    pub id: String,
    pub title: String,
    pub at: i64,
    pub lines: Vec<Line>,
    pub refs: Vec<Ref>,
    /// Other people's words to you were read in it (`ask::Source::private`).
    pub private: bool,
}

impl Talk {
    pub fn new() -> Talk {
        let now = tubcal_core::fmt::now();
        // two in one second would share a name
        let tail = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_micros());
        Talk { id: format!("{now}-{tail:06}"), at: now, ..Default::default() }
    }

    fn holds(&self, words: &[String]) -> bool {
        let all = ask::fold(&self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"));
        words.iter().all(|w| all.contains(w.as_str()))
    }
}

/// What the list shows of one.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub at: i64,
}

fn folder() -> PathBuf {
    local::state_dir().join("assistant")
}

fn sound(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

fn read_in(dir: &std::path::Path, id: &str) -> Option<Talk> {
    let t: Talk = serde_json::from_slice(&std::fs::read(dir.join(format!("{id}.json"))).ok()?).ok()?;
    (sound(id) && t.id == id).then_some(t)
}

/// All of them, the latest first. Off the interface thread.
pub fn all() -> Vec<Entry> {
    all_in(&folder(), &[])
}

pub fn find(words: &str) -> Vec<Entry> {
    let words: Vec<String> = ask::fold(words).split_whitespace().map(str::to_string).collect();
    all_in(&folder(), &words)
}

fn all_in(dir: &std::path::Path, words: &[String]) -> Vec<Entry> {
    let mut out: Vec<Entry> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| read_in(dir, e.path().file_stem()?.to_str()?))
        .filter(|t| t.holds(words))
        .map(|t| Entry { id: t.id, title: t.title, at: t.at })
        .collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
    out
}

pub fn open(id: &str) -> Option<Talk> {
    read_in(&folder(), id)
}

pub fn write(t: &Talk) {
    if local::private() || !sound(&t.id) || t.lines.is_empty() {
        return;
    }
    if let Ok(bytes) = serde_json::to_vec(t)
        && let Err(e) = local::write_private(&folder().join(format!("{}.json", t.id)), &bytes, false)
    {
        eprintln!("tubcal: the conversation couldn't be kept: {e}");
    }
}

pub fn delete(id: &str) {
    if sound(id) {
        let _ = std::fs::remove_file(folder().join(format!("{id}.json")));
    }
}

pub fn delete_all() {
    let _ = std::fs::remove_dir_all(folder());
}

/// The oldest beyond what's kept.
pub fn prune() {
    for e in all().into_iter().skip(MOST) {
        delete(&e.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_comes_back_and_is_found_by_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Talk { id: "1790000000-000001".into(), title: "Flight".into(), at: 9, ..Default::default() };
        t.lines.push(Line { who: Who::You, text: "When's my flight to São Paulo?".into(), ..Default::default() });
        t.refs.push(Ref { room: "mail".into(), id: "7".into(), ..Default::default() });
        std::fs::write(dir.path().join(format!("{}.json", t.id)), serde_json::to_vec(&t).unwrap()).unwrap();
        std::fs::write(dir.path().join("1790000001-000001.json"), b"{broken").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"not one of these").unwrap();
        assert_eq!(read_in(dir.path(), &t.id), Some(t));
        let w = |s: &str| ask::fold(s).split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(all_in(dir.path(), &w("sao flight")).len(), 1);
        assert!(all_in(dir.path(), &w("sao dinner")).is_empty());
        assert!(!sound("../mail") && !sound("") && sound("17-0"));
    }
}

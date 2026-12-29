//! The ways there are to play a film or an episode: your own files, the Internet
//! Archive's copy of a film that's free, and what your add-ons have. The title's
//! page and the player's column both list them by where they come from.

use super::addons::{self, Streams};
use super::free::{self, Copy};
use super::meta::Title;
use super::store::{self, Local};
use super::streams::{self, Stream};
use super::{library, shape};
use serde_json::{Value, json};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The two that aren't add-ons.
const FILES: &str = "files";
const ARCHIVE: &str = "archive";

#[derive(Clone, Debug, Default)]
pub struct Ways {
    pub files: Vec<Local>,
    pub copy: Option<Copy>,
    pub streams: Streams,
}

/// One of them, chosen.
#[derive(Clone, Debug)]
pub enum Way {
    File(Local),
    Archive(Copy),
    Stream(Stream),
}

/// Where some of them come from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub key: String,
    pub name: String,
    pub count: usize,
}

/// A way, as a list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub key: String,
    /// "1080p", or "".
    pub quality: String,
    pub words: String,
    pub facts: String,
    pub p2p: bool,
}

/// What it takes to look: read on the interface thread, used off it.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// The largest picture you let films have; 0 for any.
    pub cap: i64,
    /// Streams from other people's computers can play.
    pub peers: bool,
    /// Wikidata's number for where you are.
    pub country: i64,
    /// Look on the Internet Archive.
    pub archive: bool,
}

/// Your files and the Archive's copy; then `look_further` for the add-ons. Off
/// the interface thread.
pub fn look(plays: &str, title: Option<&Title>, how: &Look) -> Ways {
    let files = library::files_for(plays);
    std::thread::scope(|s| {
        let copy = s.spawn(|| title.filter(|_| how.archive).and_then(|t| free::copy(t, how.country)));
        let streams = addons::streams(plays, how.cap, how.peers);
        Ways { files, copy: copy.join().ok().flatten(), streams }
    })
}

fn stream_key(s: &Stream) -> String {
    let mut h = DefaultHasher::new();
    s.addon.hash(&mut h);
    s.source.hash(&mut h);
    format!("{:016x}", h.finish())
}

impl Way {
    pub fn key(&self) -> String {
        match self {
            Way::File(f) => format!("{FILES}:{}", f.path),
            Way::Archive(c) => format!("{ARCHIVE}:{}", c.item.id),
            Way::Stream(s) => stream_key(s),
        }
    }

    pub fn source(&self) -> String {
        match self {
            Way::File(_) => FILES.into(),
            Way::Archive(_) => ARCHIVE.into(),
            Way::Stream(s) => format!("addon:{}", s.addon),
        }
    }

    /// Where it comes from, in words.
    pub fn whose(&self) -> &str {
        match self {
            Way::File(_) => "This computer",
            Way::Archive(_) => "Internet Archive",
            Way::Stream(s) => &s.addon,
        }
    }

    pub fn p2p(&self) -> bool {
        matches!(self, Way::Stream(s) if s.source.is_p2p())
    }

    pub fn line(&self) -> Line {
        let (quality, words, facts) = match self {
            Way::File(f) => (String::new(), std::path::Path::new(&f.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.title.clone()), library::file_words(f)),
            Way::Archive(c) => (c.item.rungs.first().map(|r| r.label()).unwrap_or_default(), c.why.clone(), if c.item.subs.is_empty() { String::new() } else { "With subtitles".into() }),
            Way::Stream(s) => (s.quality.clone(), if s.words.is_empty() { s.addon.clone() } else { s.words.clone() }, s.facts()),
        };
        Line { key: self.key(), quality, words, facts, p2p: self.p2p() }
    }

    /// The file's name, which says which release it is.
    pub fn file(&self) -> String {
        match self {
            Way::File(f) => self.line().words + " " + &f.title,
            Way::Archive(_) => String::new(),
            Way::Stream(s) => if s.file.is_empty() { s.words.clone() } else { s.file.clone() },
        }
    }

    /// What the player's item has to say to play it. A stream itself goes beside
    /// the item: its address stays out of everything that's kept.
    pub fn extra(&self) -> Value {
        match self {
            Way::File(f) => {
                let subs: Vec<Value> = library::subtitles_beside(&f.path).into_iter().map(|(p, name)| json!({ "url": p, "label": name, "lang": lang_of(&name), "from": "Beside the file" })).collect();
                json!({ "from": "file", "play_url": f.path, "subs": subs })
            }
            Way::Archive(c) => {
                let rate = |r: &super::ia::Rung| if r.seconds > 0.0 { (r.size as f64 * 8.0 / r.seconds) as i64 } else { 0 };
                let rungs: Vec<Value> = c.item.rungs.iter().map(|r| json!({ "height": r.height, "url": r.url, "bandwidth": rate(r) })).collect();
                let subs: Vec<Value> = c.item.subs.iter().map(|s| json!({ "url": s.url, "label": s.label, "lang": s.lang, "from": "Internet Archive" })).collect();
                let first = c.item.rungs.first();
                let mut extra = json!({ "from": "archive", "play_url": first.map(|r| r.url.clone()).unwrap_or_default(), "rungs": rungs, "subs": subs });
                if let Some(r) = first.filter(|r| r.seconds > 0.0) {
                    extra["length_seconds"] = json!(r.seconds);
                }
                extra
            }
            Way::Stream(s) => json!({ "from": "addon", "whose": s.addon }),
        }
    }
}

/// "Film.en.srt" → "en".
fn lang_of(name: &str) -> String {
    match name.rsplitn(3, '.').collect::<Vec<_>>().as_slice() {
        [_, l, _] if (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphabetic()) => l.to_ascii_lowercase(),
        _ => String::new(),
    }
}

impl Ways {
    fn all(&self) -> impl Iterator<Item = Way> + '_ {
        self.files.iter().cloned().map(Way::File).chain(self.copy.iter().cloned().map(Way::Archive)).chain(self.streams.all.iter().cloned().map(Way::Stream))
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.copy.is_none() && self.streams.all.is_empty()
    }

    /// Where there's something from: yours first, then the add-ons in your order.
    pub fn sources(&self) -> Vec<Source> {
        let mut out: Vec<Source> = Vec::new();
        for w in self.all() {
            let key = w.source();
            match out.iter_mut().find(|s| s.key == key) {
                Some(s) => s.count += 1,
                None => out.push(Source { key, name: w.whose().to_string(), count: 1 }),
            }
        }
        // the streams are in the order of what they are; the add-ons keep yours
        let place = |s: &Source| self.streams.went.iter().position(|(who, _)| s.key == format!("addon:{who}")).map_or(0, |i| i + 1);
        out.sort_by_key(place);
        out
    }

    pub fn lines(&self, source: &str) -> Vec<Line> {
        self.all().filter(|w| w.source() == source).map(|w| w.line()).collect()
    }

    pub fn way(&self, key: &str) -> Option<Way> {
        self.all().find(|w| w.key() == key)
    }

    /// What Play takes: the one most like what played before (`was`), else your
    /// own file, a free copy, the best stream.
    pub fn best(&self, was: Option<&Way>) -> Option<Way> {
        if let Some(Way::Stream(was)) = was
            && let Some(s) = streams::like(&self.streams.all, was)
        {
            return Some(Way::Stream(s.clone()));
        }
        self.all().next()
    }

    /// The one that may start by itself after `was`: from other people's computers
    /// only when that's where `was` came from.
    pub fn follows(&self, was: Option<&Way>) -> Option<Way> {
        self.best(was).filter(|w| !w.p2p() || was.is_some_and(Way::p2p)).or_else(|| self.all().find(|w| !w.p2p()))
    }

    /// Why there's nothing.
    pub fn why(&self) -> String {
        addons::why(&self.streams.went, addons::peers_off())
    }
}

/// The languages you read subtitles in, the first most of all: what you chose for
/// subtitles, then this computer's.
pub fn yours(chosen: &str, locale: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in [chosen, locale.split('.').next().unwrap_or_default(), "en"] {
        let l = streams::language(s).0;
        if !l.is_empty() && l != "c" && l != "posix" && !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

/// A film's or an episode's item, as the player plays it.
pub fn item(t: &Title, plays: &str) -> Value {
    let mut item = super::gather::saved_item(&t.key(), &super::gather::brief_of(t));
    let saved = item["id"].clone();
    let x = &mut item["extra"];
    x["key"] = json!(t.key());
    x["plays"] = json!(plays);
    x["still"] = json!(t.still);
    x["saves"] = saved;
    x["description"] = json!(t.overview);
    x["length_seconds"] = json!(t.minutes * 60);
    let id = plays.split_once(' ').map(|x| x.1).unwrap_or_default();
    if let Some(e) = t.episodes.iter().find(|e| e.id == id) {
        x["kind"] = json!("episode");
        x["season"] = json!(e.season);
        x["episode"] = json!(e.number);
        x["show"] = json!(t.name);
        x["label"] = json!(super::gather::episode_words(e));
        if !e.still.is_empty() {
            x["still"] = json!(e.still);
        }
        if !e.overview.is_empty() {
            x["description"] = json!(e.overview);
        }
        item["id"] = json!(format!("episode:{plays}"));
        item["title"] = json!(if e.name.is_empty() { format!("Episode {}", e.number) } else { e.name.clone() });
        item["source"] = json!(t.name);
    }
    item
}

/// What's kept so that a title is known when its add-on is away.
pub fn remember(t: &Title) {
    store::remember(&t.key(), super::gather::brief_of(t));
}

/// "Season 2, episode 5".
pub fn place_words(season: i64, episode: i64) -> String {
    if season == 0 { format!("Special {episode}") } else { format!("Season {season}, episode {episode}") }
}

/// "42m, ends at 22:41".
pub fn length_words(minutes: i64, now: i64) -> String {
    let ends = shape::ends_at(minutes as f64, now);
    if ends.is_empty() { String::new() } else { format!("{}, ends at {ends}", shape::runtime(minutes)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::films::streams::{Row, read};

    fn stream(addon: &str, url: &str, quality: &str) -> Stream {
        match read(&json!({ "url": url, "name": quality, "behaviorHints": { "bingeGroup": format!("{addon}|{quality}") } }), addon, false) {
            Row::Stream(s) => *s,
            _ => panic!("{url}"),
        }
    }

    fn some() -> Ways {
        let all = vec![stream("Two", "https://two.example/a.mp4", "1080p"), stream("One", "https://one.example/a.mp4", "720p"), stream("Two", "https://two.example/b.mp4", "480p")];
        let went = vec![("One".into(), addons::Outcome::Found(1)), ("Silent".into(), addons::Outcome::Silent), ("Two".into(), addons::Outcome::Found(2))];
        Ways { streams: Streams { all, went, ..Default::default() }, ..Default::default() }
    }

    #[test]
    fn they_are_listed_by_where_they_come_from() {
        let mut w = some();
        let names = |w: &Ways| w.sources().into_iter().map(|s| (s.name, s.count)).collect::<Vec<_>>();
        assert_eq!(names(&w), [("One".to_string(), 1), ("Two".into(), 2)]);
        w.files.push(Local { path: "/films/A (1950).mkv".into(), size: 2_000_000_000, title: "A".into(), ..Default::default() });
        assert_eq!(names(&w)[0], ("This computer".to_string(), 1));
        let two = w.lines("addon:Two");
        assert_eq!(two.iter().map(|l| l.quality.as_str()).collect::<Vec<_>>(), ["1080p", "480p"]);
        assert_eq!(w.way(&two[1].key).unwrap().line(), two[1]);
        assert!(matches!(w.best(None), Some(Way::File(_))));
        assert_eq!(w.lines(FILES)[0].words, "A (1950).mkv");
    }

    #[test]
    fn the_next_episode_takes_what_is_most_like_the_last() {
        let w = some();
        let was = Way::Stream(stream("Two", "https://two.example/earlier.mp4", "480p"));
        assert_eq!(w.follows(Some(&was)).unwrap().line().quality, "480p");
        assert_eq!(w.follows(None).unwrap().whose(), "Two");
    }

    #[test]
    fn an_episode_is_an_item_of_its_own_and_saves_its_series() {
        let t = super::super::meta::title(&json!({ "id": "tt0000001", "type": "series", "name": "A show", "videos": [{ "id": "tt0000001:1:2", "season": 1, "episode": 2, "name": "The second" }] }), super::super::meta::Kind::Series).unwrap();
        let i = item(&t, "series:tt0000001 tt0000001:1:2");
        assert_eq!((i["id"].as_str(), i["title"].as_str(), i["source"].as_str()), (Some("episode:series:tt0000001 tt0000001:1:2"), Some("The second"), Some("A show")));
        assert_eq!((i["extra"]["kind"].as_str(), i["extra"]["saves"].as_str()), (Some("episode"), Some("imdb:series:tt0000001")));
    }

    #[test]
    fn subtitles_come_in_your_languages() {
        assert_eq!(yours("", "pt_BR.UTF-8"), ["pt-br", "en"]);
        assert_eq!(yours("en", "C.UTF-8"), ["en"]);
        assert_eq!(yours("ja", "en_GB"), ["ja", "en"]);
        assert_eq!((lang_of("Film.en.srt").as_str(), lang_of("Film.1968.srt").as_str()), ("en", ""));
    }
}

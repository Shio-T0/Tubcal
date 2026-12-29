//! What an add-on offers to play: read, put in order, and one chosen. An add-on's
//! HTTP headers, trackers, launch links and archive sources are never passed on
//! to the player, and its words are only words.

use super::meta::{clean, parts};
use crate::api::Get;
use serde_json::Value;
use tubcal_core::backend::MovieStream;

/// One way to play a film or an episode.
#[derive(Clone, Debug)]
pub struct Stream {
    pub source: MovieStream,
    /// Whose it is.
    pub addon: String,
    /// 0 when it doesn't say.
    pub height: u32,
    /// "1080p", or "".
    pub quality: String,
    /// The release, as the add-on names it.
    pub words: String,
    pub bytes: u64,
    /// How many computers have the whole of it (P2P).
    pub seeds: Option<i64>,
    /// The add-on's mark for streams that belong together: an episode's and the
    /// next one's.
    pub group: String,
    /// The file's name, to find subtitles made for it.
    pub file: String,
}

/// A place on the web that has it: a streaming service, a shop.
#[derive(Clone, Debug, PartialEq)]
pub struct Elsewhere {
    pub name: String,
    pub url: String,
}

/// What a row of an add-on's answer is.
pub enum Row {
    Stream(Box<Stream>),
    /// It would come from other people's computers, which isn't possible just now.
    Peers,
    Elsewhere(Elsewhere),
    /// It needs something Tubcal doesn't pass on, or it makes no sense.
    No,
}

/// The number before or after a sign: "👤 89", "💾 2.35 GB".
fn after(s: &str, sign: char) -> Option<&str> {
    s.split_once(sign).map(|x| x.1.trim_start())
}

fn seeds(row: &Value, words: &str) -> Option<i64> {
    row.i("seeds").or_else(|| row.i("seeders")).or_else(|| {
        let n: String = after(words, '👤')?.chars().take_while(char::is_ascii_digit).collect();
        n.parse().ok()
    })
}

/// "2.35 GB" → bytes, as the sizes are written in add-ons.
fn size_words(s: &str) -> Option<u64> {
    let n: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let value: f64 = n.parse().ok()?;
    let unit = match s[n.len()..].trim_start().get(..2)?.to_ascii_uppercase().as_str() {
        "GB" | "GI" => 1e9,
        "MB" | "MI" => 1e6,
        "TB" | "TI" => 1e12,
        _ => return None,
    };
    Some((value * unit) as u64).filter(|b| *b > 0)
}

fn bytes(row: &Value, words: &str) -> u64 {
    let said = row.at("behaviorHints").f("videoSize").or_else(|| row.f("size")).filter(|b| b.is_finite() && *b > 0.0).map(|b| b as u64);
    said.or_else(|| size_words(after(words, '💾')?)).unwrap_or(0)
}

fn quality(row: &Value) -> String {
    for s in [row.s("quality"), row.s("name"), row.s("description"), row.s("title"), row.at("behaviorHints").s("filename")] {
        let s: String = s.chars().take(400).collect();
        for word in s.split(|c: char| !c.is_ascii_alphanumeric()) {
            match word.to_ascii_lowercase().as_str() {
                "4k" | "uhd" => return "2160p".into(),
                "fhd" => return "1080p".into(),
                w @ ("2160p" | "1440p" | "1080p" | "720p" | "576p" | "480p" | "360p" | "240p") => return w.into(),
                _ => {}
            }
        }
    }
    String::new()
}

/// The line that says which release it is: the first with words in it that isn't
/// the add-on's name, a size or a number of seeds.
fn release(row: &Value, addon: &str, quality: &str) -> String {
    let said = [row.s("title"), row.s("description"), row.s("name")];
    let lines = said.iter().flat_map(|s| s.lines()).map(|l| clean(l, 160));
    let plain = |l: &String| {
        let first = l.chars().next().is_some_and(char::is_alphanumeric) || l.starts_with(['[', '(']);
        first && l.chars().count() > 2 && !l.eq_ignore_ascii_case(quality) && !l.eq_ignore_ascii_case(addon) && !l.contains("://")
    };
    lines.into_iter().find(plain).unwrap_or_else(|| clean(row.at("behaviorHints").s("filename"), 160))
}

/// Read one row. `peers`: streams from other people's computers can play.
pub fn read(row: &Value, addon: &str, peers: bool) -> Row {
    let hints = row.at("behaviorHints");
    if hints.b("adult") {
        return Row::No;
    }
    // one that has both plays from the server
    let hash = if row.s("url").is_empty() { row.s("infoHash") } else { "" };
    if row.s("url").is_empty() && hash.is_empty() {
        let video = row.s("ytId");
        let youtube = if video.len() == 11 { format!("https://www.youtube.com/watch?v={}", crate::api::seg(video)) } else { String::new() };
        let web = tubcal_core::backend::public_media_url(if youtube.is_empty() { row.s("externalUrl") } else { &youtube });
        let name = [row.s("name"), row.s("title")].into_iter().map(|s| clean(s, 60)).find(|s| !s.is_empty());
        return match (web, name) {
            (Some(url), Some(name)) => Row::Elsewhere(Elsewhere { name, url: url.into() }),
            _ => Row::No,
        };
    }
    let source = if hash.is_empty() {
        // a server that wants headers of its own won't answer without them
        if hints.get("proxyHeaders").is_some_and(|h| h.as_object().is_some_and(|o| !o.is_empty())) {
            return Row::No;
        }
        let from_peers = row.s("url").starts_with("magnet:") || row.s("url").split(['?', '#']).next().is_some_and(|u| u.ends_with(".torrent"));
        if from_peers && !peers {
            return Row::Peers;
        }
        MovieStream::parse(row.s("url"), false)
    } else {
        if hash.len() != 40 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Row::No;
        }
        if !peers {
            return Row::Peers;
        }
        let source = MovieStream::parse(&format!("magnet:?xt=urn:btih:{hash}"), true);
        match row.get("fileIdx").filter(|i| !i.is_null()) {
            Some(i) => source.zip(i.as_u64()).and_then(|(s, i)| s.with_file_index(i)),
            None => source,
        }
    };
    let Some(mut source) = source else { return Row::No };
    if source.is_p2p() && !peers {
        return Row::Peers;
    }
    for sub in row.list("subtitles").iter().take(32) {
        let lang = clean(sub.s("lang"), 16);
        source.add_subtitle(sub.s("url"), &clean([sub.s("label"), sub.s("name")].into_iter().find(|s| !s.is_empty()).unwrap_or(&lang), 60), &lang);
    }
    let words = format!("{}\n{}\n{}", row.s("name"), row.s("title"), row.s("description"));
    let quality = quality(row);
    Row::Stream(Box::new(Stream {
        height: quality.trim_end_matches('p').parse().unwrap_or(0),
        words: release(row, addon, &quality),
        bytes: bytes(row, &words),
        seeds: source.is_p2p().then(|| seeds(row, &words)).flatten(),
        group: clean(hints.s("bingeGroup"), 200),
        file: clean(hints.s("filename"), 240),
        addon: addon.into(),
        quality,
        source,
    }))
}

impl Stream {
    /// Before which it's put: what plays straight from a server first, then the
    /// largest picture you let films have, then the smallest above that, then the
    /// ones that don't say. One nobody has the whole of goes last.
    fn rank(&self, cap: i64) -> (bool, bool, u8, i64) {
        let h = i64::from(self.height);
        let (step, size) = if h == 0 { (2, 0) } else if cap > 0 && h > cap { (1, h) } else { (0, -h) };
        (self.source.is_p2p(), self.seeds == Some(0), step, size)
    }

    /// "2.4 GB", "12 seeds": what's worth knowing before you choose it.
    pub fn facts(&self) -> String {
        let mut out = Vec::new();
        if self.bytes >= 1_000_000_000 {
            out.push(format!("{:.1} GB", self.bytes as f64 / 1e9));
        } else if self.bytes >= 1_000_000 {
            out.push(format!("{} MB", self.bytes / 1_000_000));
        }
        match self.seeds {
            Some(1) => out.push("1 seed".into()),
            Some(n) if n >= 0 => out.push(format!("{n} seeds")),
            _ => {}
        }
        out.join(", ")
    }
}

/// The best first. An add-on's own order stays among equals. Two add-ons can have
/// the same one: you choose by add-on, so each keeps it.
pub fn order(all: &mut Vec<Stream>, cap: i64) {
    all.sort_by_key(|s| s.rank(cap));
    let mut seen = std::collections::HashSet::new();
    all.retain(|s| seen.insert((s.addon.clone(), s.source.clone())));
}

/// The one for the next episode when `was` played: of the same kind from the same
/// add-on, else as like it as there is. Never one from other people's computers
/// after one that wasn't: that's for you to choose.
pub fn like<'a>(all: &'a [Stream], was: &Stream) -> Option<&'a Stream> {
    all.iter().filter(|s| was.source.is_p2p() || !s.source.is_p2p()).min_by_key(|s| {
        let group = !was.group.is_empty() && s.group == was.group;
        (!group, s.addon != was.addon, s.source.is_p2p() != was.source.is_p2p(), s.seeds == Some(0), s.height.abs_diff(was.height))
    })
}

// ── subtitles ───────────────────────────────────────────────────────────────

/// Subtitles an add-on has for a film or an episode.
#[derive(Clone, Debug, PartialEq)]
pub struct Subtitle {
    /// Whose they are.
    pub addon: String,
    pub url: String,
    /// Two letters where there are any: "en", "pt".
    pub lang: String,
    pub label: String,
}

/// Made by a machine: heard or translated by one. Those are never offered.
pub fn by_machine(words: &str) -> bool {
    let l = words.to_ascii_lowercase();
    let plain = l.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let plain = format!(" {plain} ");
    // whole words, and enough of them: "The Time Machine" and "Whisper of the Heart" are films
    const MARKS: [&str; 24] = [
        "asr", "mtl", "gpt", "chatgpt", "gpt4", "deepl", "whisperx", "whisper ai", "openai", "whisper large", "whisper medium", "whisper small", "by whisper", "machine translated",
        "machine translation", "machine generated", "google translate", "googletranslate", "auto generated", "autogenerated", "auto translated", "autotranslated", "ai translated", "speech to text",
    ];
    MARKS.iter().any(|m| plain.contains(&format!(" {m} "))) || plain.contains(" translated by ai ") || plain.contains(" ai generated ")
}

/// The two letters of a language and its name, from the three an add-on writes.
pub fn language(code: &str) -> (String, String) {
    const NAMES: [(&str, &str, &str); 44] = [
        ("eng", "en", "English"), ("por", "pt", "Portuguese"), ("pob", "pt-br", "Portuguese (Brazil)"), ("spa", "es", "Spanish"), ("spl", "es", "Spanish (Latin America)"),
        ("fre", "fr", "French"), ("fra", "fr", "French"), ("ger", "de", "German"), ("deu", "de", "German"), ("ita", "it", "Italian"), ("jpn", "ja", "Japanese"),
        ("kor", "ko", "Korean"), ("chi", "zh", "Chinese"), ("zho", "zh", "Chinese"), ("zht", "zh", "Chinese (traditional)"), ("rus", "ru", "Russian"), ("ukr", "uk", "Ukrainian"),
        ("pol", "pl", "Polish"), ("dut", "nl", "Dutch"), ("nld", "nl", "Dutch"), ("swe", "sv", "Swedish"), ("nor", "no", "Norwegian"), ("dan", "da", "Danish"),
        ("fin", "fi", "Finnish"), ("cze", "cs", "Czech"), ("ces", "cs", "Czech"), ("slo", "sk", "Slovak"), ("slk", "sk", "Slovak"), ("hun", "hu", "Hungarian"),
        ("rum", "ro", "Romanian"), ("ron", "ro", "Romanian"), ("bul", "bg", "Bulgarian"), ("gre", "el", "Greek"), ("ell", "el", "Greek"), ("tur", "tr", "Turkish"),
        ("ara", "ar", "Arabic"), ("heb", "he", "Hebrew"), ("hrv", "hr", "Croatian"), ("srp", "sr", "Serbian"), ("slv", "sl", "Slovenian"), ("vie", "vi", "Vietnamese"),
        ("ind", "id", "Indonesian"), ("tha", "th", "Thai"), ("hin", "hi", "Hindi"),
    ];
    let said = clean(code, 24);
    let l = said.to_ascii_lowercase().replace('_', "-");
    match NAMES.iter().find(|(three, two, name)| l == *three || l == *two || l.eq_ignore_ascii_case(name)) {
        Some((_, two, name)) => ((*two).into(), (*name).into()),
        None => (l.split('-').next().unwrap_or("").into(), said),
    }
}

/// How well subtitles go with a file: the same release, then the same source (a
/// disc and a broadcast are cut and timed differently), then words in common.
fn fits(name: &str, group: &str, format: &str, file: &str) -> i64 {
    let words = |s: &str| -> Vec<String> { s.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() > 1).map(String::from).collect() };
    let (theirs, ours) = (words(name), words(file));
    let shared = theirs.iter().filter(|w| ours.contains(w)).count() as i64;
    let has = |w: &str| !w.is_empty() && words(w).iter().all(|w| ours.contains(w));
    let disc = |w: &[String]| w.iter().any(|w| matches!(w.as_str(), "bluray" | "brrip" | "bdrip" | "bdremux" | "remux"));
    let web = |w: &[String]| w.iter().any(|w| matches!(w.as_str(), "web" | "webrip" | "webdl" | "hdtv" | "amzn" | "nf"));
    let kind = if has(format) || disc(&theirs) && disc(&ours) || web(&theirs) && web(&ours) { 20 } else { 0 };
    let against = if disc(&theirs) && web(&ours) || web(&theirs) && disc(&ours) { 20 } else { 0 };
    i64::from(has(group)) * 60 + kind - against + shared
}

/// What tells one release from another: "Film.1968.1080p.BluRay.x264-TWO" →
/// "1080p BluRay x264-TWO". The film's name and year are the same in all of them.
fn made_for(release: &str) -> String {
    let words: Vec<&str> = release.split(['.', '_', ' ']).filter(|w| !w.is_empty()).collect();
    let bare = |w: &str| w.trim_matches(['(', ')', '[', ']']).to_ascii_lowercase();
    let year = |w: &str| w.len() == 4 && (w.starts_with("19") || w.starts_with("20")) && w.bytes().all(|b| b.is_ascii_digit());
    let episode = |w: &str| w.len() >= 4 && w.starts_with('s') && w[1..].split_once('e').is_some_and(|(s, e)| !s.is_empty() && !e.is_empty() && (s.to_string() + e).bytes().all(|b| b.is_ascii_digit()));
    // the last of them: "Blade.Runner.2049.2017.1080p"
    let from = words.iter().enumerate().skip(1).filter(|(_, w)| year(&bare(w)) || episode(&bare(w))).map(|(i, _)| i + 1).last().unwrap_or(0);
    // "DD5.1" and "H.264" are one word each
    let one = |a: &str, b: &str| {
        let digit = |b: Option<&u8>| b.is_some_and(u8::is_ascii_digit);
        let (x, before) = (a.as_bytes().last(), a.len().checked_sub(2).and_then(|i| a.as_bytes().get(i)));
        b.len() == 1 && digit(b.as_bytes().first()) && digit(x) && !digit(before) || a.eq_ignore_ascii_case("h") && (b.starts_with("264") || b.starts_with("265"))
    };
    let mut said = String::new();
    for (i, w) in words[from..].iter().enumerate() {
        if i > 0 {
            said.push(if one(words[from + i - 1], w) { '.' } else { ' ' });
        }
        said.push_str(w);
    }
    clean(&said, 60)
}

/// Its release is another episode's, by its own name: the add-on has it in the wrong place.
fn of_another(v: &Value) -> bool {
    super::shape::episode_of_file(v.s("movieReleaseName")).is_some_and(|(_, _, e)| v.i("episode").is_some_and(|n| n != e))
}

/// The subtitles worth offering out of what an add-on has, which can be hundreds:
/// six in each of your languages (`yours`, the first most of all), the best of
/// every other one. `file` is what's playing.
pub fn subtitles(answer: &Value, addon: &str, file: &str, yours: &[String]) -> Vec<Subtitle> {
    struct One {
        place: usize,
        fit: i64,
        sub: Subtitle,
    }
    let mut all: Vec<One> = Vec::new();
    for v in answer.list("subtitles").iter().take(4000) {
        let name = [v.s("subtitleFileName"), v.s("movieReleaseName")].join(" ");
        let Some(url) = tubcal_core::backend::public_media_url(v.s("url")) else { continue };
        if by_machine(&name) || by_machine(v.s("lang")) || by_machine(v.s("label")) || v.b("ai_translated") || v.b("machine_translated") {
            continue;
        }
        let (lang, language) = language(v.s("lang"));
        if lang.is_empty() {
            continue;
        }
        let place = yours.iter().position(|y| *y == lang).or_else(|| yours.iter().position(|y| lang.split('-').next() == y.split('-').next())).unwrap_or(yours.len());
        // the release it was made for says which of several to take
        let made_for = made_for(v.s("movieReleaseName"));
        let label = if place < yours.len() && !made_for.is_empty() { format!("{language}: {made_for}") } else { language };
        all.push(One { place, fit: fits(&name, v.s("releaseGroup"), v.s("releaseFormat"), file) - if of_another(v) { 100 } else { 0 }, sub: Subtitle { addon: addon.into(), url: url.into(), lang, label } });
    }
    all.sort_by(|a, b| (a.place, if a.place == yours.len() { a.sub.label.as_str() } else { "" }, -a.fit).cmp(&(b.place, if b.place == yours.len() { b.sub.label.as_str() } else { "" }, -b.fit)));
    let mut count = std::collections::HashMap::<String, usize>::new();
    all.retain(|o| {
        let n = count.entry(o.sub.lang.clone()).or_default();
        *n += 1;
        *n <= if o.place < yours.len() { 6 } else { 1 }
    });
    all.into_iter().map(|o| o.sub).collect()
}

/// What streams and subtitles are asked for by: a film's own id, an episode's its own.
pub fn asked_by(plays: &str) -> Option<(super::meta::Kind, String)> {
    let (title, episode) = plays.split_once(' ').unwrap_or((plays, ""));
    let (kind, id) = parts(title)?;
    let id = if episode.is_empty() { id } else { episode };
    super::meta::fit(id).then(|| (kind, id.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HASH: &str = "0123456789012345678901234567890123456789";

    fn direct(v: Value) -> Stream {
        match read(&v, "Example", false) {
            Row::Stream(s) => *s,
            _ => panic!("{v} should play"),
        }
    }

    #[test]
    fn a_stream_is_read_as_add_ons_write_them() {
        let s = direct(json!({
            "name": "Example\n4K", "title": "Seven.Samurai.1954.2160p.BluRay.x265-GRP\n👤 89 💾 2.35 GB ⚙️ Somewhere", "url": "https://example.org/film.mkv",
            "behaviorHints": { "bingeGroup": "example|2160p", "filename": "Seven.Samurai.1954.2160p.BluRay.x265-GRP.mkv" },
        }));
        assert_eq!((s.height, s.quality.as_str(), s.words.as_str(), s.bytes), (2160, "2160p", "Seven.Samurai.1954.2160p.BluRay.x265-GRP", 2_350_000_000));
        assert_eq!((s.seeds, s.facts().as_str()), (None, "2.4 GB"), "seeds are only for P2P");
        let s = direct(json!({ "name": "Example", "description": "\u{202e}HD\n720p WEB", "url": "https://example.org/a.mp4", "behaviorHints": { "videoSize": 734_000_000 } }));
        assert_eq!((s.quality.as_str(), s.words.as_str(), s.facts().as_str()), ("720p", "720p WEB", "734 MB"));
    }

    #[test]
    fn a_release_is_named_the_way_people_write_it() {
        assert_eq!(made_for("Twin.Peaks.S01E05.720p.WEB-DL.DD5.1.AAC2.0.h.264-S3Y"), "720p WEB-DL DD5.1 AAC2.0 h.264-S3Y");
        assert_eq!(made_for("Film.1968.1080p.BluRay.H.264.7.1"), "1080p BluRay H.264 7.1");
        assert_eq!(made_for("Film.1968.1080p.BluRay.x264-TWO"), "1080p BluRay x264-TWO");
    }

    #[test]
    fn subtitles_of_another_episode_come_last() {
        let one = |release: &str, n: u8| json!({ "url": format!("https://example.org/{n}.srt"), "lang": "eng", "movieReleaseName": release, "season": 1, "episode": 5 });
        let v = json!({ "subtitles": [one("Twin.Peaks.S01E06.Coopers.Dreams.720p.WEB-DL", 1), one("Twin Peaks season 1", 2)] });
        let all = subtitles(&v, "Example", "Twin.Peaks.S01E05.720p.WEB-DL.mkv", &["en".into()]);
        assert_eq!(all[0].url, "https://example.org/2.srt");
    }

    #[test]
    fn what_cannot_play_here_is_not_offered() {
        for bad in [
            json!({ "url": "http://example.org/a.mp4" }),
            json!({ "url": "https://127.0.0.1/a.mp4" }),
            json!({ "url": "file:///etc/passwd" }),
            json!({ "url": "https://example.org/a.mp4", "behaviorHints": { "proxyHeaders": { "request": { "Cookie": "x" } } } }),
            json!({ "url": "https://example.org/a.mp4", "behaviorHints": { "adult": true } }),
            json!({ "externalUrl": "stremio:///detail/movie/tt0047478", "name": "x" }),
            json!({ "infoHash": "bad" }),
            json!({}),
        ] {
            assert!(matches!(read(&bad, "Example", true), Row::No), "{bad}");
        }
        assert!(matches!(read(&json!({ "infoHash": HASH }), "Example", false), Row::Peers));
        let Row::Elsewhere(e) = read(&json!({ "externalUrl": "https://example.org/watch", "name": "A service" }), "Example", false) else { panic!() };
        assert_eq!((e.name.as_str(), e.url.as_str()), ("A service", "https://example.org/watch"));
    }

    #[test]
    fn the_best_comes_first_within_the_size_you_chose() {
        let one = |q: &str, url: &str| direct(json!({ "name": q, "url": format!("https://example.org/{url}.mp4") }));
        let list = || vec![one("", "none"), one("720p", "a"), one("2160p", "b"), one("1080p", "c"), one("1080p", "c")];
        let sorted = |cap: i64| {
            let mut l = list();
            order(&mut l, cap);
            l.iter().map(|s| s.height).collect::<Vec<_>>()
        };
        assert_eq!(sorted(0), [2160, 1080, 720, 0]);
        assert_eq!(sorted(1080), [1080, 720, 2160, 0]);
        assert_eq!(sorted(480), [720, 1080, 2160, 0]);
    }

    #[test]
    fn the_next_episode_goes_on_with_the_same_kind_of_stream() {
        let one = |addon: &str, q: &str, group: &str, n: u8| match read(&json!({ "name": q, "url": format!("https://example.org/{addon}{n}.mp4"), "behaviorHints": { "bingeGroup": group } }), addon, false) {
            Row::Stream(s) => *s,
            _ => panic!(),
        };
        let was = one("Two", "720p", "two|720p|web", 0);
        let all = [one("One", "2160p", "one|4k", 1), one("Two", "1080p", "two|1080p", 2), one("Two", "720p", "two|720p|web", 3)];
        assert_eq!(like(&all, &was).unwrap().group, "two|720p|web");
        assert_eq!(like(&all[..2], &was).unwrap().addon, "Two");
        assert_eq!(like(&all[..1], &was).unwrap().addon, "One");
        assert!(like(&[], &was).is_none());
    }

    #[test]
    fn subtitles_made_by_a_machine_are_left_out() {
        for bad in ["Film.1968.asr.srt", "Film (machine translated)", "Film.Google Translate.srt", "film_whisper_large.srt", "Translated by AI"] {
            assert!(by_machine(bad), "{bad}");
        }
        for good in ["The.Time.Machine.2002.srt", "Whisper.of.the.Heart.1995.srt", "Ex.Machina.2014.srt", "Basra.2008.srt", "Film.1968.BluRay-AMIABLE.srt"] {
            assert!(!by_machine(good), "{good}");
        }
    }

    #[test]
    fn subtitles_in_your_language_that_go_with_the_file_come_first() {
        let sub = |n: u8, lang: &str, name: &str, group: &str, format: &str| json!({ "url": format!("https://example.org/{n}"), "lang": lang, "subtitleFileName": name, "movieReleaseName": name, "releaseGroup": group, "releaseFormat": format });
        let answer = json!({ "subtitles": [
            sub(1, "eng", "Film.1968.HDTV.x264-ONE", "ONE", "HDTV"), sub(2, "spa", "Film.1968", "", ""), sub(3, "eng", "Film.1968.1080p.BluRay.x264-TWO", "TWO", "BluRay"),
            sub(4, "por", "Film.1968", "", ""), sub(5, "spa", "Film.1968.b", "", ""), sub(6, "eng", "Film.1968.asr", "", ""), { "url": "http://example.org/7", "lang": "eng" },
            sub(8, "ara", "Film.1968", "", ""),
        ] });
        let got = subtitles(&answer, "Any", "Film.1968.1080p.BluRay.x264-TWO.mkv", &["pt".into(), "en".into()]);
        let urls: Vec<_> = got.iter().map(|s| s.url.rsplit('/').next().unwrap()).collect();
        assert_eq!(urls, ["4", "3", "1", "8", "2"], "yours first, the matching release first in each, one of every other language");
        assert_eq!((got[1].label.as_str(), got[3].label.as_str()), ("English: 1080p BluRay x264-TWO", "Arabic"));
        assert_eq!(made_for("Blade.Runner.2049.2017.REMASTERED"), "REMASTERED");
        assert_eq!(made_for("Twin Peaks S01E02 (1990) WEB"), "WEB");
        assert_eq!((made_for("Film.1968"), made_for("Any words")), (String::new(), "Any words".into()));
    }

    #[test]
    fn an_episode_is_asked_for_by_its_own_id() {
        assert_eq!(asked_by("movie:tt0047478").unwrap().1, "tt0047478");
        assert_eq!(asked_by("series:tt0944947 tt0944947:1:2").unwrap(), (super::super::meta::Kind::Series, "tt0944947:1:2".into()));
        assert!(asked_by("nothing").is_none());
    }
}

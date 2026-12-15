//! The Internet Archive: films that are free to watch, played straight from
//! archive.org.
//!
//! Only films that are free to show are taken: those the Archive marks public
//! domain or Creative Commons, and those released 96 or more years ago (US
//! public domain). Anyone can upload to the Archive, so an item without either
//! is left alone, however it's titled.

use crate::api::Get;
use super::shape::same_title;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

const SEARCH: &str = "https://archive.org/advancedsearch.php";

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(25)))
            .max_redirects(4)
            .user_agent(concat!("Tubcal/", env!("CARGO_PKG_VERSION"), " (film player)"))
            .build()
            .into()
    })
}

fn get_json(url: &str) -> Result<Value, String> {
    let mut r = agent().get(url).call().map_err(|e| match e {
        ureq::Error::Timeout(_) => "The Internet Archive took too long to answer.".to_string(),
        _ => "The Internet Archive didn't answer.".to_string(),
    })?;
    if r.status().as_u16() != 200 {
        return Err(format!("The Internet Archive answered {}.", r.status().as_u16()));
    }
    r.body_mut().with_config().limit(16 * 1024 * 1024).read_json().map_err(|_| "The Internet Archive sent something unreadable.".to_string())
}

/// An item the search found.
#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub id: String,
    pub title: String,
    pub year: i32,
    pub downloads: i64,
    pub licence: String,
    /// Minutes, when the item says.
    pub minutes: f64,
}

/// Free to show: an open licence, or old enough.
pub fn free(licence: &str, year: i32, this_year: i32) -> bool {
    let l = licence.to_ascii_lowercase();
    l.contains("publicdomain") || l.contains("creativecommons.org/licenses/by") || l.contains("creativecommons.org/licenses/cc0") || (year > 1880 && year <= this_year - 96)
}

/// What the licence is, in words.
pub fn licence_words(licence: &str, year: i32, this_year: i32) -> String {
    let l = licence.to_ascii_lowercase();
    if l.contains("publicdomain/zero") || l.contains("cc0") {
        "Given to the public domain by its makers".into()
    } else if l.contains("publicdomain") {
        "In the public domain".into()
    } else if l.contains("creativecommons") {
        "Free under a Creative Commons licence".into()
    } else if year > 1880 && year <= this_year - 96 {
        format!("In the public domain: released in {year}")
    } else {
        String::new()
    }
}

/// "1:31:44", "01:14:43", "108 min", "89 min.", "71min", "20:33" → minutes.
pub fn minutes_of(s: &str) -> f64 {
    let s = s.trim();
    if s.contains(':') {
        let parts: Vec<f64> = s.split(':').filter_map(|p| p.trim().parse::<f64>().ok()).collect();
        return match parts.len() {
            3 => parts[0] * 60.0 + parts[1] + parts[2] / 60.0,
            2 => {
                // "95:51" is minutes and seconds; so is "20:33"
                parts[0] + parts[1] / 60.0
            }
            _ => 0.0,
        };
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse().unwrap_or(0.0)
}

fn docs(v: &Value) -> Vec<Doc> {
    v.at("response")
        .list("docs")
        .iter()
        .map(|d| {
            let title = match d.get("title") {
                Some(Value::Array(a)) => a.first().and_then(Value::as_str).unwrap_or("").to_string(),
                _ => d.s("title").to_string(),
            };
            let year = d.i("year").or_else(|| d.s("year").get(..4).and_then(|y| y.parse().ok())).unwrap_or(0) as i32;
            let licence = match d.get("licenseurl") {
                Some(Value::Array(a)) => a.first().and_then(Value::as_str).unwrap_or("").to_string(),
                _ => d.s("licenseurl").to_string(),
            };
            let runtime = match d.get("runtime") {
                Some(Value::Array(a)) => a.first().and_then(Value::as_str).unwrap_or("").to_string(),
                _ => d.s("runtime").to_string(),
            };
            Doc { id: d.s("identifier").to_string(), title, year, downloads: d.i("downloads").unwrap_or(0), licence, minutes: minutes_of(&runtime) }
        })
        .filter(|d| !d.id.is_empty())
        .collect()
}

fn search_url(q: &str, rows: u32, page: u32) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    s.append_pair("q", q);
    for f in ["identifier", "title", "year", "downloads", "licenseurl", "runtime"] {
        s.append_pair("fl[]", f);
    }
    s.append_pair("rows", &rows.to_string());
    s.append_pair("page", &page.to_string());
    s.append_pair("sort[]", "downloads desc");
    s.append_pair("output", "json");
    format!("{SEARCH}?{}", s.finish())
}

/// Words fit for a Lucene query: letters, digits and spaces only.
fn plain_words(s: &str) -> String {
    let w: String = s.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    w.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Look for a film. `minutes` is its running time on TMDB (0: unknown).
pub fn find(title: &str, year: i32, minutes: f64, this_year: i32) -> Result<Option<Doc>, String> {
    let words = plain_words(title);
    if words.is_empty() {
        return Ok(None);
    }
    let mut q = format!("title:({words}) AND mediatype:movies");
    if year > 0 {
        q.push_str(&format!(" AND year:[{} TO {}]", year - 1, year + 1));
    }
    let found = docs(&get_json(&search_url(&q, 40, 1))?);
    Ok(best(found, title, year, minutes, this_year))
}

/// The item that is this film: free to show, the same title, the same year
/// near enough, a running time like it (a trailer or a clip isn't the film),
/// and the most watched of those.
pub fn best(found: Vec<Doc>, title: &str, year: i32, minutes: f64, this_year: i32) -> Option<Doc> {
    found
        .into_iter()
        .filter(|d| free(&d.licence, if d.year > 0 { d.year } else { year }, this_year))
        .filter(|d| same_title(&d.title, title) || same_title(&strip_year(&d.title), title))
        .filter(|d| year == 0 || d.year == 0 || (d.year - year).abs() <= 1)
        .filter(|d| minutes <= 0.0 || d.minutes <= 0.0 || (d.minutes / minutes) > 0.7)
        .max_by_key(|d| d.downloads)
}

/// "Detour (1945)" → "Detour".
fn strip_year(t: &str) -> String {
    match t.rfind('(') {
        Some(i) if t[i..].chars().filter(char::is_ascii_digit).count() == 4 => t[..i].trim().to_string(),
        _ => t.to_string(),
    }
}

/// The most watched free films, a page at a time, for the "free to watch" shelf.
pub fn popular(page: u32) -> Result<Vec<Doc>, String> {
    let q = "collection:(feature_films) AND mediatype:movies AND (licenseurl:*publicdomain* OR year:[1890 TO 1930])";
    Ok(docs(&get_json(&search_url(q, 60, page))?).into_iter().filter(|d| d.year > 1880).collect())
}

// ── an item's files ─────────────────────────────────────────────────────────

/// One way to play it: a size, and the file.
#[derive(Clone, Debug, Default)]
pub struct Rung {
    pub height: i64,
    pub url: String,
    pub size: u64,
    pub seconds: f64,
}

impl Rung {
    /// "480p · 0.8 Mb/s".
    pub fn label(&self) -> String {
        format!("{}p", self.height)
    }
    pub fn note(&self) -> String {
        if self.seconds <= 0.0 || self.size == 0 {
            return String::new();
        }
        let mbps = self.size as f64 * 8.0 / self.seconds / 1e6;
        let gb = self.size as f64 / 1e9;
        if gb >= 1.0 { format!("{mbps:.1} Mb/s · {gb:.1} GB") } else { format!("{mbps:.1} Mb/s · {} MB", (self.size as f64 / 1e6).round()) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sub {
    pub url: String,
    pub label: String,
    pub lang: String,
    /// Made by the Archive's speech recognition: offered, never chosen for you.
    pub machine: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub id: String,
    pub year: i32,
    pub licence: String,
    pub rungs: Vec<Rung>,
    pub subs: Vec<Sub>,
    pub page: String,
}

fn download(id: &str, name: &str) -> String {
    let path: String = name.split('/').map(|p| crate::api::seg(p)).collect::<Vec<_>>().join("/");
    format!("https://archive.org/download/{}/{path}", crate::api::seg(id))
}

/// The files of an item, as the sizes to play it at (best first) and its
/// subtitles.
/// An item's metadata as the Archive sends it (kept by the caller).
pub fn meta(id: &str) -> Result<Value, String> {
    get_json(&format!("https://archive.org/metadata/{}", crate::api::seg(id)))
}

pub fn read_item(id: &str, v: &Value) -> Item {
    let m = v.at("metadata");
    let first = |k: &str| -> String {
        match m.get(k) {
            Some(Value::Array(a)) => a.first().and_then(Value::as_str).unwrap_or("").to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        }
    };
    let year = first("year").get(..4).and_then(|y| y.parse().ok()).or_else(|| first("date").get(..4).and_then(|y| y.parse().ok())).unwrap_or(0);
    let files = v.list("files");
    // the videos, and how long the longest runs: anything far shorter is a
    // trailer or a clip, not the film
    let videos: Vec<(&Value, f64)> = files
        .iter()
        .filter(|f| {
            let fmt = f.s("format").to_ascii_lowercase();
            let name = f.s("name").to_ascii_lowercase();
            (fmt.contains("mpeg4") || fmt.contains("h.264") || fmt.contains("matroska") || fmt.contains("webm") || fmt.contains("ogg video"))
                && !name.ends_with(".gif")
                && f.f("height").unwrap_or(0.0) > 0.0
        })
        .map(|f| (f, seconds_of(f.s("length"))))
        .collect();
    let longest = videos.iter().map(|(_, s)| *s).fold(0.0, f64::max);
    let mut by_height: std::collections::BTreeMap<i64, Rung> = std::collections::BTreeMap::new();
    for (f, secs) in videos {
        if longest > 0.0 && secs < longest * 0.6 {
            continue;
        }
        let height = f.f("height").unwrap_or(0.0) as i64;
        let rung = Rung {
            height,
            url: download(id, f.s("name")),
            size: f.s("size").parse().unwrap_or(0),
            seconds: secs,
        };
        // one for each usual size (a 4:3 film's 352 and 304 are both "360"):
        // an MP4 over the rest (it starts at once, seeks anywhere), then the
        // taller picture, then the lighter file
        let rank = |r: &Rung| -> (u8, i64, u64) {
            let mp4 = r.url.to_ascii_lowercase().ends_with(".mp4") as u8;
            (1 - mp4, -r.height, r.size)
        };
        let tier = tier_of(height);
        match by_height.get(&tier) {
            Some(old) if rank(old) <= rank(&rung) => {}
            _ => {
                by_height.insert(tier, rung);
            }
        }
    }
    // each called by its usual size, on the page and in the player's menu
    let mut rungs: Vec<Rung> = by_height.into_iter().map(|(tier, r)| Rung { height: tier, ..r }).collect();
    rungs.sort_by(|a, b| b.height.cmp(&a.height));
    let subs = files
        .iter()
        .filter(|f| {
            let n = f.s("name").to_ascii_lowercase();
            n.ends_with(".srt") || n.ends_with(".vtt")
        })
        .map(|f| {
            let name = f.s("name");
            let lower = name.to_ascii_lowercase();
            let machine = lower.contains(".asr.");
            let (label, lang) = if machine { ("English, written by a machine".to_string(), "en".to_string()) } else { sub_language(&lower) };
            Sub { url: download(id, name), label, lang, machine }
        })
        .collect();
    Item {
        id: id.to_string(),
        year,
        licence: first("licenseurl"),
        rungs,
        subs,
        page: format!("https://archive.org/details/{id}"),
    }
}

fn sub_language(name: &str) -> (String, String) {
    for (words, label, code) in [
        (&["english", ".en.", "_en.", "_eng", ".eng"][..], "English", "en"),
        (&["spanish", "espanol", ".es.", "_es.", "_spa"][..], "Spanish", "es"),
        (&["french", ".fr.", "_fr.", "_fre"][..], "French", "fr"),
        (&["german", ".de.", "_de.", "_ger"][..], "German", "de"),
        (&["italian", ".it.", "_ita"][..], "Italian", "it"),
        (&["portuguese", ".pt.", "_por"][..], "Portuguese", "pt"),
    ] {
        if words.iter().any(|w| name.contains(w)) {
            return (label.to_string(), code.to_string());
        }
    }
    ("Subtitles".to_string(), String::new())
}

/// "5752.82" or "95:51" or "1:35:06" → seconds.
fn seconds_of(s: &str) -> f64 {
    if s.contains(':') {
        let parts: Vec<f64> = s.split(':').filter_map(|p| p.parse().ok()).collect();
        return parts.iter().fold(0.0, |acc, p| acc * 60.0 + p);
    }
    s.parse().unwrap_or(0.0)
}

/// The usual size a picture's height is nearest: 2160, 1440, 1080, 720, 480, 360 or 240.
fn tier_of(height: i64) -> i64 {
    match height {
        h if h >= 1800 => 2160,
        h if h >= 1200 => 1440,
        h if h >= 900 => 1080,
        h if h >= 600 => 720,
        h if h >= 400 => 480,
        h if h >= 290 => 360,
        _ => 240,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn running_times_read() {
        assert!((minutes_of("1:31:44") - 91.73).abs() < 0.01);
        assert_eq!(minutes_of("108 min"), 108.0);
        assert_eq!(minutes_of("89 min."), 89.0);
        assert_eq!(minutes_of("71min"), 71.0);
        assert!((minutes_of("20:33") - 20.55).abs() < 0.01);
        assert_eq!(seconds_of("95:51"), 5751.0);
        assert_eq!(seconds_of("5752.82"), 5752.82);
    }

    #[test]
    fn only_free_films() {
        assert!(free("http://creativecommons.org/licenses/publicdomain/", 1968, 2026));
        assert!(free("https://creativecommons.org/publicdomain/mark/1.0/", 1968, 2026));
        assert!(free("", 1927, 2026));
        assert!(free("", 1930, 2026));
        assert!(!free("", 1931, 2026));
        assert!(!free("", 1999, 2026));
    }

    #[test]
    fn the_film_not_a_trailer() {
        let found = vec![
            Doc { id: "trailer".into(), title: "Night of the Living Dead".into(), year: 1968, downloads: 900_000, licence: "publicdomain".into(), minutes: 2.0 },
            Doc { id: "upload".into(), title: "Night of the Living Dead".into(), year: 1968, downloads: 800_000, licence: "".into(), minutes: 96.0 },
            Doc { id: "film".into(), title: "Night of the Living Dead".into(), year: 1968, downloads: 300_000, licence: "http://creativecommons.org/licenses/publicdomain/".into(), minutes: 95.0 },
            Doc { id: "other".into(), title: "Night of the Living Dead 1990".into(), year: 1990, downloads: 1_000_000, licence: "publicdomain".into(), minutes: 90.0 },
        ];
        assert_eq!(best(found, "Night of the Living Dead", 1968, 96.0, 2026).map(|d| d.id), Some("film".to_string()));
    }

    #[test]
    fn sizes_go_by_the_usual_steps() {
        assert_eq!([2160, 1080, 1072, 720, 576, 480, 352, 304, 300, 240, 208].map(tier_of), [2160, 1080, 1080, 720, 480, 480, 360, 360, 360, 240, 240]);
    }

    #[test]
    fn an_items_sizes() {
        let v = json!({
            "metadata": {"title": "Night of the Living Dead", "year": "1968", "licenseurl": "http://creativecommons.org/licenses/publicdomain/"},
            "files": [
                {"name": "N.m2ts", "format": "h.264 MPEG4", "size": "17487126528", "height": "1080", "width": "1920", "length": "5752.82"},
                {"name": "N_PS3.mp4", "format": "h.264 MPEG4", "size": "1862510336", "height": "1080", "width": "1920", "length": "5752.81"},
                {"name": "N.mp4", "format": "h.264", "size": "596808390", "height": "480", "width": "640", "length": "5753.46"},
                {"name": "N_512kb.mp4", "format": "512Kb MPEG4", "size": "406935466", "height": "240", "width": "320", "length": "5752.7"},
                {"name": "Trailer.mp4", "format": "h.264", "size": "1000", "height": "480", "width": "640", "length": "120"},
                {"name": "N.gif", "format": "Animated GIF", "size": "334640"},
                {"name": "N.asr.srt", "format": "SubRip", "size": "54216"}
            ]
        });
        let it = read_item("night", &v);
        assert_eq!(it.rungs.iter().map(|r| r.height).collect::<Vec<_>>(), vec![1080, 480, 240]);
        assert!(it.rungs[0].url.ends_with("/N_PS3.mp4"));
        assert_eq!(it.subs.len(), 1);
        assert!(it.subs[0].machine, "the Archive's speech-to-text track is never chosen for you");
        assert_eq!(it.year, 1968);
        assert!(it.rungs[0].note().contains("GB"));
    }
}

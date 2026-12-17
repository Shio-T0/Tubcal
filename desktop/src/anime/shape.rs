//! Where you are with a title, and its episodes: the rules the web and the
//! terminal follow too (frontend/src/components/player/anime/watching.js and
//! episodeList.js, tui/anime.py), so all three agree on what's next.

use crate::api::Get;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Played this far, an episode counts as seen.
pub const COMPLETE: f64 = 0.95;
const RESUMABLE: [&str; 4] = ["CURRENT", "REPEATING", "PAUSED", "DROPPED"];

pub const SHELVES: [(&str, &str); 6] = [
    ("CURRENT", "Watching"),
    ("PLANNING", "Planning"),
    ("COMPLETED", "Completed"),
    ("REPEATING", "Rewatching"),
    ("PAUSED", "Paused"),
    ("DROPPED", "Dropped"),
];

pub fn shelf_name(status: &str) -> &'static str {
    SHELVES.iter().find(|(k, _)| *k == status).map(|(_, v)| *v).unwrap_or("")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Watch {
    pub watched: i64,
    pub total: i64,      // 0 when nobody knows yet
    pub aired: i64,
    pub left: i64,
    pub next_n: i64,
    pub can_play: bool,
    pub resume: f64,     // how far into the next one, 0..1 (0 unless you'd started it)
    pub resume_at: f64,  // where, in seconds
    pub catch_up: i64,   // minutes to watch everything that's out
    pub airing_at: i64,  // the next airing, 0 when none is scheduled
    pub airing_ep: i64,
    pub can_bump: bool,
}

/// Where you are with `m`, given your shelf and how many you've seen.
/// `progress` is the local resume map (`anime:<id>:<n>` → position, duration).
pub fn watch(m: &Value, status: &str, watched: i64, progress: &dyn Fn(&str) -> Option<(f64, f64)>, now: i64) -> Watch {
    let total = m.i("episodes").unwrap_or(0).max(0);
    let next_ep = m.i("next_episode").unwrap_or(0);
    let aired = if next_ep > 0 {
        next_ep - 1
    } else if m.s("status") == "NOT_YET_RELEASED" {
        0
    } else if total > 0 {
        total
    } else {
        watched
    };
    let left = (aired - watched).max(0);
    let next_n = if status == "PLANNING" || status.is_empty() { 1 } else { watched + 1 };
    let can_play = status != "COMPLETED" && next_n <= aired;
    let (mut resume, mut resume_at) = (0.0, 0.0);
    if can_play {
        if let Some((pos, dur)) = progress(&format!("anime:{}:{next_n}", m.i("id").unwrap_or(0))) {
            let r = if dur > 0.0 { pos / dur } else { 0.0 };
            if r > 0.02 && r < COMPLETE {
                resume = r;
                resume_at = pos;
            }
        }
    }
    let per = m.i("duration").filter(|d| *d > 0).unwrap_or(24);
    let at = m.i("next_airing_at").unwrap_or(0);
    Watch {
        watched,
        total,
        aired,
        left,
        next_n: if can_play { next_n } else { 0 },
        can_play,
        resume,
        resume_at,
        catch_up: left * per,
        airing_at: if at > now { at } else { 0 },
        airing_ep: next_ep,
        can_bump: RESUMABLE.contains(&status) && (total == 0 || watched < total),
    }
}

// ── episodes ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ep {
    pub number: i64,
    pub key: String,
    pub title: String,
    pub image: String,
    /// `image`, unless other episodes share it (then it's series art, not a still)
    pub still: String,
}

/// "Episode 3 - The Wolf" → "The Wolf"; a title that only repeats the number → "".
pub fn ep_subtitle(title: &str, number: i64) -> String {
    let t = title.trim();
    let lower = t.to_lowercase();
    let mut rest = t;
    if let Some(after) = lower.strip_prefix("episode") {
        let after_t = &t[t.len() - after.len()..];
        let digits = after_t.trim_start();
        let n_len = digits.chars().take_while(|c| c.is_ascii_digit()).count();
        if n_len > 0 {
            rest = digits[n_len..].trim_start().trim_start_matches(['-', ':', '–', '—']).trim();
        }
    }
    if rest.is_empty() || rest == number.to_string() { String::new() } else { rest.to_string() }
}

/// AniList's streaming episodes and the source's episodes, merged by number,
/// with every episode up to what's aired present.
pub fn episode_list(media: &Value, source: &[Value]) -> Vec<Ep> {
    let mut merged: BTreeMap<i64, Ep> = BTreeMap::new();
    for se in media.list("streaming") {
        let Some(n) = se.i("number") else { continue };
        let e = merged.entry(n).or_insert_with(|| Ep { number: n, ..Default::default() });
        if e.image.is_empty() {
            e.image = se.s("thumbnail").to_string();
        }
        if e.title.is_empty() {
            e.title = ep_subtitle(se.s("title"), n);
        }
    }
    for ep in source {
        let Some(n) = ep.i("number") else { continue };
        let e = merged.entry(n).or_insert_with(|| Ep { number: n, ..Default::default() });
        if e.key.is_empty() {
            e.key = ep.s("key").to_string();
        }
        if e.image.is_empty() {
            e.image = ep.s("image").to_string();
        }
        if e.title.is_empty() {
            e.title = ep_subtitle(ep.s("title"), n);
        }
    }
    let mut aired = merged.keys().next_back().copied().unwrap_or(0);
    if let Some(next) = media.i("next_episode").filter(|n| *n > 0) {
        aired = aired.max(next - 1);
    } else if let Some(total) = media.i("episodes").filter(|n| *n > 0) {
        if media.s("status") != "NOT_YET_RELEASED" {
            aired = aired.max(total);
        }
    }
    for n in 1..=aired {
        merged.entry(n).or_insert_with(|| Ep { number: n, ..Default::default() });
    }
    let mut uses: HashMap<String, usize> = HashMap::new();
    for e in merged.values() {
        if !e.image.is_empty() {
            *uses.entry(e.image.clone()).or_default() += 1;
        }
    }
    merged
        .into_values()
        .map(|mut e| {
            e.still = if !e.image.is_empty() && uses.get(&e.image) == Some(&1) { e.image.clone() } else { String::new() };
            e
        })
        .collect()
}

// ── episode keys ────────────────────────────────────────────────────────────

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        if c == b'=' {
            break;
        }
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

/// The same episode's key asking for the other language (`sub` / `dub`). The
/// key is the server's own base64 JSON (`anime_source._encode_key`).
pub fn key_with_audio(key: &str, audio: &str) -> String {
    if key.is_empty() || audio.is_empty() {
        return key.to_string();
    }
    let Some(raw) = b64_decode(key) else { return key.to_string() };
    let Ok(text) = String::from_utf8(raw) else { return key.to_string() };
    let Ok(mut data) = serde_json::from_str::<Value>(&text) else { return key.to_string() };
    let was = data.s("l").to_string();
    if was == audio {
        return key.to_string();
    }
    // only the language changes, in the server's own text, so the key reads (and
    // caches) as the one it would have made
    let from = format!("\"l\": {}", serde_json::to_string(&was).unwrap_or_default());
    if text.matches(&from).count() == 1 {
        return b64_encode(text.replace(&from, &format!("\"l\": {}", serde_json::to_string(audio).unwrap_or_default())).as_bytes());
    }
    data["l"] = json!(audio);
    b64_encode(serde_json::to_string(&data).unwrap_or_default().as_bytes())
}

/// The player item for one episode. Its id is the progress key the server
/// watches to mark the episode on AniList (`anime:<id>:<n>`).
pub fn episode_item(media: &Value, e: &Ep, audio: &str) -> Value {
    let id = media.i("id").unwrap_or(0);
    let cover = if media.s("cover_xl").is_empty() { media.s("cover") } else { media.s("cover_xl") };
    json!({
        "id": format!("anime:{id}:{}", e.number),
        "platform": "anime",
        "title": format!("{} — Episode {}", media.s("title"), e.number),
        "thumbnail": if e.still.is_empty() { cover } else { e.still.as_str() },
        "url": format!("https://anilist.co/anime/{id}"),
        "source": media.s("title"),
        "published_at": 0,
        "extra": {
            "stream_key": key_with_audio(&e.key, audio),
            "anilist_id": id,
            "episode": e.number,
            "episode_title": e.title,
            "show": media.s("title"),
            "cover": cover,
            "banner": media.s("banner"),
            "color": media.s("color"),
            "duration": media.i("duration"),
        },
    })
}

/// A title as Saved keeps it.
pub fn title_item(m: &Value) -> Value {
    let id = m.i("id").unwrap_or(0);
    let when = match (m.s("season"), m.i("year").or(m.i("start_year"))) {
        (s, Some(y)) if !s.is_empty() => format!("{} {y}", season_word(s)),
        (_, Some(y)) => y.to_string(),
        _ => String::new(),
    };
    let source = [format_word(m.s("format")), when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    json!({
        "id": format!("anime:{id}"),
        "platform": "anime",
        "title": m.s("title"),
        "url": format!("/anime/{id}"),
        "thumbnail": if m.s("cover").is_empty() { m.s("cover_xl") } else { m.s("cover") },
        "source": if source.is_empty() { "AniList".to_string() } else { source },
        "extra": { "kind": "anime", "anilist_id": id, "color": m.s("color"), "episodes": m.i("episodes"), "native": m.s("title_native") },
    })
}

// ── words ───────────────────────────────────────────────────────────────────

pub fn season_word(s: &str) -> &'static str {
    match s {
        "WINTER" => "Winter",
        "SPRING" => "Spring",
        "SUMMER" => "Summer",
        "FALL" => "Autumn",
        _ => "",
    }
}

pub fn format_word(f: &str) -> String {
    match f {
        "TV" => "TV".into(),
        "TV_SHORT" => "TV short".into(),
        "MOVIE" => "Film".into(),
        "SPECIAL" => "Special".into(),
        "OVA" => "OVA".into(),
        "ONA" => "Online".into(),
        "MUSIC" => "Music video".into(),
        "" => String::new(),
        other => other.to_string(),
    }
}

pub fn status_word(s: &str) -> &'static str {
    match s {
        "FINISHED" => "Finished",
        "RELEASING" => "Airing",
        "NOT_YET_RELEASED" => "Not yet aired",
        "CANCELLED" => "Cancelled",
        "HIATUS" => "On hiatus",
        _ => "",
    }
}

pub fn source_word(s: &str) -> String {
    let w = s.replace('_', " ").to_lowercase();
    let mut c = w.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// AniList's season for a moment: December already belongs to next year's winter.
pub fn season_of(month: u32, year: i32) -> (&'static str, i32) {
    const SEASONS: [&str; 4] = ["WINTER", "SPRING", "SUMMER", "FALL"];
    (SEASONS[((month % 12) / 3) as usize], if month == 12 { year + 1 } else { year })
}

pub fn step_season(season: &str, year: i32, by: i32) -> (&'static str, i32) {
    const SEASONS: [&str; 4] = ["WINTER", "SPRING", "SUMMER", "FALL"];
    let i = SEASONS.iter().position(|s| *s == season).unwrap_or(0) as i32 + year * 4 + by;
    (SEASONS[i.rem_euclid(4) as usize], i.div_euclid(4))
}

/// A score in the viewer's own format, as words and as lit marks of `cells`.
pub fn score_marks(format: &str) -> i32 {
    match format {
        "POINT_5" => 5,
        "POINT_3" => 3,
        _ => 10,
    }
}

/// Your score (in your format) → how many marks are lit.
pub fn score_lit(format: &str, score: f64) -> i32 {
    if score <= 0.0 {
        return 0;
    }
    match format {
        "POINT_100" => (score / 10.0).round().max(1.0) as i32,
        _ => score.round().max(1.0) as i32,
    }
}

/// Marks lit → your score in your format.
pub fn score_of(format: &str, marks: i32) -> f64 {
    match format {
        "POINT_100" => f64::from(marks * 10),
        _ => f64::from(marks),
    }
}

pub fn score_text(format: &str, score: f64) -> String {
    if score <= 0.0 {
        return String::new();
    }
    match format {
        "POINT_10_DECIMAL" => format!("{score:.1}"),
        "POINT_5" => format!("{} of 5", score.round()),
        "POINT_3" => match score.round() as i32 {
            1 => "Not for me".into(),
            2 => "Fine".into(),
            _ => "Loved it".into(),
        },
        _ => format!("{}", score.round()),
    }
}

/// AniList's description HTML as plain paragraphs.
pub fn plain(html: &str) -> String {
    let mut t = html.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n");
    let mut out = String::with_capacity(t.len());
    let mut in_tag = false;
    for c in t.drain(..) {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&hellip;", "…");
    let mut paras: Vec<String> = Vec::new();
    for p in out.split('\n') {
        let p = p.trim();
        // "(Source: Crunchyroll)" credits the blurb, it isn't part of it
        if p.is_empty() || p.starts_with("(Source:") || p.starts_with("Source:") {
            continue;
        }
        paras.push(p.to_string());
    }
    paras.join("\n\n")
}

// ── finding on a list ───────────────────────────────────────────────────────

/// Words as finding compares them: lower case, and anything but a letter or a
/// digit a space, so "re zero" finds "Re:Zero" and "frieren" finds "Sousou
/// no Frieren".
fn fold(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect()
}

/// Whether every word typed is in one of a title's names (or the whole of
/// what's typed, with the spaces left out: "rezero").
pub fn finds(typed: &str, names: &[&str]) -> bool {
    let q = fold(typed);
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return true;
    }
    let hay = names.iter().map(|n| fold(n)).collect::<Vec<_>>().join(" ");
    if words.iter().all(|w| hay.contains(w)) {
        return true;
    }
    let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    squash(&hay).contains(&squash(&q))
}

/// A title (a list entry's `media`) by what's typed and the genres picked:
/// it has to have every one of them.
pub fn passes(m: &Value, typed: &str, genres: &[String]) -> bool {
    finds(typed, &[m.s("title"), m.s("title_romaji"), m.s("title_native")]) && genres.iter().all(|g| has_genre(m, g))
}

fn has_genre(m: &Value, g: &str) -> bool {
    m.list("genres").iter().any(|x| x.as_str() == Some(g))
}

/// The genres a shelf's titles have, A to Z (the picked ones always among
/// them), each with how many titles would be left with it picked too.
pub fn genre_counts(shelf: &[&Value], typed: &str, picked: &[String]) -> Vec<(String, usize, bool)> {
    let mut all: Vec<String> = picked.to_vec();
    for m in shelf {
        for g in m.list("genres").iter().filter_map(Value::as_str) {
            if !all.iter().any(|x| x == g) {
                all.push(g.to_string());
            }
        }
    }
    all.sort();
    let left: Vec<&&Value> = shelf.iter().filter(|m| passes(m, typed, picked)).collect();
    all.into_iter()
        .map(|g| {
            let on = picked.contains(&g);
            let n = if on { left.len() } else { left.iter().filter(|m| has_genre(m, &g)).count() };
            (g, n, on)
        })
        .collect()
}

/// The genres picked, as the button says them.
pub fn genre_words(picked: &[String]) -> String {
    match picked {
        [] => "Genres".to_string(),
        [a] => a.clone(),
        [a, b] => format!("{a} + {b}"),
        [a, rest @ ..] => format!("{a} + {} more", rest.len()),
    }
}

/// Pick a genre, or take it off again.
pub fn toggle_genre(picked: &mut Vec<String>, g: &str) {
    if let Some(i) = picked.iter().position(|x| x == g) {
        picked.remove(i);
    } else if !g.is_empty() {
        picked.push(g.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding_on_a_list() {
        let names = ["Re:ZERO -Starting Life in Another World-", "Re:Zero kara Hajimeru Isekai Seikatsu", "Re:ゼロから始める異世界生活"];
        assert!(finds("re zero", &names));
        assert!(finds("rezero", &names));
        assert!(finds("ZERO isekai", &names));
        assert!(finds("ゼロ", &names));
        assert!(finds("  ", &names));
        assert!(!finds("frieren", &names));
        assert!(finds("frieren", &["Frieren: Beyond Journey's End", "Sousou no Frieren"]));
        assert!(finds("journeys end", &["Frieren: Beyond Journey's End"]));
        assert!(!finds("journeys finale", &["Frieren: Beyond Journey's End"]));
    }

    #[test]
    fn genres_on_a_shelf() {
        let a = json!({ "title": "A", "genres": ["Comedy", "Romance"] });
        let b = json!({ "title": "B", "genres": ["Action", "Comedy"] });
        let c = json!({ "title": "C", "genres": ["Drama"] });
        let shelf = vec![&a, &b, &c];
        let none: Vec<String> = Vec::new();
        let got = genre_counts(&shelf, "", &none);
        assert_eq!(got.iter().map(|g| (g.0.as_str(), g.1)).collect::<Vec<_>>(), [("Action", 1), ("Comedy", 2), ("Drama", 1), ("Romance", 1)]);
        let comedy = vec!["Comedy".to_string()];
        let got = genre_counts(&shelf, "", &comedy);
        assert_eq!(got.iter().map(|g| (g.0.as_str(), g.1, g.2)).collect::<Vec<_>>(), [("Action", 1, false), ("Comedy", 2, true), ("Drama", 0, false), ("Romance", 1, false)]);
        assert!(passes(&a, "", &["Comedy".into(), "Romance".into()]));
        assert!(!passes(&b, "", &["Comedy".into(), "Romance".into()]));
        assert_eq!(genre_counts(&shelf, "a", &comedy).iter().find(|g| g.0 == "Comedy").map(|g| g.1), Some(1));
        assert_eq!(genre_words(&[]), "Genres");
        assert_eq!(genre_words(&["Comedy".into(), "Romance".into(), "Drama".into()]), "Comedy + 2 more");
    }

    fn none(_: &str) -> Option<(f64, f64)> {
        None
    }

    #[test]
    fn where_you_are() {
        let m = json!({"id": 1, "episodes": 12, "next_episode": 9, "next_airing_at": 2_000_000_000, "duration": 24});
        let w = watch(&m, "CURRENT", 5, &none, 1_000);
        assert_eq!((w.aired, w.left, w.next_n, w.can_play, w.catch_up), (8, 3, 6, true, 72));
        assert_eq!(w.airing_at, 2_000_000_000);
        // caught up: nothing to play
        let w = watch(&m, "CURRENT", 8, &none, 1_000);
        assert_eq!((w.next_n, w.can_play, w.left), (0, false, 0));
        // planning starts at one; completed plays nothing
        assert_eq!(watch(&m, "PLANNING", 0, &none, 1_000).next_n, 1);
        assert!(!watch(&json!({"episodes": 12, "status": "FINISHED"}), "COMPLETED", 12, &none, 0).can_play);
        // not yet aired
        assert_eq!(watch(&json!({"status": "NOT_YET_RELEASED"}), "PLANNING", 0, &none, 0).aired, 0);
    }

    #[test]
    fn resume_point() {
        let m = json!({"id": 7, "episodes": 12, "status": "FINISHED"});
        let p = |k: &str| (k == "anime:7:4").then_some((600.0, 1400.0));
        let w = watch(&m, "CURRENT", 3, &p, 0);
        assert!((w.resume - 600.0 / 1400.0).abs() < 1e-9);
        assert_eq!(w.resume_at, 600.0);
    }

    #[test]
    fn episode_titles() {
        assert_eq!(ep_subtitle("Episode 3 - The Wolf", 3), "The Wolf");
        assert_eq!(ep_subtitle("Episode 12", 12), "");
        assert_eq!(ep_subtitle("EPISODE 4: Home", 4), "Home");
        assert_eq!(ep_subtitle("The Beginning", 1), "The Beginning");
        assert_eq!(ep_subtitle("", 1), "");
    }

    #[test]
    fn episodes_merge_and_fill() {
        let media = json!({"next_episode": 5, "streaming": [
            {"number": 1, "title": "Episode 1 - Start", "thumbnail": "a.jpg"},
            {"number": 2, "thumbnail": "same.jpg"}, {"number": 3, "thumbnail": "same.jpg"}]});
        let src = vec![json!({"number": 1, "key": "k1", "title": "Episode 1"}), json!({"number": 2, "key": "k2"})];
        let eps = episode_list(&media, &src);
        assert_eq!(eps.iter().map(|e| e.number).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        assert_eq!(eps[0].title, "Start");
        assert_eq!(eps[0].key, "k1");
        assert_eq!(eps[0].still, "a.jpg");
        assert_eq!(eps[1].still, "", "shared art isn't a still");
        assert_eq!(eps[3].key, "");
    }

    #[test]
    fn audio_in_the_key() {
        // the server's own key for episode 1 of Nia Liston, subtitled
        let sub = "eyJwIjogImhpYW5pbWUiLCAiaSI6ICJtYWw6NjMzODIiLCAiZSI6IDEsICJsIjogInN1YiIsICJhaWQiOiAyMDY5NDl9";
        let dub = key_with_audio(sub, "dub");
        let data: Value = serde_json::from_slice(&b64_decode(&dub).unwrap()).unwrap();
        assert_eq!(data.s("l"), "dub");
        assert_eq!(data.s("i"), "mal:63382");
        assert_eq!(key_with_audio(sub, "sub"), sub);
        assert_eq!(key_with_audio(&dub, "sub"), sub, "back again, byte for byte");
    }

    #[test]
    fn seasons() {
        assert_eq!(season_of(12, 2026), ("WINTER", 2027));
        assert_eq!(season_of(1, 2027), ("WINTER", 2027));
        assert_eq!(season_of(4, 2027), ("SPRING", 2027));
        assert_eq!(season_of(10, 2026), ("FALL", 2026));
        assert_eq!(step_season("WINTER", 2027, -1), ("FALL", 2026));
        assert_eq!(step_season("FALL", 2026, 1), ("WINTER", 2027));
    }

    #[test]
    fn scores() {
        assert_eq!(score_lit("POINT_100", 86.0), 9);
        assert_eq!(score_of("POINT_100", 7), 70.0);
        assert_eq!(score_lit("POINT_5", 4.0), 4);
        assert_eq!(score_text("POINT_10_DECIMAL", 8.5), "8.5");
        assert_eq!(score_text("POINT_100", 0.0), "");
    }

    #[test]
    fn descriptions() {
        assert_eq!(plain("One<br><br>\nTwo &amp; <i>three</i>"), "One\n\nTwo & three");
        assert_eq!(plain("Story.<br><br>(Source: MAL Rewrite)"), "Story.");
    }
}

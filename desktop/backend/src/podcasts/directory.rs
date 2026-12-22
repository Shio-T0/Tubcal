//! Finding shows: Apple's podcast directory, which needs no key and no
//! account. It's told what you search for and the country you choose, never
//! what you follow or play.
use super::*;

const APPLE: &str = "https://itunes.apple.com";
const ANSWER_MAX: u64 = 8 * 1024 * 1024;

/// Apple's own numbers for the kinds of podcast.
pub const GENRES: [(i64, &str); 19] = [
    (1301, "Arts"),
    (1321, "Business"),
    (1303, "Comedy"),
    (1304, "Education"),
    (1483, "Fiction"),
    (1511, "Government"),
    (1512, "Health and fitness"),
    (1487, "History"),
    (1305, "Kids and family"),
    (1502, "Leisure"),
    (1310, "Music"),
    (1489, "News"),
    (1314, "Religion and spirituality"),
    (1533, "Science"),
    (1324, "Society and culture"),
    (1545, "Sports"),
    (1318, "Technology"),
    (1488, "True crime"),
    (1309, "TV and film"),
];

/// A show in the directory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub directory_id: i64,
    pub title: String,
    pub author: String,
    pub image: String,
    pub feed_url: String,
    pub genre: String,
    pub episodes: i64,
    pub latest_at: i64,
    pub explicit: bool,
}

/// An episode in the directory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundEpisode {
    pub guid: String,
    pub title: String,
    pub show: String,
    pub feed_url: String,
    pub image: String,
    pub about: String,
    pub published_at: i64,
    pub duration: f64,
}

fn ask(path: &str) -> Result<Value> {
    let (_, body) = fetch::small(&format!("{APPLE}{path}"), None, ANSWER_MAX)
        .map_err(|_| anyhow::anyhow!("Apple's directory didn't answer. Try again in a moment."))?;
    serde_json::from_slice(&body)
        .map_err(|_| anyhow::anyhow!("Apple's directory sent something Tubcal can't read."))
}

/// Two letters, or the United States.
fn country(code: &str) -> String {
    if code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphabetic()) {
        code.to_ascii_uppercase()
    } else {
        "US".into()
    }
}

fn day(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|t| t.timestamp())
        .unwrap_or(0)
}

fn show(v: &Value) -> Option<Found> {
    let feed_url = v.s("feedUrl");
    fetch::web(feed_url)?;
    Some(Found {
        directory_id: v.i("collectionId").unwrap_or(0),
        title: v.s("collectionName").trim().into(),
        author: v.s("artistName").trim().into(),
        image: v.s("artworkUrl600").into(),
        feed_url: feed_url.into(),
        genre: v.s("primaryGenreName").into(),
        episodes: v.i("trackCount").unwrap_or(0),
        latest_at: day(v.s("releaseDate")),
        explicit: v.s("contentAdvisoryRating") == "Explicit",
    })
}

fn episode(v: &Value) -> Option<FoundEpisode> {
    let feed_url = v.s("feedUrl");
    fetch::web(feed_url)?;
    let about = v.s("description");
    let about = if about.is_empty() {
        v.s("shortDescription")
    } else {
        about
    };
    Some(FoundEpisode {
        guid: v.s("episodeGuid").into(),
        title: v.s("trackName").trim().into(),
        show: v.s("collectionName").trim().into(),
        feed_url: feed_url.into(),
        image: v.s("artworkUrl600").into(),
        about: about
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(300)
            .collect(),
        published_at: day(v.s("releaseDate")),
        duration: v.f("trackTimeMillis").unwrap_or(0.) / 1000.,
    })
}

pub(super) fn search(term: &str, code: &str) -> Result<Vec<Found>> {
    let q = query(&[
        ("media", "podcast"),
        ("entity", "podcast"),
        ("term", term),
        ("country", &country(code)),
        ("limit", "40"),
    ]);
    let v = ask(&format!("/search{q}"))?;
    Ok(v.list("results").iter().filter_map(show).collect())
}

pub(super) fn search_episodes(term: &str, code: &str) -> Result<Vec<FoundEpisode>> {
    let q = query(&[
        ("media", "podcast"),
        ("entity", "podcastEpisode"),
        ("term", term),
        ("country", &country(code)),
        ("limit", "40"),
    ]);
    let v = ask(&format!("/search{q}"))?;
    Ok(v.list("results").iter().filter_map(episode).collect())
}

/// The most listened to in a country, in one genre or (0) in all of them. The
/// chart gives only numbers, so a second question fills them in.
pub(super) fn top(code: &str, genre: i64) -> Result<Vec<Found>> {
    let code = country(code);
    let genre = if genre > 0 {
        format!("/genre={genre}")
    } else {
        String::new()
    };
    let lower = code.to_ascii_lowercase();
    let chart = ask(&format!("/{lower}/rss/toppodcasts/limit=48{genre}/json"))?;
    let ids: Vec<&str> = chart["feed"]
        .list("entry")
        .iter()
        .map(|e| e["id"]["attributes"].s("im:id"))
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let q = query(&[("id", &ids.join(",")), ("country", &code)]);
    let v = ask(&format!("/lookup{q}"))?;
    let mut found: Vec<Found> = v.list("results").iter().filter_map(show).collect();
    // in the chart's order
    let place = |f: &Found| {
        let id = f.directory_id.to_string();
        ids.iter().position(|x| *x == id).unwrap_or(usize::MAX)
    };
    found.sort_by_key(place);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_become_shows_and_episodes() {
        let v = json!({"collectionId": 7, "collectionName": " Rain ", "artistName": "Anna",
            "feedUrl": "https://rain.example/feed", "artworkUrl600": "https://i.example/600.jpg",
            "primaryGenreName": "History", "trackCount": 42, "releaseDate": "2026-12-14T10:00:00Z",
            "contentAdvisoryRating": "Clean"});
        let s = show(&v).unwrap();
        assert_eq!((s.title.as_str(), s.episodes), ("Rain", 42));
        assert_eq!(s.latest_at, 1_797_242_400);
        assert!(show(&json!({"collectionName": "No feed"})).is_none());
        let e = episode(&json!({"trackName": "One", "collectionName": "Rain", "episodeGuid": "g",
            "feedUrl": "https://rain.example/feed", "trackTimeMillis": 90000, "description": "a\n\nb"}))
        .unwrap();
        assert_eq!((e.duration, e.about.as_str()), (90., "a b"));
        assert_eq!(country("pt"), "PT");
        assert_eq!(country("../x"), "US");
    }
}

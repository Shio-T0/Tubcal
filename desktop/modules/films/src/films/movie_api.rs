//! Movie catalogue for Films. Read a Popcorn API movies.json export in process
//! or ask the movie_api server for the same pages. Watch can also look up
//! one film via a Stremio add-on, falling back to the bundled YtsProvider.
pub(super) mod stremio;
use super::shape::{Details, Film, Release};
use crate::api::Get;
use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use tubcal_core::backend::MovieStream;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use url::Url;

const PAGE_SIZE: usize = 50;
const LOCAL: &str = "http://127.0.0.1:5000";

// Slint film ids are signed 32-bit numbers. Positive ids are Wikidata items,
// zero means unknown and negative ids round-trip to IMDb titles, even offline.
pub fn imdb(id: i64) -> Option<String> {
    (-999_999_999..=-1).contains(&id).then(|| format!("tt{:07}", -id))
}

pub fn film_id(s: &str) -> Option<i64> {
    let n = s.strip_prefix("tt")?.parse::<u32>().ok()?;
    let id = -i64::from(n);
    (imdb(id).as_deref() == Some(s)).then_some(id)
}

fn picture(s: &str) -> Option<String> {
    if s.len() > 8192 {
        return None;
    }
    let mut url = Url::parse(s).ok()?;
    if !url.username().is_empty() || url.password().is_some() || !url.has_host() {
        return None;
    }
    // Older exports use http://image.tmdb.org. The image loader requires HTTPS.
    if url.scheme() == "http" {
        url.set_scheme("https").ok()?;
    }
    url.set_fragment(None);
    tubcal_core::backend::public_media_url(url.as_str()).map(Into::into)
}

/// Only the adapter that performed the request determines the origin.
/// A provider label supplied by a catalogue must never enable autoplay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Catalogue,
    Stremio,
    Yts { reason: &'static str },
}

/// Only labels and an opaque key go to Slint. Stream addresses stay out of Saved.
#[derive(Clone, Debug)]
pub struct Stream {
    pub source: MovieStream,
    pub origin: Origin,
    pub height: u32,
    pub title: String,
    pub choice: String,
    pub note: String,
}

// Preserve international titles, but discard control characters and overrides
// that could reorder the app's own source labels.
fn text(s: &str, limit: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(limit).collect()
}

fn label(s: &str) -> String {
    text(s, 48)
}

fn streams(movie: &Value, origin: Origin) -> Vec<Stream> {
    let mut choices = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |v: &Value, lang: &str, quality: &str, torrent: bool| {
        if choices.len() >= 64 {
            return;
        }
        let address = v.as_str().unwrap_or_else(|| v.s("url"));
        let Some(mut source) = MovieStream::parse(address.trim(), torrent) else { return };
        if let Some(idx) = v.get("fileIdx").filter(|idx| !idx.is_null()) {
            let Some(number) = idx.as_u64() else { return };
            let Some(indexed) = source.with_file_index(number) else { return };
            source = indexed;
        }
        let lang = label(lang).to_ascii_uppercase();
        let quality = label(quality);
        if !seen.insert((source.clone(), lang.clone(), quality.clone())) {
            return;
        }
        for sub in v.list("subtitles").iter().chain(movie.list("subtitles")).take(32) {
            let url = sub.as_str().unwrap_or_else(|| sub.s("url"));
            let language = if sub.s("lang").is_empty() { sub.s("language") } else { sub.s("lang") };
            source.add_subtitle(url, &label(sub.s("label")), &label(language));
        }
        let height = quality.trim_end_matches('p').parse::<u32>().unwrap_or_default();
        let mut choice = vec![if quality.is_empty() { "Original".to_string() } else { quality.clone() }];
        if !lang.is_empty() {
            choice.push(lang.clone());
        }
        if source.is_p2p() {
            choice.push("P2P".into());
        }
        let mut title = vec![if source.is_p2p() { "Peer-to-peer" } else { "Stream" }.to_owned()];
        title.extend([lang.clone(), quality].into_iter().filter(|s| !s.is_empty()));
        let mut notes = Vec::new();
        let provider = label(v.s("provider"));
        if !provider.is_empty() {
            notes.push(provider);
        }
        let size = label(v.s("filesize"));
        if !size.is_empty() {
            notes.push(size);
        } else if let Some(bytes) = v.f("size").filter(|b| b.is_finite() && *b > 0.0) {
            notes.push(if bytes >= 1e9 { format!("{:.2} GB", bytes / 1e9) } else { format!("{:.0} MB", bytes / 1e6) });
        }
        if source.is_p2p() {
            for (singular, plural) in [("seed", "seeds"), ("peer", "peers")] {
                if let Some(n) = v.i(plural).or_else(|| v.i(singular)).filter(|n| *n >= 0) {
                    notes.push(format!("{n} {}", if n == 1 { singular } else { plural }));
                }
            }
        }
        if notes.is_empty() {
            notes.push("Movie catalogue".into());
        }
        let key = (source.is_p2p(), lang, std::cmp::Reverse(height));
        choices.push((key, Stream { source, origin, height, title: title.join(" · "), choice: choice.join(" · "), note: notes.join(" · ") }));
    };
    if let Some(languages) = movie.at("torrents").as_object() {
        for (lang, qualities) in languages {
            if let Some(qualities) = qualities.as_object() {
                for (quality, v) in qualities {
                    add(v, lang, quality, true);
                }
            }
        }
    }
    for v in movie.list("streams") {
        add(v, v.s("language"), v.s("quality"), false);
    }
    choices.sort_by(|a, b| a.0.cmp(&b.0));
    choices.into_iter().map(|(_, stream)| stream).collect()
}

#[derive(Clone)]
struct Movie {
    film: Film,
    streams: Vec<Stream>,
    certification: String,
    language: String,
    trailer: String,
    votes: i64,
    score: i64,
    watching: i64,
}

impl Movie {
    fn parse(v: &Value) -> Option<Self> {
        let id = film_id(v.s("imdb_id")).or_else(|| film_id(v.s("_id")))?;
        let title = text(v.s("title"), 512);
        if title.is_empty() || !matches!(v.s("type"), "" | "movie") {
            return None;
        }
        let images = v.at("images");
        let poster = picture(images.s("poster")).or_else(|| picture(images.s("banner"))).unwrap_or_default();
        let still = picture(images.s("fanart")).filter(|u| *u != poster).unwrap_or_default();
        let date = v
            .i("released")
            .filter(|t| *t != 0)
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|t| t.date_naive().to_string())
            .unwrap_or_default();
        // Both numbers and decimal strings occur in the API's examples.
        let year = v
            .f("year")
            .filter(|y| (1870.0..2200.0).contains(y))
            .map(|y| (y as i32).to_string())
            .unwrap_or_else(|| date.get(..4).unwrap_or_default().into());
        let genres = v
            .list("genres")
            .iter()
            .filter_map(Value::as_str)
            .filter(|g| !matches!(*g, "" | "unknown" | "none"))
            .take(32)
            .map(|g| label(g).replace('-', " "))
            .collect();
        let rating = v.at("rating");
        Some(Self {
            film: Film {
                id,
                title,
                year,
                date,
                poster,
                still,
                genres,
                minutes: v.f("runtime").filter(|m| (1.0..=100_000.0).contains(m)).unwrap_or_default() as i64,
                overview: text(&v.s("synopsis").replace(['\n', '\r', '\t'], " "), 16_384),
                ..Default::default()
            },
            streams: streams(v, Origin::Catalogue),
            certification: label(v.s("certification")),
            language: label(v.s("language")),
            trailer: v
                .get("trailer")
                .and_then(Value::as_str)
                .filter(|s| s.len() <= 8192)
                .and_then(crate::blocks::youtube_id)
                .unwrap_or_default(),
            votes: rating.i("votes").unwrap_or_default(),
            score: rating.i("percentage").unwrap_or_default(),
            watching: rating.i("watching").unwrap_or_default(),
        })
    }

    fn details(self) -> Details {
        let mut d = Details {
            imdb: imdb(self.film.id).unwrap_or_default(),
            film: self.film,
            streams: self.streams,
            trailer: self.trailer,
            catalogue_certificate: self.certification,
            ..Default::default()
        };
        if !d.film.date.is_empty() {
            d.releases.push(Release { date: d.film.date.clone(), precision: 11, places: Vec::new() });
        }
        if !self.language.is_empty() {
            d.languages.push(self.language.to_uppercase());
        }
        if (1..=100).contains(&self.score) {
            d.scores.push(("Catalogue rating".into(), format!("{}%", self.score)));
        }
        d
    }
}

enum Source {
    File(PathBuf),
    Server(Url),
}

impl Source {
    fn configured() -> Result<Self, String> {
        Self::selected()?.map_or_else(|| Self::server(LOCAL), Ok)
    }

    fn selected() -> Result<Option<Self>, String> {
        if let Ok(url) = std::env::var("TUBCAL_MOVIE_API_URL") {
            return Self::server(&url).map(Some);
        }
        if let Some(path) = std::env::var_os("TUBCAL_MOVIES_FILE") {
            return Ok(Some(Self::File(path.into())));
        }
        let preference = super::store::view("catalogue");
        if !preference.is_empty() {
            return Self::from_setting(&preference).map(Some);
        }
        let file = crate::local::state_dir().join("movies.json");
        if file.is_file() {
            return Ok(Some(Self::File(file)));
        }
        #[cfg(debug_assertions)]
        {
            let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../movie_api/tmp/movies.json");
            if file.is_file() {
                return Ok(Some(Self::File(file)));
            }
        }
        Ok(None)
    }

    fn from_setting(input: &str) -> Result<Self, String> {
        let path = super::library::expand(input);
        if path.is_absolute() {
            return Ok(Self::File(path));
        }
        Self::server(input)
    }

    fn server(base: &str) -> Result<Self, String> {
        let error = "Use an HTTPS movie API address or a local HTTP server.";
        let mut url = Url::parse(base.trim()).map_err(|_| error)?;
        let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
        if base.len() > 8192
            || !(url.scheme() == "https" || url.scheme() == "http" && local)
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(error.into());
        }
        url.path_segments_mut().map_err(|_| error)?.pop_if_empty().push("");
        Ok(Self::Server(url))
    }

    fn page(&self, page: usize, sort: &str, genre: &str, keywords: &str) -> Result<(Vec<Film>, bool), String> {
        if !(1..=10_000).contains(&page) {
            return Err("Invalid movie catalogue page.".into());
        }
        let genre = match genre {
            "scifi" => "science-fiction",
            "musical" => "music",
            g => g,
        };
        let sort = match sort {
            "name" | "rating" | "year" | "released" => sort,
            _ => "trending",
        };
        match self {
            Self::File(path) => Ok(local_page(read_export(path)?.as_slice(), page, sort, genre, keywords)),
            Self::Server(base) => {
                if keywords.encode_utf16().count() > 512 || keywords.contains('\0') {
                    return Err("Please use a shorter film search.".into());
                }
                let mut url = base.join(&format!("movies/{page}")).map_err(|_| "Invalid movie API address.")?;
                url.query_pairs_mut().append_pair("sort", sort).append_pair("order", if sort == "name" { "1" } else { "-1" });
                if !genre.is_empty() {
                    url.query_pairs_mut().append_pair("genre", genre);
                }
                if !keywords.is_empty() {
                    url.query_pairs_mut().append_pair("keywords", keywords);
                }
                let Some(v) = get(&url)? else { return Ok((Vec::new(), false)) };
                let rows = v.as_array().ok_or("The movie API didn't return a list of films.")?;
                if rows.len() > PAGE_SIZE {
                    return Err("The movie API returned too many films for one page.".into());
                }
                let mut seen = HashSet::new();
                let films: Vec<_> = rows.iter().filter_map(Movie::parse).map(|m| m.film).filter(|f| seen.insert(f.id)).collect();
                if films.is_empty() && !rows.is_empty() {
                    return Err("The movie API returned no valid movie records.".into());
                }
                Ok((films, rows.len() >= PAGE_SIZE))
            }
        }
    }

    fn movie(&self, id: i64) -> Result<Movie, String> {
        let key = imdb(id).ok_or("Invalid IMDb title.")?;
        let movie = match self {
            Self::File(path) => read_export(path)?.iter().find(|m| m.film.id == id).cloned(),
            Self::Server(base) => {
                let url = base.join(&format!("movie/{key}")).map_err(|_| "Invalid movie API address.")?;
                get(&url)?.as_ref().and_then(Movie::parse).filter(|m| m.film.id == id)
            }
        };
        movie.ok_or_else(|| "The catalogue has no entry for this film.".into())
    }
}

// A user may explicitly configure a private HTTPS catalogue. Plain HTTP
// must stay on loopback, even if the host's resolver changes its answer.
#[derive(Debug, Default)]
struct CatalogueResolver(DefaultResolver);

impl Resolver for CatalogueResolver {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = self.0.resolve(uri, config, timeout)?;
        if uri.scheme_str() != Some("https") && addresses.iter().any(|a| !a.ip().to_canonical().is_loopback()) {
            return Err(ureq::Error::Io(std::io::ErrorKind::PermissionDenied.into()));
        }
        Ok(addresses)
    }
}

fn get(url: &Url) -> Result<Option<Value>, String> {
    static CLIENT: OnceLock<ureq::Agent> = OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(3)))
            .timeout_global(Some(Duration::from_secs(8)))
            .user_agent(concat!("Tubcal/", env!("CARGO_PKG_VERSION")))
            .build();
        ureq::Agent::with_parts(config, DefaultConnector::default(), CatalogueResolver::default())
    });
    let mut response = client.get(url.as_str()).header("Accept", "application/json").call().map_err(|_| "Could not reach the movie API.")?;
    match response.status().as_u16() {
        204 => Ok(None),
        200 => response
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_json()
            .map(Some)
            .map_err(|_| "Could not read the movie API response.".into()),
        status => Err(format!("The movie API returned HTTP {status}.")),
    }
}

// Decode an export one record at a time. A large array of small records can
// otherwise consume many times the file size as a tree of serde_json Values.
struct ExportRows {
    movies: Vec<Movie>,
    seen: HashSet<i64>,
}

impl ExportRows {
    fn add(&mut self, value: &Value) -> Result<(), &'static str> {
        if let Some(movie) = Movie::parse(value).filter(|m| self.seen.insert(m.film.id)) {
            if self.movies.len() >= 250_000 {
                return Err("The movie catalogue has too many films.");
            }
            self.movies.push(movie);
        }
        Ok(())
    }
}

impl<'de> serde::de::Visitor<'de> for &mut ExportRows {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a list of movies")
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(value) = seq.next_element::<Value>()? {
            self.add(&value).map_err(serde::de::Error::custom)?;
        }
        Ok(())
    }
}

fn parse_export(bytes: &[u8]) -> Result<Vec<Movie>, String> {
    use serde::Deserializer;
    let mut rows = ExportRows { movies: Vec::new(), seen: HashSet::new() };
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let error = "The movie catalogue contains invalid JSON or exceeds the record limit.";
    if bytes.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'[') {
        parser.deserialize_seq(&mut rows).map_err(|_| error)?;
        parser.end().map_err(|_| error)?;
    } else {
        for doc in parser.into_iter::<Value>() {
            rows.add(&doc.map_err(|_| error)?)?;
        }
    }
    if rows.movies.is_empty() {
        return Err("The movie catalogue contains no films with IMDb ids.".into());
    }
    Ok(rows.movies)
}

struct Export {
    path: PathBuf,
    modified: SystemTime,
    size: u64,
    movies: Arc<Vec<Movie>>,
}

fn read_export(path: &Path) -> Result<Arc<Vec<Movie>>, String> {
    static CACHE: Mutex<Option<Export>> = Mutex::new(None);
    const LIMIT: u64 = 128 * 1024 * 1024;
    let error = "Could not read the movie catalogue file.";
    let meta = path.metadata().map_err(|_| error)?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("Choose a movies.json file up to 128 MB.".into());
    }
    let modified = meta.modified().map_err(|_| error)?;
    let mut cache = CACHE.lock().unwrap();
    if let Some(c) = cache.as_ref().filter(|c| c.path == path && c.modified == modified && c.size == meta.len()) {
        return Ok(Arc::clone(&c.movies));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|_| error)?.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| error)?;
    if bytes.len() as u64 > LIMIT {
        return Err("The movie catalogue is too large.".into());
    }
    let movies = Arc::new(parse_export(&bytes)?);
    *cache = Some(Export { path: path.into(), modified, size: meta.len(), movies: Arc::clone(&movies) });
    Ok(movies)
}

fn local_page(all: &[Movie], page: usize, sort: &str, genre: &str, keywords: &str) -> (Vec<Film>, bool) {
    let genre = genre.replace('-', " ");
    let query = keywords.to_lowercase();
    let mut matches: Vec<_> = all
        .iter()
        .filter(|m| {
            if !genre.is_empty() && !m.film.genres.iter().any(|g| g.eq_ignore_ascii_case(&genre)) {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            let title = m.film.title.to_lowercase();
            query.split_whitespace().all(|word| title.contains(word)) || imdb(m.film.id).as_deref() == Some(&query)
        })
        .collect();
    if sort == "name" {
        matches.sort_by_cached_key(|m| (m.film.title.to_lowercase(), m.film.id));
    } else {
        matches.sort_by(|a, b| {
            match sort {
                "year" => b.film.year.cmp(&a.film.year),
                "released" => b.film.date.cmp(&a.film.date),
                "rating" => (b.votes, b.score).cmp(&(a.votes, a.score)),
                _ => (b.watching, b.votes).cmp(&(a.watching, a.votes)),
            }
            .then_with(|| a.film.id.cmp(&b.film.id))
        });
    }
    let start = (page - 1) * PAGE_SIZE;
    let more = matches.len() > start + PAGE_SIZE;
    (matches.into_iter().skip(start).take(PAGE_SIZE).map(|m| m.film.clone()).collect(), more)
}

pub fn page(page: usize, sort: &str, genre: &str, keywords: &str) -> Result<(Vec<Film>, bool), String> {
    Source::configured()?.page(page, sort, genre, keywords)
}

pub fn details(id: i64) -> Result<Details, String> {
    Source::configured()?.movie(id).map(Movie::details)
}

/// A Wikipedia title keeps its Wikidata identity. Only its playback choices
/// come from the matching catalogue record.
pub fn catalogue_streams(id: i64) -> Result<Vec<Stream>, String> {
    let source = match Source::selected()? {
        Some(source) => source,
        None => {
            // Port 5000 is also used for sign-in. Don't send a film ID to
            // an unconfigured service unless it returns real movie records.
            let local = Source::server(LOCAL)?;
            if !matches!(local.page(1, "trending", "", ""), Ok((films, _)) if !films.is_empty()) {
                return Err("No movie catalogue is connected.".into());
            }
            local
        }
    };
    source.movie(id).map(|movie| movie.streams)
}

/// Only Watch triggers provider lookups. No speculative requests to the
/// fallback service when the add-on returns supported choices.
pub fn provider_streams(id: i64, allow_yts: bool) -> Result<Vec<Stream>, String> {
    let key = imdb(id).ok_or("Invalid IMDb title.")?;
    // The setting may change while waiting for the add-on. Check again immediately before fallback.
    lookup_providers(&key, &stremio::configured(), || allow_yts && !super::store::p2p_disabled(), fetch_provider)
}

fn fetch_provider(url: &str, seconds: u64) -> Result<Value, String> {
    tubcal_core::backend::public_video_api(url, Duration::from_secs(seconds)).map_err(|e| e.to_string())
}

pub(super) fn lookup_providers(
    key: &str,
    addon: &str,
    allow_yts: impl FnOnce() -> bool,
    mut fetch: impl FnMut(&str, u64) -> Result<Value, String>,
) -> Result<Vec<Stream>, String> {
    let first = stremio::endpoint(addon, key).and_then(|url| fetch(url.as_str(), 6)).and_then(|response| stremio::results(&response));
    let reason = match first {
        Ok(choices) if !choices.is_empty() => return Ok(choices),
        Ok(_) if addon.trim().is_empty() => "Stremio’s Public Domain Movies has no playable stream for this film.",
        Ok(_) => "Stremio returned no supported streams.",
        Err(_) => "The Stremio add-on could not be reached or returned invalid data.",
    };
    if !allow_yts() {
        return Err(reason.into());
    }
    let url = format!("https://yts.pw/api/v2/list_movies.json?query_term={key}&limit=1");
    let response = fetch(&url, 12).map_err(|_| format!("{reason} YTS lookup failed."))?;
    provider_results(&response, key, reason).map_err(|e| format!("{reason} {e}"))
}

/// Port of movie_api's YtsProvider. Use the content hash alone, never
/// provider-supplied trackers, torrent URLs, or external media links.
fn provider_results(response: &Value, key: &str, reason: &'static str) -> Result<Vec<Stream>, String> {
    if response.s("status") != "ok" || !response.at("data").is_object() {
        return Err("YTS returned an invalid response.".into());
    }
    let Some(movie) = response.at("data").list("movies").iter().find(|m| m.s("imdb_code") == key) else {
        return Err("YTS has no entry for this film.".into());
    };
    let language = match movie.s("language") {
        "English" => "en",
        lang => lang,
    };
    let mut rows = Vec::new();
    for torrent in movie.list("torrents").iter().take(64) {
        let hash = torrent.s("hash");
        if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        // A provider can offer multiple encodings at the same resolution.
        let mut provider = String::from("YTS");
        for field in ["type", "video_codec"] {
            let detail = label(torrent.s(field));
            if !detail.is_empty() {
                provider.push_str(" · ");
                provider.push_str(&detail);
            }
        }
        rows.push(serde_json::json!({
            "url": format!("magnet:?xt=urn:btih:{hash}"),
            "provider": provider, "language": label(language), "quality": label(torrent.s("quality")),
            "seeds": torrent.i("seeds"), "peers": torrent.i("peers"),
            "filesize": label(torrent.s("size")), "size": torrent.i("size_bytes"),
        }));
    }
    let choices = streams(&serde_json::json!({"streams":rows}), Origin::Yts { reason });
    if choices.is_empty() {
        return Err("YTS returned no playable streams for this film.".into());
    }
    Ok(choices)
}

pub fn from_environment() -> bool {
    std::env::var_os("TUBCAL_MOVIE_API_URL").is_some() || std::env::var_os("TUBCAL_MOVIES_FILE").is_some()
}

pub fn check(input: &str) -> Result<(), String> {
    if !input.is_empty() {
        Source::from_setting(input)?.page(1, "trending", "", "")?;
    }
    Ok(())
}

pub fn trending() -> Result<Vec<Film>, String> {
    let source = Source::configured()?;
    match source.page(1, "trending", "", "") {
        Ok((films, _)) => Ok(films),
        // A missing default server is normal for installations without a catalogue.
        Err(_) if matches!(source, Source::Server(_)) && !from_environment() && super::store::view("catalogue").is_empty() => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn bundled_provider_matches_the_exact_imdb_id_and_ignores_external_links() {
        crate::films::catalogue_test::peers();
        let hash = "0123456789012345678901234567890123456789";
        let response = json!({"status":"ok","data":{"movies":[
            {"imdb_code":"tt0000001","torrents":[{"hash":"a".repeat(40),"quality":"720p"}]},
            {"imdb_code":"tt0816692","language":"English","torrents":[
                {"hash":hash,"quality":"1080p","size":"2 GB","seeds":3,"peers":1,"video_codec":"x265","url":"http://localhost/bad"},
                {"hash":hash,"quality":"1080p"},
                {"hash":format!("{hash}&tr=http://localhost/bad")},
                {"hash":"z".repeat(40),"url":"https://example.org/ignore.torrent"}
            ]}
        ]}});
        let choices = provider_results(&response, "tt0816692", "No Stremio results.").unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].title, "Peer-to-peer · EN · 1080p");
        assert_eq!(choices[0].note, "YTS · x265 · 2 GB · 3 seeds · 1 peer");
        assert_eq!(choices[0].source, MovieStream::parse(&format!("magnet:?xt=urn:btih:{hash}"), true).unwrap());
        assert!(provider_results(&response, "tt0816693", "").is_err());
        assert!(provider_results(&json!({"status":"error"}), "tt0816692", "").is_err());
        assert!(provider_streams(13417189, true).is_err());
    }

    #[test]
    #[ignore = "queries the default providers for metadata without joining any peers"]
    fn live_provider_metadata() {
        stremio::check("https://caching.stremio.net/publicdomainmovies.now.sh/manifest.json").unwrap();
        for (imdb, title) in [("tt0063350", "Night of the Living Dead"), ("tt0816692", "Interstellar")] {
            let mut requests = 0;
            let choices = lookup_providers(
                imdb,
                "",
                || true,
                |url, seconds| {
                    requests += 1;
                    fetch_provider(url, seconds)
                },
            )
            .unwrap();
            assert!(!choices.is_empty());
            if imdb == "tt0063350" {
                assert_eq!(requests, 1);
                assert!(choices[0].note.starts_with("Stremio"));
            }
            println!("{title}: {} choices from {} in {requests} request(s)", choices.len(), choices[0].note.split(" · ").next().unwrap());
        }
    }

    #[test]
    fn ids_are_stable_across_saved_and_catalogue_entries() {
        for s in ["tt0000001", "tt0053604", "tt1375666", "tt12345678"] {
            let id = film_id(s).unwrap();
            assert!(id < 0);
            assert_eq!(imdb(id).as_deref(), Some(s));
            assert_eq!(super::super::saved_id(id), format!("imdb:film:{s}"));
            assert_eq!(super::super::film_url(&Film { id, ..Default::default() }), format!("https://www.imdb.com/title/{s}/"));
        }
        for bad in ["tt0000000", "tt1", "tt00000001", "Q1234567", "tt1234567/other", "tt9999999999"] {
            assert!(film_id(bad).is_none());
        }
        assert_eq!(super::super::saved_id(163038), "wikidata:film:Q163038");
    }

    #[test]
    fn reads_movie_api_metadata_and_normalizes_pictures_and_trailer() {
        let v = json!({
            "imdb_id": "tt1375666", "title": "Inception", "year": "2010", "runtime": "148",
            "released": 1279238400, "genres": ["science-fiction", "action"],
            "certification": "PG-13", "language": "en", "synopsis": "A story.",
            "rating": {"percentage": 88, "votes": 25134, "watching": 2},
            "images": {"poster":"http://image.tmdb.org/poster.jpg","fanart":"https://example.org/still.jpg"},
            "trailer": "http://youtube.com/watch?v=xitHF0IPJSQ"
        });
        let d = Movie::parse(&v).unwrap().details();
        assert_eq!(d.film.id, -1375666);
        assert_eq!(d.film.year, "2010");
        assert_eq!(d.film.minutes, 148);
        assert_eq!(d.film.genres, ["science fiction", "action"]);
        assert_eq!(d.film.poster, "https://image.tmdb.org/poster.jpg");
        assert_eq!(d.film.still, "https://example.org/still.jpg");
        assert_eq!(d.releases[0].date, "2010-07-16");
        assert_eq!(d.trailer, "xitHF0IPJSQ");
        assert_eq!(d.scores[0].1, "88%");
        assert_eq!(d.catalogue_certificate, "PG-13");
        assert_eq!(d.languages, ["EN"]);
        assert!(d.free.is_empty());
        assert!(picture("file:///etc/passwd").is_none());
        assert!(picture("images/posterholder.png").is_none());
    }

    #[test]
    fn catalogue_content_stays_within_display_and_network_limits() {
        for url in ["https://127.0.0.1/film", "https://[::1]/film", "https://localhost./film", "https://example.org:8443/film"] {
            assert!(picture(url).is_none());
            assert!(MovieStream::parse(url, false).is_none());
        }
        let entry = json!({
            "imdb_id": "tt0000001", "title": "Title\u{0000}\u{202e}", "synopsis": "a".repeat(20_000),
            "torrents": {"en":{"720p":{"url":"https://example.org/film.torrent","provider":"Test\u{202e}\n"}}},
            "streams": [{"url":"file:///local"}, {"url":"http://localhost:5000/file"}]
        });
        let d = Movie::parse(&entry).unwrap().details();
        assert_eq!(d.film.title, "Title");
        assert_eq!(d.film.overview.len(), 16_384);
        assert_eq!(d.streams.len(), 1);
        assert_eq!(d.streams[0].note, "Test");
        assert!(parse_export(b"[] trailing text").is_err());
        let server = Source::server("http://localhost:5000/").unwrap();
        assert!(server.page(1, "name", "", &"a".repeat(513)).unwrap_err().contains("shorter"));
    }

    #[test]
    fn handles_mongo_exports_and_native_search() {
        let data = br#"{"_id":"tt0000001","title":"The First Film","year":2001,"genres":["science-fiction"],"rating":{"votes":10}}
{"_id":"tt0000002","title":"Another Film","year":2005,"rating":{"watching":15}}
{"_id":"tt0000001","title":"Duplicate"}
{"_id":"tt0000003","type":"show","title":"A show"}"#;
        let movies = parse_export(data).unwrap();
        assert_eq!(movies.len(), 2);
        let first = |sort| local_page(&movies, 1, sort, "", "").0[0].id;
        assert_eq!(first("rating"), -1);
        assert_eq!(first("trending"), -2);
        assert_eq!(first("name"), -2);
        let (page, more) = local_page(&movies, 1, "name", "science-fiction", "fIrSt film");
        assert!(!more);
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].year, "2001");
        assert!(parse_export(b"not json").is_err());
    }

    #[test]
    fn export_pages_and_detail_use_the_same_source() {
        let path = std::env::temp_dir().join(format!("tubcal-films-{}.json", std::process::id()));
        let rows: Vec<_> =
            (1..=51).map(|i| json!({"_id": format!("tt{i:07}"), "title": format!("Film {i:02}"), "genres": ["science-fiction"]})).collect();
        serde_json::to_writer(std::fs::File::create_new(&path).unwrap(), &rows).unwrap();
        let source = Source::File(path.clone());
        let (first, more) = source.page(1, "name", "scifi", "").unwrap();
        assert_eq!(first.len(), 50);
        assert!(more);
        let (last, more) = source.page(2, "name", "scifi", "").unwrap();
        assert_eq!(last.len(), 1);
        assert!(!more);
        assert_eq!(source.movie(last[0].id).unwrap().film.title, "Film 51");
        std::fs::write(&path, b"[]").unwrap();
        assert!(source.movie(last[0].id).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn movie_server_routes_queries_and_empty_pages() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = Source::server(&format!("http://{}/api/", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let record = r#"{"imdb_id":"tt0053604","title":"Psycho","runtime":109,
                "streams":[{"url":"https://example.org/film.m3u8","quality":"HD","language":"en"}],
                "torrents":{"pt":{"720p":{"url":"https://example.org/movie.torrent","seeds":2,"peers":1},
                "1080p":{"url":"https://example.org/other.torrent"},"480p":{"url":"file:///wrong"}}}}"#;
            for (route, status, body) in [
                ("/api/movies/1?sort=name&order=1&genre=science-fiction&keywords=A+%26+B", "200 OK", format!("[{record}]")),
                ("/api/movie/tt0053604", "200 OK", record.into()),
                ("/api/movies/2?sort=trending&order=-1", "204 No Content", String::new()),
                ("/api/movie/tt0000002", "200 OK", record.into()),
                ("/api/movies/1?sort=rating&order=-1", "503 Unavailable", String::new()),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(&socket).lines();
                assert_eq!(lines.next().unwrap().unwrap(), format!("GET {route} HTTP/1.1"));
                for line in lines {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let (films, more) = source.page(1, "name", "scifi", "A & B").unwrap();
        assert_eq!(films.len(), 1);
        assert!(!more);
        let d = source.movie(films[0].id).unwrap().details();
        assert_eq!(d.film.minutes, 109);
        assert_eq!(d.streams.len(), 3);
        assert!(!d.streams[0].source.is_p2p());
        assert_eq!(d.streams[1].title, "Peer-to-peer · PT · 1080p");
        assert_eq!(d.streams[2].note, "2 seeds · 1 peer");
        let (empty, more) = source.page(2, "trending", "", "").unwrap();
        assert!(empty.is_empty() && !more);
        assert!(source.movie(-2).is_err());
        assert!(source.page(1, "rating", "", "").is_err());
        server.join().unwrap();
        for bad in ["http://example.org", "https://user:password@example.org", "http://localhost:5000/?key=abc", "file:///tmp"] {
            assert!(Source::server(bad).is_err());
        }
    }
}

//! Stremio's movie stream resource. Never forward an add-on's HTTP headers,
//! trackers, launch URLs or archive sources to mpv.
use super::{Stream, film_id, label, streams};
use crate::api::Get;
use serde_json::{Value, json};
use std::time::Duration;
use url::Url;

// Stremio/stremio-official-addons, org.stremio.pubdomainmovies.
const DEFAULT: &str = "https://caching.stremio.net/publicdomainmovies.now.sh/manifest.json";
const ENV: &str = "TUBCAL_STREMIO_ADDON_URL";

pub fn from_environment() -> bool {
    std::env::var_os(ENV).is_some()
}

pub fn configured() -> String {
    std::env::var(ENV).unwrap_or_else(|_| super::super::store::view("stremio"))
}

fn manifest(input: &str) -> Result<Url, String> {
    let input = input.trim();
    let input = if input.is_empty() { DEFAULT } else { input };
    let https;
    let input = if let Some(tail) = input.strip_prefix("stremio://") {
        https = format!("https://{tail}");
        &https
    } else {
        input
    };
    tubcal_core::backend::public_media_url(input)
        .filter(|url| url.path().ends_with("/manifest.json") && url.query().is_none() && url.fragment().is_none())
        .ok_or_else(|| "Enter a public HTTPS or stremio:// link ending in /manifest.json.".into())
}

pub(super) fn endpoint(input: &str, imdb: &str) -> Result<Url, String> {
    film_id(imdb).ok_or("Invalid IMDb title.")?;
    manifest(input)?.join(&format!("stream/movie/{imdb}.json")).map_err(|_| "Invalid Stremio add-on URL.".into())
}

fn supports_movies(m: &Value) -> bool {
    let movie = |v: &Value| v.list("types").iter().any(|t| t == "movie");
    let imdb = |v: &Value| v.get("idPrefixes").is_none() || v.list("idPrefixes").iter().filter_map(Value::as_str).any(|p| "tt".starts_with(p));
    !m.at("behaviorHints").b("adult")
        && !m.at("behaviorHints").b("configurationRequired")
        && m.list("resources").iter().any(|r| {
            (r == "stream" || r.s("name") == "stream")
                && movie(if r.get("types").is_some() { r } else { m })
                && imdb(if r.get("idPrefixes").is_some() { r } else { m })
        })
}

pub fn check(input: &str) -> Result<(), String> {
    if input.trim().is_empty() {
        return Ok(());
    }
    let url = manifest(input)?;
    let m = tubcal_core::backend::public_video_api(url.as_str(), Duration::from_secs(6))
        .map_err(|_| "Could not read the Stremio manifest. Check the URL and connection.")?;
    if !supports_movies(&m) {
        return Err("Choose a configured Stremio add-on that provides movie streams by IMDb ID.".into());
    }
    Ok(())
}

fn quality(row: &Value) -> String {
    for s in [row.s("quality"), row.s("name"), row.s("description"), row.s("title"), row.at("behaviorHints").s("filename")] {
        for word in s.chars().take(256).collect::<String>().split(|c: char| !c.is_ascii_alphanumeric()) {
            match word.to_ascii_lowercase().as_str() {
                "4k" | "uhd" => return "2160p".into(),
                "fhd" => return "1080p".into(),
                "2160p" | "1440p" | "1080p" | "720p" | "576p" | "480p" | "360p" | "240p" => return word.to_ascii_lowercase(),
                _ => {}
            }
        }
    }
    label(row.s("quality"))
}

fn stream(row: &Value) -> Option<Value> {
    let hints = row.at("behaviorHints");
    if hints.get("proxyHeaders").is_some() || hints.b("adult") {
        return None;
    }
    let hash = row.s("infoHash");
    let url = if !hash.is_empty() {
        if hash.len() != 40 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) || !row.s("url").is_empty() {
            return None;
        }
        format!("magnet:?xt=urn:btih:{hash}")
    } else {
        tubcal_core::backend::public_media_url(row.s("url"))?.into()
    };
    let quality = quality(row);
    let name = label(&row.s("name").replace(['\r', '\n'], " "));
    let provider =
        if name.is_empty() || name.eq_ignore_ascii_case(&quality) || name.contains("://") { "Stremio".into() } else { format!("Stremio · {name}") };
    let lang = if row.s("language").is_empty() { row.s("lang") } else { row.s("language") };
    Some(json!({
        "url":url, "fileIdx":row.get("fileIdx"), "quality":quality, "language":label(lang), "provider":provider,
        "size":hints.i("videoSize").or_else(||row.i("size")), "seeds":row.i("seeds"), "peers":row.i("peers"),
        "subtitles":row.get("subtitles")
    }))
}

pub(in crate::films) fn results(response: &Value) -> Result<Vec<Stream>, String> {
    let rows = response.get("streams").and_then(Value::as_array).ok_or("Invalid Stremio response.")?;
    let rows = rows.iter().take(256).filter_map(stream).collect::<Vec<_>>();
    Ok(streams(&json!({"streams":rows}), super::Origin::Stremio))
}

#[cfg(test)]
mod tests {
    use super::super::lookup_providers;
    use super::*;
    use tubcal_core::backend::MovieStream;

    const HASH: &str = "0123456789012345678901234567890123456789";

    #[test]
    fn manifest_urls_and_movie_capabilities() {
        let custom = "stremio://example.org/account%2Fsettings/manifest.json";
        assert_eq!(endpoint(custom, "tt0063350").unwrap().as_str(), "https://example.org/account%2Fsettings/stream/movie/tt0063350.json");
        assert_eq!(endpoint("", "tt0063350").unwrap().as_str(), "https://caching.stremio.net/publicdomainmovies.now.sh/stream/movie/tt0063350.json");
        for bad in [
            "https://localhost/manifest.json",
            "http://example.org/manifest.json",
            "stremio://127.0.0.1/manifest.json",
            "https://example.org/configure",
            "https://example.org/manifest.json?token=value",
            "https://user:pass@example.org/manifest.json",
        ] {
            assert!(manifest(bad).is_err());
        }
        assert!(endpoint(custom, "../other").is_err());
        assert!(supports_movies(&json!({"types":["movie"],"resources":["catalog","stream"],"idPrefixes":["tt"]})));
        assert!(supports_movies(&json!({"resources":[{"name":"stream","types":["movie","series"],"idPrefixes":["tt"]}]})));
        assert!(!supports_movies(&json!({"types":["movie"],"resources":["meta"]})));
        assert!(!supports_movies(&json!({"types":["movie"],"resources":[{"name":"stream","types":["series"]}]})));
        assert!(!supports_movies(&json!({"types":["movie"],"resources":["stream"],"idPrefixes":["other:"]})));
    }

    #[test]
    fn stremio_first_keeps_indexes_and_subtitles_without_a_fallback_request() {
        crate::films::catalogue_test::peers();
        let mut calls = 0;
        let choices = lookup_providers(
            "tt0063350",
            "",
            || true,
            |url, _| {
                assert!(url.ends_with("/stream/movie/tt0063350.json"));
                calls += 1;
                Ok(json!({"streams":[
                    {"infoHash":HASH, "fileIdx":0, "name":"1080p", "sources":["tracker:http://localhost"]},
                    {"infoHash":HASH, "fileIdx":2, "name":"1080p"},
                    {"infoHash":HASH, "fileIdx":2, "name":"1080p"},
                    {"url":"https://example.org/movie.m3u8", "name":"Studio", "description":"Film.4K.WEB", "lang":"pt",
                        "behaviorHints":{"videoSize":2000000000u64},
                        "subtitles":[{"url":"https://example.org/pt.vtt","lang":"pt","label":"Português"}]}
                ]}))
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(choices.len(), 3);
        assert_eq!(choices[0].choice, "2160p · PT");
        assert_eq!(choices[0].note, "Stremio · Studio · 2.00 GB");
        let mut expected = MovieStream::parse("https://example.org/movie.m3u8", false).unwrap();
        expected.add_subtitle("https://example.org/pt.vtt", "Português", "pt");
        assert_eq!(choices[0].source, expected);
        let source = MovieStream::parse(&format!("magnet:?xt=urn:btih:{HASH}"), true).unwrap();
        assert_eq!(choices[1].source, source.clone().with_file_index(0).unwrap());
        assert_eq!(choices[2].source, source.with_file_index(2).unwrap());
    }

    #[test]
    fn disabling_p2p_during_lookup_skips_yts() {
        crate::films::catalogue_test::peers();
        let enabled = std::cell::Cell::new(true);
        let result = lookup_providers(
            "tt0816692",
            "",
            || enabled.get(),
            |url, _| {
                assert!(url.ends_with("/stream/movie/tt0816692.json"));
                enabled.set(false);
                Ok(json!({"streams":[]}))
            },
        );
        assert!(result.unwrap_err().contains("Public Domain Movies"));
    }

    #[test]
    fn with_existing_choices_retry_only_stremio() {
        crate::films::catalogue_test::peers();
        let mut calls = 0;
        let reason = lookup_providers(
            "tt0816692",
            "",
            || false,
            |url, _| {
                calls += 1;
                assert!(url.ends_with("/stream/movie/tt0816692.json"));
                Ok(json!({"streams":[]}))
            },
        )
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(reason.contains("Public Domain Movies"));
    }

    #[test]
    fn empty_unsupported_or_unavailable_addon_falls_back_once() {
        crate::films::catalogue_test::peers();
        for first in [
            Err("Timeout".to_string()),
            Ok(json!({"invalid": true})),
            Ok(json!({"streams":[]})),
            Ok(json!({"streams":[
                {"externalUrl":"https://example.org/watch"}, {"ytId":"trailer"},
                {"url":"http://127.0.0.1/private"}, {"url":"file:///film"},
                {"url":"https://example.org/movie.mp4","behaviorHints":{"proxyHeaders":{"request":{"Cookie":"value"}}}},
                {"infoHash":"bad"}, {"infoHash":HASH,"fileIdx":-1}, {"infoHash":HASH,"fileIdx":512}
            ]})),
        ] {
            let mut urls = Vec::new();
            let choices = lookup_providers(
                "tt0816692",
                "https://example.org/prefix/manifest.json",
                || true,
                |url, _| {
                    urls.push(url.to_string());
                    if urls.len() == 1 {
                        return first.clone();
                    }
                    Ok(json!({"status":"ok","data":{"movies":[{"imdb_code":"tt0816692","torrents":[{"hash":HASH,"quality":"720p"}]}]}}))
                },
            )
            .unwrap();
            assert_eq!(
                urls,
                ["https://example.org/prefix/stream/movie/tt0816692.json", "https://yts.pw/api/v2/list_movies.json?query_term=tt0816692&limit=1"]
            );
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].note, "YTS");
        }
        let error = lookup_providers("tt0816692", "https://example.org/secret/manifest.json", || true, |url, _| Err(url.to_owned())).unwrap_err();
        assert!(error.contains("Stremio") && error.contains("YTS") && !error.contains("secret"));
    }
}

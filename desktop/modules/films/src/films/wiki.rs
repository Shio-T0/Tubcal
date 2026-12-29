//! Wikipedia and Wikidata, read by the app itself: English Wikipedia's API
//! (search, summaries, posters, articles), Wikidata's API (each film's and
//! person's record), the Wikidata Query Service (the few questions the APIs
//! can't answer: release dates in a span, films that share their makers,
//! someone's films) and Wikimedia's page-view counts.
//!
//! Each request identifies Tubcal to Wikimedia. Provider errors apply to
//! the individual request. If a lookup fails, an older cached answer can
//! still be used.

use crate::local::cache_dir;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Kept answers: an hour, a day, a week, a month.
pub const HOUR: i64 = 3600;
pub const DAY: i64 = 86400;
pub const WEEK: i64 = 7 * DAY;
pub const MONTH: i64 = 30 * DAY;

const WIKIPEDIA: &str = "https://en.wikipedia.org/w/api.php";
const WIKIDATA: &str = "https://www.wikidata.org/w/api.php";
const QUERY: &str = "https://query.wikidata.org/sparql";

/// Who's asking, as Wikimedia's User-Agent policy wants it said.
fn user_agent() -> String {
    format!("Tubcal/{} (https://github.com/Shio-T0/Tubcal) ureq/3", env!("CARGO_PKG_VERSION"))
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        tubcal_core::backend::public_https_agent(ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(45)))
            .user_agent(user_agent()))
    })
}

/// Whether an address is one of Wikimedia's picture hosts.
pub fn is_picture_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    matches!(host, "upload.wikimedia.org" | "thumb.wikimedia.org" | "commons.wikimedia.org")
}

/// Download an image from a Wikimedia picture host.
pub fn picture(url: &str) -> Result<Vec<u8>, String> {
    if !is_picture_host(url) {
        return Err("Not one of Wikimedia's picture hosts.".into());
    }
    let mut resp = agent().get(url)
        .header("Accept", "image/avif,image/webp,image/png,image/jpeg,image/*;q=0.8")
        .call()
        .map_err(|_| "The picture couldn't be fetched.".to_string())?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Wikimedia answered {status} for the picture."));
    }
    if !is_picture_host(&ureq::ResponseExt::get_uri(&resp).to_string()) {
        return Err("The picture moved off Wikimedia's hosts.".into());
    }
    resp.body_mut().with_config().limit(12 * 1024 * 1024).read_to_vec().map_err(|_| "The picture didn't download completely.".to_string())
}

// ── one request ─────────────────────────────────────────────────────────────

enum Body<'a> {
    None,
    Form(&'a [(&'a str, &'a str)]),
}

const BUSY: &str = "Wikipedia’s search is busy. Try again later.";

/// One request. Wikipedia's search turns some away while it's busy, for a moment:
/// those are asked once more.
fn call(url: &str, body: Body, accept: &str) -> Result<Value, String> {
    match body {
        Body::None => call_once(url, Body::None, accept).or_else(|e| {
            if e != BUSY {
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(1200));
            call_once(url, Body::None, accept)
        }),
        form => call_once(url, form, accept),
    }
}

fn call_once(url: &str, body: Body, accept: &str) -> Result<Value, String> {
    #[cfg(test)]
    if std::env::var_os("TUBCAL_TEST_FILM_PROFILE").is_some() {
        return Err("Offline film test profile.".into());
    }
    let query = url == QUERY;
    let a = agent();
    let resp = match body {
        Body::None => a.get(url).header("Accept", accept).call(),
        Body::Form(pairs) => a.post(url).header("Accept", accept).send_form(pairs.iter().copied()),
    };
    let mut resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Timeout(_)) => return Err(if query { "Wikidata's query service took too long to answer." } else { "Wikipedia took too long to answer." }.into()),
        Err(ureq::Error::HostNotFound) => return Err("Can't reach Wikipedia. Check your connection.".into()),
        Err(_) => return Err("Wikipedia didn't answer.".into()),
    };
    let status = resp.status().as_u16();
    if status == 429 || status == 503 {
        let service = if query { "Wikidata's query service" } else { "Wikimedia" };
        return Err(format!("{service} declined the request (HTTP {status})."));
    }
    let v: Value = resp.body_mut().with_config().limit(32 * 1024 * 1024).read_json().unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        return Err(match status {
            403 => "Wikipedia refused the request.".to_string(),
            404 => "Wikipedia doesn't know this one.".to_string(),
            s if s >= 500 => "Wikipedia isn't answering properly just now.".to_string(),
            s => format!("Wikipedia answered {s}."),
        });
    }
    // the APIs say what went wrong in a 200
    if let Some(e) = v.get("error") {
        let code = e.get("code").and_then(Value::as_str).unwrap_or("");
        if code == "maxlag" || code == "ratelimited" {
            return Err("Wikimedia asked Tubcal to try again later.".into());
        }
        let info = e.get("info").and_then(Value::as_str).unwrap_or(code);
        if info.contains("too busy") || code.contains("too-busy") {
            return Err(BUSY.into());
        }
        return Err(format!("Wikipedia said: {info}"));
    }
    Ok(v)
}

// ── kept answers ────────────────────────────────────────────────────────────

fn disk_path(key: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    let name: String = h.finalize().iter().take(20).map(|b| format!("{b:02x}")).collect();
    cache_dir().join("films").join(format!("{name}.json"))
}

static MEM: Mutex<Option<HashMap<String, (i64, Value)>>> = Mutex::new(None);

fn kept(key: &str) -> Option<(i64, Value)> {
    if let Some(hit) = MEM.lock().unwrap().as_ref().and_then(|m| m.get(key).cloned()) {
        return Some(hit);
    }
    let raw = std::fs::read(disk_path(key)).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let at = v.get("at")?.as_i64()?;
    let body = v.get("body")?.clone();
    remember(key, at, &body);
    Some((at, body))
}

fn remember(key: &str, at: i64, body: &Value) {
    let mut g = MEM.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 1500 {
        m.clear();
    }
    m.insert(key.to_string(), (at, body.clone()));
}

fn keep(key: &str, body: &Value) {
    let at = crate::fmt::now();
    remember(key, at, body);
    if let Ok(bytes) = serde_json::to_vec(&json!({ "at": at, "body": body })) {
        let _ = crate::local::write_private(&disk_path(key), &bytes, false);
    }
}

static EXPIRED: Mutex<Vec<(String, i64)>> = Mutex::new(Vec::new());

/// Read again what's kept: everything (`""`), or the keys that start so. The
/// copies stay as the fallback, but count as out of date.
pub fn expire(prefix: &str) {
    let mut g = MEM.lock().unwrap();
    if let Some(m) = g.as_mut() {
        for (k, v) in m.iter_mut() {
            if k.starts_with(prefix) {
                v.0 = 0;
            }
        }
    }
    drop(g);
    EXPIRED.lock().unwrap().push((prefix.to_string(), crate::fmt::now()));
}

fn expired_since(key: &str, at: i64) -> bool {
    EXPIRED.lock().unwrap().iter().any(|(p, when)| key.starts_with(p.as_str()) && at <= *when)
}

/// What `fetch` gives, kept for `ttl` seconds under `key`. When it fails, a
/// copy of any age is better than nothing.
pub fn cached(key: &str, ttl: i64, fetch: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
    let old = kept(key);
    if let Some((at, body)) = &old {
        if crate::fmt::now() - at < ttl && !expired_since(key, *at) {
            return Ok(body.clone());
        }
    }
    match fetch() {
        Ok(v) => {
            keep(key, &v);
            Ok(v)
        }
        Err(e) => match old {
            Some((_, body)) => Ok(body),
            None => Err(e),
        },
    }
}

/// What's kept under `key` if it's younger than `ttl`.
pub fn fresh(key: &str, ttl: i64) -> Option<Value> {
    kept(key).filter(|(at, _)| crate::fmt::now() - at < ttl && !expired_since(key, *at)).map(|(_, v)| v)
}

pub fn put(key: &str, v: &Value) {
    keep(key, v);
}

// ── the four doors ──────────────────────────────────────────────────────────

fn with_format(params: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = params.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if !params.iter().any(|(k, _)| *k == "action") {
        out.push(("action".into(), "query".into()));
    }
    out.push(("format".into(), "json".into()));
    out.push(("formatversion".into(), "2".into()));
    out
}

fn url_of(base: &str, params: &[(String, String)]) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in params {
        q.append_pair(k, v);
    }
    format!("{base}?{}", q.finish())
}

/// English Wikipedia's API (action=query unless another is named).
pub fn wikipedia(params: &[(&str, &str)], ttl: i64) -> Result<Value, String> {
    let url = url_of(WIKIPEDIA, &with_format(params));
    cached(&format!("wp:{url}"), ttl, || call(&url, Body::None, "application/json"))
}

/// Wikidata's API (action=query unless another is named).
pub fn wikidata(params: &[(&str, &str)], ttl: i64) -> Result<Value, String> {
    let url = url_of(WIKIDATA, &with_format(params));
    cached(&format!("wd:{url}"), ttl, || call(&url, Body::None, "application/json"))
}

/// A question for the Wikidata Query Service: its rows.
pub fn query(sparql: &str, ttl: i64) -> Result<Vec<Value>, String> {
    let key = {
        let mut h = Sha256::new();
        h.update(sparql.as_bytes());
        format!("sparql:{}", h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect::<String>())
    };
    let v = cached(&key, ttl, || {
        let v = call(QUERY, Body::Form(&[("query", sparql)]), "application/sparql-results+json")?;
        Ok(v.pointer("/results/bindings").cloned().unwrap_or(Value::Array(Vec::new())))
    })?;
    Ok(v.as_array().cloned().unwrap_or_default())
}

/// Any other Wikimedia address that answers JSON (the page-view counts).
pub fn rest(url: &str, ttl: i64) -> Result<Value, String> {
    cached(&format!("rest:{url}"), ttl, || call(url, Body::None, "application/json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_who_it_is() {
        let ua = user_agent();
        assert!(ua.starts_with("Tubcal/"));
        assert!(ua.contains("(https://github.com/Shio-T0/Tubcal)"));
    }

    #[test]
    fn every_call_asks_for_json() {
        let p = with_format(&[("list", "search"), ("srsearch", "x"), ("empty", "")]);
        assert!(p.contains(&("action".into(), "query".into())));
        assert!(p.contains(&("formatversion".into(), "2".into())));
        assert!(!p.iter().any(|(k, _)| k == "empty"));
        let p = with_format(&[("action", "wbgetentities")]);
        assert_eq!(p.iter().filter(|(k, _)| k == "action").count(), 1);
    }
}

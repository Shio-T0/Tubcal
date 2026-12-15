//! TMDB, read by the app itself: every film, person, studio and collection the
//! room shows, and your account's watchlist, ratings, favourites and lists.
//!
//! Your own key does the reading (an API Read Access Token, sent as a bearer
//! token, or an older v3 key, sent as `api_key`). Your account is a session
//! TMDB hands out once you've approved a request token in the browser.
//!
//! Answers are kept on disk (`films/` in the cache folder) for as long as each
//! call says; when TMDB can't be reached, an older copy is used instead of
//! nothing. Writes (watchlist, rating, favourite) are never kept.

use crate::local::cache_dir;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const IMAGES: &str = "https://image.tmdb.org/t/p/";

/// Kept answers: a day, a week, a month.
pub const HOUR: i64 = 3600;
pub const DAY: i64 = 86400;
pub const WEEK: i64 = 7 * DAY;
pub const MONTH: i64 = 30 * DAY;

/// What the calls need to know: the key, the account and the language.
#[derive(Clone, Default, Debug)]
pub struct Keys {
    pub token: String,
    pub session: String,
    pub account: i64,
    pub language: String,
}

static KEYS: Mutex<Option<Keys>> = Mutex::new(None);

pub fn set_keys(k: Keys) {
    *KEYS.lock().unwrap() = Some(k);
}

pub fn keys() -> Keys {
    KEYS.lock().unwrap().clone().unwrap_or_default()
}

pub fn has_key() -> bool {
    !keys().token.trim().is_empty()
}

pub fn signed_in() -> bool {
    let k = keys();
    !k.session.is_empty() && k.account > 0
}

fn base() -> String {
    // a debug build can be pointed at a stand-in, to try pages without a key
    #[cfg(debug_assertions)]
    if let Ok(b) = std::env::var("TUBCAL_TMDB_BASE") {
        if !b.is_empty() {
            return b.trim_end_matches('/').to_string();
        }
    }
    "https://api.themoviedb.org/3".into()
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(concat!("Tubcal/", env!("CARGO_PKG_VERSION")))
            .accept("application/json")
            .build()
            .into()
    })
}

/// A v4 read token is a JWT; anything else is taken for a v3 key.
fn bearer(token: &str) -> bool {
    token.starts_with("eyJ") && token.len() > 60
}

fn url_for(path: &str, params: &[(String, String)], k: &Keys, account: bool) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    if !bearer(&k.token) {
        q.append_pair("api_key", k.token.trim());
    }
    for (name, v) in params {
        if !v.is_empty() {
            q.append_pair(name, v);
        }
    }
    if account && !k.session.is_empty() {
        q.append_pair("session_id", &k.session);
    }
    let qs = q.finish();
    if qs.is_empty() { format!("{}{path}", base()) } else { format!("{}{path}?{qs}", base()) }
}

/// The sentence for what went wrong, fit to show.
fn words(status: u16, body: &Value) -> String {
    let said = body.get("status_message").and_then(Value::as_str).unwrap_or("");
    match status {
        401 => {
            if keys().token.trim().is_empty() {
                "Films needs your TMDB key: add it in Settings → Films.".into()
            } else if said.to_lowercase().contains("session") {
                "TMDB has ended your session. Sign in again in Settings → Films.".into()
            } else {
                "TMDB didn't accept the key. Check it in Settings → Films.".into()
            }
        }
        404 => "TMDB doesn't know this one.".into(),
        429 => "TMDB asks for a pause. Try again in a few seconds.".into(),
        s if s >= 500 => "TMDB isn't answering properly just now.".into(),
        _ if !said.is_empty() => format!("TMDB said: {said}"),
        s => format!("TMDB answered {s}."),
    }
}

fn call(method: &str, url: &str, body: Option<&Value>) -> Result<Value, String> {
    let k = keys();
    let auth = if bearer(&k.token) { Some(format!("Bearer {}", k.token.trim())) } else { None };
    let a = agent();
    let resp = match (method, body) {
        ("POST", Some(b)) => {
            let mut r = a.post(url).header("Content-Type", "application/json;charset=utf-8");
            if let Some(h) = &auth {
                r = r.header("Authorization", h);
            }
            r.send_json(b)
        }
        ("DELETE", b) => {
            let mut r = a.delete(url).force_send_body();
            if let Some(h) = &auth {
                r = r.header("Authorization", h);
            }
            r.header("Content-Type", "application/json;charset=utf-8").send_json(b.cloned().unwrap_or(json!({})))
        }
        _ => {
            let mut r = a.get(url);
            if let Some(h) = &auth {
                r = r.header("Authorization", h);
            }
            r.call()
        }
    };
    let mut resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Timeout(_)) => return Err("TMDB took too long to answer.".into()),
        Err(ureq::Error::HostNotFound) => return Err("TMDB can't be reached: is this computer online?".into()),
        Err(_) => return Err("TMDB didn't answer.".into()),
    };
    let status = resp.status().as_u16();
    let v: Value = resp.body_mut().with_config().limit(24 * 1024 * 1024).read_json().unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        // a write that TMDB refused says so in a 2xx with success: false
        if v.get("success").and_then(Value::as_bool) == Some(false) {
            return Err(words(status, &v));
        }
        Ok(v)
    } else {
        Err(words(status, &v))
    }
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
    if m.len() > 600 {
        m.clear();
    }
    m.insert(key.to_string(), (at, body.clone()));
}

fn keep(key: &str, body: &Value) {
    let at = crate::fmt::now();
    remember(key, at, body);
    let path = disk_path(key);
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
            }
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, serde_json::to_vec(&json!({ "at": at, "body": body })).unwrap_or_default()).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// Forget what's kept: everything (`""`), or calls whose path starts so. Only
/// the memory copies go; the disk copies stay as the fallback, but are read as
/// out of date.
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

static EXPIRED: Mutex<Vec<(String, i64)>> = Mutex::new(Vec::new());

fn expired_since(key: &str, at: i64) -> bool {
    EXPIRED.lock().unwrap().iter().any(|(p, when)| key.starts_with(p.as_str()) && at <= *when)
}

/// The params every read carries: the language, and the region where it matters.
fn with_common(params: &[(&str, &str)]) -> Vec<(String, String)> {
    let k = keys();
    let mut out: Vec<(String, String)> = params.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
    if !params.iter().any(|(n, _)| *n == "language") {
        out.push(("language".into(), if k.language.is_empty() { "en-US".into() } else { k.language.clone() }));
    }
    out
}

/// A read, kept for `ttl` seconds. When TMDB can't be reached, a copy of any
/// age is better than nothing.
pub fn get(path: &str, params: &[(&str, &str)], ttl: i64) -> Result<Value, String> {
    let k = keys();
    if k.token.trim().is_empty() {
        return Err("Films needs your TMDB key: add it in Settings → Films.".into());
    }
    let all = with_common(params);
    let key = format!("{path}?{}", all.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("&"));
    let old = kept(&key);
    if let Some((at, body)) = &old {
        if crate::fmt::now() - at < ttl && !expired_since(&key, *at) {
            return Ok(body.clone());
        }
    }
    match call("GET", &url_for(path, &all, &k, false), None) {
        Ok(v) => {
            keep(&key, &v);
            Ok(v)
        }
        Err(e) => match old {
            Some((_, body)) => Ok(body),
            None => Err(e),
        },
    }
}

/// Something not from TMDB (the Internet Archive's lists), kept the same way.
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

/// A read about your account: never kept, always fresh.
pub fn mine(path: &str, params: &[(&str, &str)]) -> Result<Value, String> {
    let k = keys();
    if k.session.is_empty() {
        return Err("You aren't signed in to TMDB.".into());
    }
    let all = with_common(params);
    call("GET", &url_for(path, &all, &k, true), None)
}

/// A write to your account.
pub fn send(method: &str, path: &str, body: &Value) -> Result<Value, String> {
    let k = keys();
    if k.session.is_empty() {
        return Err("Sign in to TMDB first, in Settings → Films.".into());
    }
    call(method, &url_for(path, &[], &k, true), Some(body))
}

// ── signing in ──────────────────────────────────────────────────────────────

/// Step one: a request token, and the page where you approve it.
pub fn request_token() -> Result<(String, String), String> {
    let k = keys();
    let v = call("GET", &url_for("/authentication/token/new", &[], &k, false), None)?;
    let token = v.get("request_token").and_then(Value::as_str).unwrap_or("").to_string();
    if token.is_empty() {
        return Err("TMDB gave no token to approve.".into());
    }
    Ok((token.clone(), format!("https://www.themoviedb.org/authenticate/{token}")))
}

/// Step two, asked again until you've approved it: Ok(None) while it waits.
pub fn session_for(request_token: &str) -> Result<Option<String>, String> {
    let k = keys();
    let url = url_for("/authentication/session/new", &[], &k, false);
    match call("POST", &url, Some(&json!({ "request_token": request_token }))) {
        Ok(v) => Ok(v.get("session_id").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty())),
        // not approved yet answers 401
        Err(e) if e.contains("didn't accept") || e.contains("ended your session") || e.contains("TMDB said") => Ok(None),
        Err(e) => Err(e),
    }
}

/// The account a session belongs to.
pub fn account(session: &str) -> Result<Value, String> {
    let mut k = keys();
    k.session = session.to_string();
    call("GET", &url_for("/account", &[], &k, true), None)
}

pub fn end_session(session: &str) {
    let k = keys();
    let url = url_for("/authentication/session", &[], &k, false);
    let _ = call("DELETE", &url, Some(&json!({ "session_id": session })));
}

/// Is the key good? (One small read, not kept.)
pub fn check_key(token: &str) -> Result<(), String> {
    let mut k = keys();
    k.token = token.to_string();
    let url = url_for("/configuration", &[], &k, false);
    let auth = if bearer(token) { Some(format!("Bearer {}", token.trim())) } else { None };
    let mut r = agent().get(&url);
    if let Some(h) = &auth {
        r = r.header("Authorization", h);
    }
    match r.call() {
        Ok(mut resp) => {
            let status = resp.status().as_u16();
            if status == 200 {
                return Ok(());
            }
            let v: Value = resp.body_mut().read_json().unwrap_or(Value::Null);
            if status == 401 {
                Err("TMDB didn't accept that key.".into())
            } else {
                Err(words(status, &v))
            }
        }
        Err(_) => Err("TMDB didn't answer. Is this computer online?".into()),
    }
}

/// A picture's address at one of TMDB's sizes ("w342", "w780", "original").
/// A path that's already an address is used as it is.
pub fn image(path: &str, size: &str) -> String {
    if path.is_empty() {
        String::new()
    } else if path.starts_with("http") {
        path.to_string()
    } else {
        format!("{IMAGES}{size}{path}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_tell_bearer_from_v3() {
        assert!(bearer("eyJhbGciOiJIUzI1NiJ9.eyJhdWQiOiIxMjM0NTY3ODkwYWJjZGVmIiwic3ViIjoiNjAwMCJ9.abcdefghijk"));
        assert!(!bearer("0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn images_are_built_from_paths() {
        assert_eq!(image("/abc.jpg", "w342"), "https://image.tmdb.org/t/p/w342/abc.jpg");
        assert_eq!(image("https://archive.org/services/img/x", "w342"), "https://archive.org/services/img/x");
        assert_eq!(image("", "w342"), "");
    }
}

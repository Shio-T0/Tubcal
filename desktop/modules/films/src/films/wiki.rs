//! Wikidata, asked by the app itself for two things: a film's number there from
//! its IMDb number (and back), and its record, which says whether the film may be
//! shown freely (`free`).
//!
//! Each request says it's Tubcal's. An answer that was kept is used when a new
//! one can't be had.

use super::kept::cached;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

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

// ── one request ─────────────────────────────────────────────────────────────

enum Body<'a> {
    None,
    Form(&'a [(&'a str, &'a str)]),
}

fn call(url: &str, body: Body, accept: &str) -> Result<Value, String> {
    #[cfg(test)]
    if std::env::var_os("TUBCAL_TEST_FILM_PROFILE").is_some() {
        return Err("Offline film test profile.".into());
    }
    let a = agent();
    let resp = match body {
        Body::None => a.get(url).header("Accept", accept).call(),
        Body::Form(pairs) => a.post(url).header("Accept", accept).send_form(pairs.iter().copied()),
    };
    let mut resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Timeout(_)) => return Err("Wikidata took too long to answer.".into()),
        Err(_) => return Err("Wikidata didn’t answer.".into()),
    };
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Wikidata answered {status}."));
    }
    let v: Value = resp.body_mut().with_config().limit(32 * 1024 * 1024).read_json().map_err(|_| "Wikidata sent something unreadable.")?;
    // it says what went wrong in a 200
    if v.get("error").is_some() {
        return Err("Wikidata couldn’t answer.".into());
    }
    Ok(v)
}

// ── the two doors ───────────────────────────────────────────────────────────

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

/// Wikidata's API (action=query unless another is named).
pub fn wikidata(params: &[(&str, &str)], ttl: i64) -> Result<Value, String> {
    let url = url_of(WIKIDATA, &with_format(params));
    cached(&format!("wd:{url}"), ttl, || call(&url, Body::None, "application/json"))
}

/// A question for the Wikidata Query Service: its rows.
pub fn query(sparql: &str, ttl: i64) -> Result<Vec<Value>, String> {
    let v = cached(&format!("sparql:{sparql}"), ttl, || {
        let v = call(QUERY, Body::Form(&[("query", sparql)]), "application/sparql-results+json")?;
        Ok(v.pointer("/results/bindings").cloned().unwrap_or(Value::Array(Vec::new())))
    })?;
    Ok(v.as_array().cloned().unwrap_or_default())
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

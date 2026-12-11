//! The app's one way out: the local Tubcal server on 127.0.0.1.
//!
//! Every request goes to this machine and nowhere else (pictures come through the
//! server's `/api/img`, videos through its HLS endpoints), so the app never talks
//! to the internet by itself; the one exception is the Windows install's updater
//! (update.rs). Proxy variables are ignored for the same reason.
//! Answers come wrapped `{ok, data}` / `{ok, error}`; `data` or the error's words
//! come back here.

use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

pub type Res<T> = Result<T, String>;

pub struct Api {
    base: String,
    agent: ureq::Agent,
}

static API: OnceLock<Api> = OnceLock::new();

pub fn init(port: u16) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .timeout_connect(Some(Duration::from_millis(800)))
        .timeout_global(Some(Duration::from_secs(25)))
        .user_agent("tubcal-desktop")
        .build()
        .into();
    let _ = API.set(Api { base: format!("http://127.0.0.1:{port}"), agent });
}

pub fn api() -> &'static Api {
    API.get().expect("api::init runs first")
}

/// One path segment: item ids carry ':', '/', '#'.
pub fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `?a=1&b=2`, values encoded.
pub fn query(pairs: &[(&str, &str)]) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        q.append_pair(k, v);
    }
    let s = q.finish();
    if s.is_empty() { s } else { format!("?{s}") }
}

impl Api {
    /// An absolute address for a server path (mpv needs these).
    pub fn url(&self, path: &str) -> String {
        let p = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        format!("{}{}", self.base, p)
    }

    fn full(&self, path: &str) -> String {
        if path.starts_with("/api/") {
            self.url(path)
        } else {
            self.url(&format!("/api{}", if path.starts_with('/') { path.to_string() } else { format!("/{path}") }))
        }
    }

    fn unwrap(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Res<Value> {
        let mut resp = match resp {
            Ok(r) => r,
            Err(ureq::Error::Timeout(_)) => return Err("The Tubcal server took too long to answer.".into()),
            Err(_) => return Err("The Tubcal server isn't answering.".into()),
        };
        let status = resp.status().as_u16();
        let body: Value = match resp.body_mut().with_config().limit(64 * 1024 * 1024).read_json() {
            Ok(v) => v,
            Err(_) => return Err(format!("The server answered {status} without data.")),
        };
        if body.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(body.get("data").cloned().unwrap_or(Value::Null))
        } else {
            Err(body
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("The server answered {status}.")))
        }
    }

    pub fn get(&self, path: &str) -> Res<Value> {
        Self::unwrap(self.agent.get(&self.full(path)).call())
    }

    pub fn get_slow(&self, path: &str, secs: u64) -> Res<Value> {
        Self::unwrap(
            self.agent
                .get(&self.full(path))
                .config()
                .timeout_global(Some(Duration::from_secs(secs)))
                .build()
                .call(),
        )
    }

    pub fn post(&self, path: &str, body: &Value) -> Res<Value> {
        Self::unwrap(self.agent.post(&self.full(path)).send_json(body))
    }

    pub fn post_slow(&self, path: &str, body: &Value, secs: u64) -> Res<Value> {
        Self::unwrap(
            self.agent
                .post(&self.full(path))
                .config()
                .timeout_global(Some(Duration::from_secs(secs)))
                .build()
                .send_json(body),
        )
    }

    pub fn put(&self, path: &str, body: &Value) -> Res<Value> {
        Self::unwrap(self.agent.put(&self.full(path)).send_json(body))
    }

    pub fn patch(&self, path: &str, body: &Value) -> Res<Value> {
        Self::unwrap(self.agent.patch(&self.full(path)).send_json(body))
    }

    pub fn delete(&self, path: &str) -> Res<Value> {
        Self::unwrap(self.agent.delete(&self.full(path)).call())
    }

    /// A raw answer (a picture from /api/img).
    pub fn bytes(&self, path: &str) -> Res<Vec<u8>> {
        let resp = self
            .agent
            .get(&self.full(path))
            .config()
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .call();
        let mut resp = resp.map_err(|_| "The Tubcal server isn't answering.".to_string())?;
        if resp.status().as_u16() != 200 {
            return Err(format!("The server answered {}.", resp.status().as_u16()));
        }
        resp.body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())
    }

    pub fn health(&self) -> Option<Value> {
        Self::unwrap(
            self.agent
                .get(&self.full("/health"))
                .config()
                .timeout_global(Some(Duration::from_millis(1500)))
                .build()
                .call(),
        )
        .ok()
    }
}

// ── reading the JSON the server sends ───────────────────────────────────────

pub trait Get {
    fn s(&self, key: &str) -> &str;
    fn f(&self, key: &str) -> Option<f64>;
    fn i(&self, key: &str) -> Option<i64>;
    fn b(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> &[Value];
    fn at(&self, key: &str) -> &Value;
}

static NULL: Value = Value::Null;

impl Get for Value {
    fn s(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }
    fn f(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
    }
    fn i(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
    }
    fn b(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }
    fn list(&self, key: &str) -> &[Value] {
        self.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }
    fn at(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&NULL)
    }
}

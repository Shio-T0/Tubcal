//! Signing in to Outlook, Hotmail and Microsoft 365: Microsoft turned
//! passwords off for IMAP, so the app signs in through the browser (OAuth
//! with PKCE, answered on a port of this computer) and keeps the refresh
//! token where it keeps passwords.
//!
//! Microsoft wants every program to be registered: you register Tubcal
//! once, for free, as an app of your own, and give its client ID. Nothing
//! goes through anyone else.

use super::account::Account;
use super::net::{MailError, Trouble};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const AUTHORIZE: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const TOKEN: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";
pub const SCOPES: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access";

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .https_only(true)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(format!("Tubcal/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

fn tokens() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static T: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

pub fn random(n: usize) -> Result<Vec<u8>, MailError> {
    let mut b = vec![0u8; n];
    let p = rustls::crypto::aws_lc_rs::default_provider();
    p.secure_random.fill(&mut b).map_err(|_| MailError::new(Trouble::SignIn, "Secure randomness is unavailable. Try again later."))?;
    Ok(b)
}

fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// The token for IMAP and SMTP, fresh from the refresh token when the
/// last one has run out.
pub fn access_token(a: &Account) -> Result<String, MailError> {
    if let Some((t, until)) = tokens().lock().unwrap().get(&a.id) {
        if *until > Instant::now() + Duration::from_secs(60) {
            return Ok(t.clone());
        }
    }
    let Some(refresh) = super::secret::get(&a.id, "refresh") else {
        return Err(MailError::new(Trouble::SignIn, "Sign in to Outlook from Settings → Mail."));
    };
    if a.client_id.trim().is_empty() {
        return Err(MailError::new(Trouble::SignIn, "This Outlook account needs its client ID: see Settings → Mail."));
    }
    let resp = agent().post(TOKEN).send_form([
        ("client_id", a.client_id.trim()),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.as_str()),
        ("scope", SCOPES),
    ]);
    take(a, resp)
}

fn take(a: &Account, resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<String, MailError> {
    let mut resp = resp.map_err(|_| MailError::network("Microsoft's sign-in can't be reached: is there a connection?"))?;
    let status = resp.status().as_u16();
    let v: serde_json::Value = resp.body_mut().with_config().limit(1024 * 1024).read_json().unwrap_or(serde_json::Value::Null);
    if status != 200 {
        let code = v.get("error").and_then(|x| x.as_str()).unwrap_or("");
        let said = v.get("error_description").and_then(|x| x.as_str()).unwrap_or("").lines().next().unwrap_or("").to_string();
        if code == "invalid_grant" || code == "interaction_required" {
            return Err(MailError::new(Trouble::SignIn, "Microsoft wants you to sign in again: Settings → Mail → Sign in."));
        }
        if code == "invalid_client" || code == "unauthorized_client" {
            return Err(MailError::new(Trouble::SignIn, format!("Microsoft doesn't accept this client ID ({}). Check the app registration's steps in Settings → Mail.", super::imap::short(&said))));
        }
        return Err(MailError::server(format!("Microsoft's sign-in said no: {}", super::imap::short(if said.is_empty() { code } else { &said }))));
    }
    let token = v.get("access_token").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if token.is_empty() {
        return Err(MailError::server("Microsoft's sign-in gave no token."));
    }
    let secs = v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(3600);
    if let Some(r) = v.get("refresh_token").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        super::secret::set(&a.id, "refresh", r).map_err(|e| MailError::new(Trouble::SignIn, e))?;
    }
    let until = Instant::now().checked_add(Duration::from_secs(secs)).ok_or_else(|| MailError::server("Invalid token lifetime."))?;
    tokens().lock().unwrap().insert(a.id.clone(), (token.clone(), until));
    Ok(token)
}

pub fn forget(id: &str) {
    tokens().lock().unwrap().remove(id);
}

/// Accept only the callback for this login. The browser may split its
/// request across reads or make unrelated requests on the loopback port.
fn callback(input: impl Read, port: u16, state: &str) -> Option<HashMap<String, String>> {
    let mut reader = BufReader::new(input.take(32 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let query = parts.next()?.strip_prefix("/?")?;
    if query.contains('#') || !matches!(parts.next()?, "HTTP/1.1" | "HTTP/1.0") || parts.next().is_some() {
        return None;
    }
    let mut params = HashMap::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if params.insert(key.into_owned(), value.into_owned()).is_some() {
            return None;
        }
    }
    if params.get("state")? != state || params.contains_key("code") == params.contains_key("error")
        || params.get("code").is_some_and(String::is_empty) {
        return None;
    }
    let mut host = false;
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            return host.then_some(params);
        }
        let (key, value) = line.split_once(':')?;
        if key.eq_ignore_ascii_case("host") {
            if host || !value.trim().eq_ignore_ascii_case(&format!("localhost:{port}")) {
                return None;
            }
            host = true;
        }
    }
}

#[test]
fn callback_matches_the_pending_sign_in() {
    let read = |path: &str, host: &str| {
        let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        callback(request.as_bytes(), 8123, "pending")
    };
    let host = "localhost:8123";
    let valid = "/?state=pending&code=ok";
    assert_eq!(read(valid, host).unwrap()["code"], "ok");
    assert!(read("/?state=pending&error=cancelled", host).is_some());
    assert!(read(valid, "localhost:4123").is_none());
    assert!(read("/?state=other&code=ok", host).is_none());
    assert!(read("/?state=pending&code=a&code=b", host).is_none());
    assert!(read("/favicon.ico?state=pending&code=a", host).is_none());
}

const DONE_PAGE: &str = "<!DOCTYPE html><html><head><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Tubcal</title><style>body{font:16px/1.5 sans-serif;padding:0 24px;background:#1d1b19;color:#e8e2d9;display:grid;place-items:center;height:90vh;margin:0}</style></head><body><p>Signed in. You can close this tab and go back to Tubcal.</p></body></html>";
const FAIL_PAGE: &str = "<!DOCTYPE html><html><head><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Tubcal</title><style>body{font:16px/1.5 sans-serif;padding:0 24px;background:#1d1b19;color:#e8e2d9;display:grid;place-items:center;height:90vh;margin:0}</style></head><body><p>The sign-in didn't finish. Go back to Tubcal and try again.</p></body></html>";

/// Opens Microsoft's sign-in in the browser and waits (up to five
/// minutes) for it to come back to this computer. Blocks: run it off the
/// interface thread.
pub fn sign_in(a: &Account) -> Result<(), MailError> {
    if a.client_id.trim().is_empty() {
        return Err(MailError::new(Trouble::SignIn, "Give the client ID of your app registration first."));
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| MailError::network(format!("No port free for the sign-in to come back to ({e}).")))?;
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let redirect = format!("http://localhost:{port}");
    let verifier = b64url(&random(48)?);
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    let state = b64url(&random(18)?);
    let mut url = url::Url::parse(AUTHORIZE).unwrap();
    url.query_pairs_mut()
        .append_pair("client_id", a.client_id.trim())
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect)
        .append_pair("response_mode", "query")
        .append_pair("scope", SCOPES)
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("login_hint", &a.address)
        .append_pair("prompt", "select_account");
    let shown = url.to_string();
    #[cfg(phone)]
    super::open_web(&shown);
    #[cfg(not(phone))]
    slint::invoke_from_event_loop(move || crate::actions::open_web(&shown)).ok();

    listener.set_nonblocking(true).ok();
    let until = Instant::now() + Duration::from_secs(300);
    let code = loop {
        if Instant::now() > until {
            return Err(MailError::network("The sign-in took too long. Try again."));
        }
        let (mut sock, _) = match listener.accept() {
            Ok(x) => x,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            Err(e) => return Err(MailError::network(format!("The sign-in couldn't come back ({e})."))),
        };
        sock.set_nonblocking(false).ok();
        sock.set_read_timeout(Some(Duration::from_secs(10))).ok();
        let Some(q) = callback(&mut sock, port, &state) else {
            // a favicon, or anything that isn't the answer
            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            continue;
        };
        let good = q.contains_key("code");
        let page = if good { DONE_PAGE } else { FAIL_PAGE };
        let _ = sock.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            )
            .as_bytes(),
        );
        if let Some(e) = q.get("error") {
            let said = q.get("error_description").cloned().unwrap_or_default();
            return Err(MailError::new(Trouble::SignIn, format!("Microsoft said no: {}", super::imap::short(if said.is_empty() { e } else { &said }))));
        }
        match q.get("code") {
            Some(c) => break c.clone(),
            None => continue,
        }
    };
    let resp = agent().post(TOKEN).send_form([
        ("client_id", a.client_id.trim()),
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("code_verifier", verifier.as_str()),
        ("scope", SCOPES),
    ]);
    take(a, resp).map(|_| ())
}

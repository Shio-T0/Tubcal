//! Signing in through the browser (OAuth 2 with PKCE, answered on a port of this
//! computer): Google, Microsoft and Notion. The refresh token is kept where
//! passwords are (core/src/secrets.rs); the other lives in memory for its hour.

use super::net::{Auth, Res, Trouble, away, place, said, send};
use super::store::{Account, Kind};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const SECRETS: crate::secrets::Drawer = crate::secrets::Drawer { room: "calendar" };
/// Everything an account can have there.
pub const WHATS: [&str; 3] = ["password", "refresh", "client"];

/// One registration for everybody, when the build has one. Until then each person
/// registers Tubcal with Google themselves and gives the ID in Settings.
const GOOGLE_ID: Option<&str> = option_env!("TUBCAL_GOOGLE_CLIENT_ID");
const GOOGLE_SECRET: Option<&str> = option_env!("TUBCAL_GOOGLE_CLIENT_SECRET");

pub fn google_shared() -> bool {
    GOOGLE_ID.is_some_and(|s| !s.is_empty())
}

struct Way {
    who: &'static str,
    authorize: String,
    token: String,
    scopes: &'static str,
    /// What the browser comes back to: the registrations differ in how it's called.
    host: &'static str,
    extra: Vec<(&'static str, String)>,
}

fn way(kind: Kind) -> Way {
    match kind {
        Kind::Google | Kind::Caldav => Way {
            who: "Google",
            authorize: format!("{}/o/oauth2/v2/auth", place("TUBCAL_GOOGLE_AT", "https://accounts.google.com")),
            token: format!("{}/token", place("TUBCAL_GOOGLE_AT", "https://oauth2.googleapis.com")),
            scopes: "https://www.googleapis.com/auth/calendar",
            host: "127.0.0.1",
            // without it a second sign-in gives no refresh token
            extra: vec![("access_type", "offline".into()), ("prompt", "consent".into())],
        },
        Kind::Outlook => Way {
            who: "Microsoft",
            authorize: format!("{}/common/oauth2/v2.0/authorize", place("TUBCAL_GRAPH_AT", "https://login.microsoftonline.com")),
            token: format!("{}/common/oauth2/v2.0/token", place("TUBCAL_GRAPH_AT", "https://login.microsoftonline.com")),
            scopes: "https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/User.Read offline_access",
            host: "localhost",
            extra: vec![("response_mode", "query".into()), ("prompt", "select_account".into())],
        },
        Kind::Notion => {
            let at = place("TUBCAL_NOTION_AT", "https://mcp.notion.com");
            Way { who: "Notion", authorize: format!("{at}/authorize"), token: format!("{at}/token"), scopes: "", host: "127.0.0.1", extra: vec![("resource", format!("{at}/mcp")), ("prompt", "consent".into())] }
        }
    }
}

fn client(a: &Account) -> (String, String) {
    if a.kind == Kind::Google && a.client.trim().is_empty() {
        return (GOOGLE_ID.unwrap_or("").into(), GOOGLE_SECRET.unwrap_or("").into());
    }
    // what Google calls a secret isn't one in a program on your computer, but it asks for it
    let secret = if a.kind == Kind::Google { SECRETS.get(&a.id, "client").unwrap_or_default() } else { String::new() };
    (a.client.trim().to_string(), secret)
}

/// The ID and the secret out of the file Google lets you download, or as typed.
pub fn read_client(text: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let o = v.get("installed").or_else(|| v.get("web")).unwrap_or(&v);
    let id = o["client_id"].as_str()?.trim().to_string();
    Some((id, o["client_secret"].as_str().unwrap_or("").trim().to_string()))
}

type Kept = Arc<Mutex<Option<(String, Instant)>>>;

/// One lock an account: two threads that both refresh would use a refresh token
/// twice, and Notion takes the whole sign-in back for that.
fn slot(id: &str) -> Kept {
    static T: OnceLock<Mutex<HashMap<String, Kept>>> = OnceLock::new();
    T.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(id.to_string()).or_default().clone()
}

pub fn forget(id: &str) {
    *slot(id).lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// The token for a request, a fresh one when the last has run out.
pub fn access(a: &Account) -> Res<String> {
    let slot = slot(&a.id);
    let mut kept = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((t, until)) = &*kept
        && *until > Instant::now() + Duration::from_secs(60)
    {
        return Ok(t.clone());
    }
    let w = way(a.kind);
    let Some(refresh) = SECRETS.get(&a.id, "refresh") else {
        return Err(Trouble::SignIn(format!("Sign in to {} again.", w.who)));
    };
    let (id, secret) = client(a);
    let mut form = vec![("client_id", id), ("grant_type", "refresh_token".into()), ("refresh_token", refresh)];
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }
    if a.kind == Kind::Outlook {
        form.push(("scope", w.scopes.into()));
    }
    form.extend(w.extra.iter().filter(|(k, _)| *k == "resource").map(|(k, v)| (*k, v.clone())));
    let (t, until) = ask(a, &w, &form)?;
    *kept = Some((t.clone(), until));
    Ok(t)
}

fn form(pairs: &[(&str, String)]) -> Vec<u8> {
    let mut f = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        f.append_pair(k, v);
    }
    f.finish().into_bytes()
}

fn ask(a: &Account, w: &Way, pairs: &[(&str, String)]) -> Res<(String, Instant)> {
    let got = send("POST", &w.token, &Auth::None, &[("Content-Type", "application/x-www-form-urlencoded"), ("Accept", "application/json")], &form(pairs))?;
    let v = got.json();
    if !got.ok() {
        let code = v["error"].as_str().unwrap_or("");
        let words = said(&got);
        return Err(match code {
            "invalid_grant" | "interaction_required" => Trouble::SignIn(format!("Sign in to {} again.", w.who)),
            "invalid_client" | "unauthorized_client" => Trouble::SignIn(format!("{} doesn't accept this client ID. Check it in Settings → Calendar.", w.who)),
            _ if got.status >= 500 || got.status == 429 => away(format!("{} is having trouble ({}).", w.who, got.status)),
            _ => Trouble::SignIn(format!("{} refused the sign-in: {}", w.who, if words.is_empty() { code } else { &words })),
        });
    }
    let token = v["access_token"].as_str().unwrap_or("").to_string();
    if token.is_empty() {
        return Err(away(format!("{}'s sign-in gave nothing back.", w.who)));
    }
    if let Some(r) = v["refresh_token"].as_str().filter(|s| !s.is_empty()) {
        SECRETS.set(&a.id, "refresh", r).map_err(Trouble::SignIn)?;
    }
    let secs = v["expires_in"].as_u64().unwrap_or(3600).min(90 * 86_400);
    Ok((token, Instant::now() + Duration::from_secs(secs)))
}

pub fn random(n: usize) -> Res<Vec<u8>> {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).map_err(|_| away("Secure randomness isn't available. Try again later."))?;
    Ok(b)
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

static PENDING: Mutex<u64> = Mutex::new(0);

/// Another sign-in begins, or this one isn't wanted any more.
pub fn give_up() {
    *PENDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
}

/// Opens the sign-in in the browser and waits up to five minutes for it to come back.
/// Off the interface thread. `a.client` is filled in when the service gives one.
pub fn sign_in(a: &mut Account) -> Res<()> {
    give_up();
    let mine = *PENDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let w = way(a.kind);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| away("The sign-in couldn't start: there's no free port."))?;
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let redirect = format!("http://{}:{port}", w.host);
    if a.kind == Kind::Notion {
        a.client = register(&redirect)?;
    }
    let (id, secret) = client(a);
    if id.is_empty() {
        return Err(Trouble::SignIn("Give the client ID first.".into()));
    }
    let verifier = b64(&random(48)?);
    let state = b64(&random(18)?);
    let mut url = url::Url::parse(&w.authorize).map_err(|_| away("The sign-in has no address."))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", &id).append_pair("response_type", "code").append_pair("redirect_uri", &redirect).append_pair("state", &state);
        q.append_pair("code_challenge", &b64(&Sha256::digest(verifier.as_bytes()))).append_pair("code_challenge_method", "S256");
        if !w.scopes.is_empty() {
            q.append_pair("scope", w.scopes);
        }
        for (k, v) in &w.extra {
            q.append_pair(k, v);
        }
        if !a.login.is_empty() && a.kind != Kind::Notion {
            q.append_pair("login_hint", &a.login);
        }
    }
    show(url.to_string());
    let code = wait(&listener, port, w.host, &state, w.who, mine)?;
    let mut form = vec![("client_id", id), ("grant_type", "authorization_code".into()), ("code", code), ("redirect_uri", redirect), ("code_verifier", verifier)];
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }
    if a.kind == Kind::Outlook {
        form.push(("scope", w.scopes.into()));
    }
    form.extend(w.extra.iter().filter(|(k, _)| *k == "resource").map(|(k, v)| (*k, v.clone())));
    let got = ask(a, &w, &form)?;
    *slot(&a.id).lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(got);
    Ok(())
}

fn show(url: String) {
    #[cfg(debug_assertions)]
    if crate::driven() {
        eprintln!("sign in at {url}");
        return;
    }
    let _ = slint::invoke_from_event_loop(move || crate::actions::open_web(&url));
}

/// Notion takes any program that introduces itself.
fn register(redirect: &str) -> Res<String> {
    let at = place("TUBCAL_NOTION_AT", "https://mcp.notion.com");
    let body = serde_json::json!({
        "client_name": "Tubcal", "redirect_uris": [redirect], "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"], "token_endpoint_auth_method": "none",
    });
    let got = send("POST", &format!("{at}/register"), &Auth::None, &[("Content-Type", "application/json")], body.to_string().as_bytes())?;
    let id = got.json()["client_id"].as_str().unwrap_or("").to_string();
    if !got.ok() || id.is_empty() {
        return Err(away(format!("Notion couldn't start the sign-in ({}). {}", got.status, said(&got))));
    }
    Ok(id)
}

fn wait(listener: &TcpListener, port: u16, host: &str, state: &str, who: &str, mine: u64) -> Res<String> {
    let _ = listener.set_nonblocking(true);
    let until = Instant::now() + Duration::from_secs(300);
    loop {
        if Instant::now() > until {
            return Err(Trouble::SignIn("The sign-in took too long. Try again.".into()));
        }
        if *PENDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner) != mine {
            return Err(Trouble::SignIn(String::new()));
        }
        let mut sock = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }
            Err(_) => return Err(away("The sign-in couldn't finish. Try again.")),
        };
        let _ = sock.set_nonblocking(false);
        let _ = sock.set_read_timeout(Some(Duration::from_secs(10)));
        let Some(q) = callback(&mut sock, port, host, state) else {
            // a favicon, or anything that isn't the answer
            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            continue;
        };
        let words = if q.contains_key("code") { "Signed in. You can close this tab and go back to Tubcal." } else { "The sign-in didn't finish. Go back to Tubcal and try again." };
        let page = format!(
            "<!DOCTYPE html><html><head><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Tubcal</title><style>body{{font:16px/1.5 sans-serif;padding:0 24px;background:#1d1b19;color:#e8e2d9;display:grid;place-items:center;height:90vh;margin:0}}</style></head><body><p>{words}</p></body></html>"
        );
        let _ = sock.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            )
            .as_bytes(),
        );
        if let Some(c) = q.get("code") {
            return Ok(c.clone());
        }
        let e = q.get("error").map_or("", String::as_str);
        let more = q.get("error_description").map_or("", String::as_str);
        return Err(Trouble::SignIn(match e {
            "access_denied" => "The sign-in was turned down.".into(),
            _ => format!("{who} returned an error: {}", super::net::short(if more.is_empty() { e } else { more })),
        }));
    }
}

/// Only the answer to this sign-in: the state, the host, one of each.
fn callback(input: impl Read, port: u16, host: &str, state: &str) -> Option<HashMap<String, String>> {
    let mut reader = BufReader::new(input.take(32 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let query = parts.next()?.strip_prefix("/?")?.to_string();
    if query.contains('#') || !matches!(parts.next()?, "HTTP/1.1" | "HTTP/1.0") || parts.next().is_some() {
        return None;
    }
    let mut params = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if params.insert(k.into_owned(), v.into_owned()).is_some() {
            return None;
        }
    }
    if params.get("state")? != state || params.contains_key("code") == params.contains_key("error") || params.get("code").is_some_and(String::is_empty) {
        return None;
    }
    let mut seen = false;
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            return seen.then_some(params);
        }
        let (k, v) = line.split_once(':')?;
        if k.eq_ignore_ascii_case("host") {
            if seen || !v.trim().eq_ignore_ascii_case(&format!("{host}:{port}")) {
                return None;
            }
            seen = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_answer_to_this_sign_in() {
        let read = |path: &str, host: &str| callback(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes(), 8123, "127.0.0.1", "pending");
        let host = "127.0.0.1:8123";
        assert_eq!(read("/?state=pending&code=ok", host).unwrap()["code"], "ok");
        assert!(read("/?state=pending&error=access_denied", host).is_some());
        assert!(read("/?state=pending&code=ok", "evil.test:8123").is_none());
        assert!(read("/?state=other&code=ok", host).is_none());
        assert!(read("/?state=pending&code=a&code=b", host).is_none());
        assert!(read("/favicon.ico?state=pending&code=a", host).is_none());
    }

    #[test]
    fn googles_file() {
        let f = r#"{"installed":{"client_id":"1-a.apps.googleusercontent.com","project_id":"x","client_secret":"GOCSPX-1"}}"#;
        assert_eq!(read_client(f).unwrap(), ("1-a.apps.googleusercontent.com".into(), "GOCSPX-1".into()));
        assert!(read_client("1-a.apps").is_none());
    }
}

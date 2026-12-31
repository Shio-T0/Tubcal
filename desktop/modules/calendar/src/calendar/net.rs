//! Talking to a calendar's server, and what can go wrong in words.

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// The server can't be reached, or has trouble of its own: again later.
    Away(String),
    /// It wants a sign-in, or won't take this one.
    SignIn(String),
    /// It won't have this change, and trying again won't help.
    Refused(String),
    /// It changed there since it was read.
    Changed,
    /// It isn't there (any more), or the place where the last look left off isn't.
    Gone,
}

pub type Res<T> = Result<T, Trouble>;

impl Trouble {
    pub fn words(&self) -> String {
        match self {
            Trouble::Away(w) | Trouble::SignIn(w) | Trouble::Refused(w) => w.clone(),
            Trouble::Changed => "It was changed on the server meanwhile.".into(),
            Trouble::Gone => "It's no longer on the server.".into(),
        }
    }
}

pub fn away(w: impl Into<String>) -> Trouble {
    Trouble::Away(w.into())
}

pub enum Auth<'a> {
    None,
    Basic(&'a str, &'a str),
    Bearer(&'a str),
}

#[derive(Debug, Default)]
pub struct Got {
    pub status: u16,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Got {
    pub fn head(&self, name: &str) -> &str {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v)
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// A big calendar's whole first look fits; nothing that never ends does.
const MOST: u64 = 80 * 1024 * 1024;

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(12)))
            .timeout_global(Some(Duration::from_secs(120)))
            .user_agent(concat!("Tubcal/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

/// Sends a request and follows where it's sent on to, as long as that's the same
/// people's server: a password never goes to somebody else's.
pub fn send(method: &str, url: &str, auth: &Auth, headers: &[(&str, &str)], body: &[u8]) -> Res<Got> {
    let mut at = url::Url::parse(url).map_err(|_| Trouble::Refused("That isn't an address.".into()))?;
    for _ in 0..6 {
        let got = one(method, &at, auth, headers, body)?;
        if !matches!(got.status, 301 | 302 | 307 | 308) {
            return Ok(got);
        }
        let next = at.join(got.head("location")).map_err(|_| away("The server sent Tubcal on to nowhere."))?;
        let safe = next.scheme() == "https" || next.scheme() == at.scheme();
        if !safe || !matches!(auth, Auth::None) && !same_people(&at, &next) {
            return Err(Trouble::Refused("The server sent Tubcal on to another one. Give that server's address instead.".into()));
        }
        at = next;
    }
    Err(away("The server sent Tubcal round in circles."))
}

fn one(method: &str, url: &url::Url, auth: &Auth, headers: &[(&str, &str)], body: &[u8]) -> Res<Got> {
    let m = ureq::http::Method::from_bytes(method.as_bytes()).map_err(|_| Trouble::Refused(method.into()))?;
    let mut req = ureq::http::Request::builder().method(m).uri(url.as_str());
    match auth {
        Auth::None => {}
        Auth::Basic(u, p) => {
            use base64::Engine;
            req = req.header("Authorization", format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"))));
        }
        Auth::Bearer(t) => req = req.header("Authorization", format!("Bearer {t}")),
    }
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let sent = if body.is_empty() && matches!(method, "GET" | "DELETE" | "HEAD" | "OPTIONS") {
        agent().run(req.body(()).map_err(|_| Trouble::Refused("That can't be asked for.".into()))?)
    } else {
        agent().run(req.body(body).map_err(|_| Trouble::Refused("That can't be sent.".into()))?)
    };
    let host = url.host_str().unwrap_or("The server");
    let mut resp = sent.map_err(|e| away(match e {
        ureq::Error::Timeout(_) => format!("{host} took too long to answer."),
        ureq::Error::HostNotFound => format!("Can't find {host}. Check the address and your connection."),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => format!("The secure connection to {host} couldn't be set up: its certificate isn't one that's trusted."),
        _ => format!("Can't reach {host}."),
    }))?;
    let mut got = Got { status: resp.status().as_u16(), url: url.to_string(), ..Default::default() };
    for (k, v) in resp.headers() {
        if let Ok(v) = v.to_str() {
            got.headers.push((k.as_str().to_string(), v.to_string()));
        }
    }
    resp.body_mut().as_reader().take(MOST + 1).read_to_end(&mut got.body).map_err(|_| away("The connection dropped before the answer was complete."))?;
    if got.body.len() as u64 > MOST {
        return Err(away("The answer is too big to read."));
    }
    Ok(got)
}

/// "caldav.icloud.com" and "p42-caldav.icloud.com".
fn same_people(a: &url::Url, b: &url::Url) -> bool {
    let (Some(x), Some(y)) = (a.host_str(), b.host_str()) else { return false };
    if x.eq_ignore_ascii_case(y) {
        return true;
    }
    let tail = |h: &str| {
        let p: Vec<&str> = h.rsplit('.').take(3).collect();
        // "co.uk" and its like: three words then
        let n = if p.len() > 2 && p[1].len() <= 3 && p[0].len() == 2 { 3 } else { 2 };
        p.into_iter().take(n).collect::<Vec<_>>().join(".").to_ascii_lowercase()
    };
    !x.chars().all(|c| c.is_ascii_digit() || c == '.') && x.contains('.') && tail(x) == tail(y)
}

/// What a server's no means, for requests that go the usual way.
pub fn check(got: Got, who: &str) -> Res<Got> {
    match got.status {
        200..=299 => Ok(got),
        401 => Err(Trouble::SignIn(format!("{who} doesn't accept the sign-in any more."))),
        404 | 410 => Err(Trouble::Gone),
        409 | 412 => Err(Trouble::Changed),
        429 => Err(away(format!("{who} asks for fewer requests. Trying again later."))),
        400 | 403 | 405..=499 => {
            let said = said(&got);
            Err(Trouble::Refused(if said.is_empty() { format!("{who} won't have it ({}).", got.status) } else { format!("{who} says: {said}") }))
        }
        s => Err(away(format!("{who} is having trouble ({s})."))),
    }
}

/// The reason an answer gives, in a line.
pub fn said(got: &Got) -> String {
    let v = got.json();
    let words = v["error"]["message"].as_str().or_else(|| v["error_description"].as_str()).or_else(|| v["message"].as_str()).or_else(|| v["error"].as_str()).unwrap_or("");
    short(words)
}

pub fn short(s: &str) -> String {
    let line: String = s.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    if line.chars().count() > 180 { format!("{}…", line.chars().take(180).collect::<String>()) } else { line }
}

/// An address somebody typed: https unless it's a computer at home.
pub fn typed(s: &str) -> Result<url::Url, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("Give the server's address.".into());
    }
    let whole = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let u = url::Url::parse(&whole).map_err(|_| "That isn't a server's address.")?;
    if u.host_str().is_none_or(str::is_empty) || !u.username().is_empty() || u.password().is_some() {
        return Err("That isn't a server's address.".into());
    }
    match u.scheme() {
        "https" => Ok(u),
        "http" if at_home(&u) => Ok(u),
        "http" => Err("That address would send your password without encryption. Use https.".into()),
        _ => Err("That isn't a server's address.".into()),
    }
}

/// On this computer or in your own network.
pub fn at_home(u: &url::Url) -> bool {
    match u.host() {
        Some(url::Host::Ipv4(ip)) => !tubcal_core::backend::public_ip(ip.into()),
        Some(url::Host::Ipv6(ip)) => !tubcal_core::backend::public_ip(ip.into()),
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".local") || d.ends_with(".lan") || d.ends_with(".home.arpa") || d.ends_with(".internal") || !d.contains('.'),
        None => false,
    }
}

/// Where a service is: a debug build can be pointed at a stand-in.
pub fn place(env: &str, real: &str) -> String {
    if cfg!(debug_assertions)
        && let Ok(at) = std::env::var(env)
        && !at.is_empty()
    {
        return at;
    }
    real.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_stays_with_its_server() {
        let u = |s: &str| url::Url::parse(s).unwrap();
        assert!(same_people(&u("https://caldav.icloud.com/"), &u("https://p42-caldav.icloud.com:443/x")));
        assert!(!same_people(&u("https://caldav.icloud.com/"), &u("https://icloud.com.evil.test/")));
        assert!(!same_people(&u("https://one.co.uk/"), &u("https://two.co.uk/")));
        assert!(!same_people(&u("https://10.0.0.1/"), &u("https://11.0.0.1/")));
        assert!(!same_people(&u("https://nas/"), &u("https://other/")));
    }

    #[test]
    fn addresses_as_typed() {
        assert_eq!(typed("cloud.tubcal.test/remote.php/dav").unwrap().as_str(), "https://cloud.tubcal.test/remote.php/dav");
        assert!(typed("http://192.168.1.4:5232").is_ok() && typed("http://nas:5232/me").is_ok());
        assert!(typed("http://dav.example.com").is_err());
        assert!(typed("https://me:pw@dav.example.com").is_err());
        assert!(typed("ftp://nas").is_err() && typed("").is_err());
    }
}

//! No ambient proxies, cookies or credentials. Validate every connected
//! address in the resolver, including each new destination after a redirect.
use super::*;
use std::net::IpAddr;
use std::sync::OnceLock;
use ureq::ResponseExt;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};
use url::Url;

pub fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99)))
                || (a == 198 && matches!(b, 18 | 19)))
        }
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            (0x2000..=0x3fff).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && (b <= 0x01ff || b == 0xdb8))
                && a != 0x3fff
        }
    }
}
#[derive(Debug, Default)]
struct PublicOnly(DefaultResolver);
impl Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.0.resolve(uri, config, timeout)?;
        if addrs.is_empty() || addrs.iter().any(|a| !public(a.ip()) || a.port() != 443) {
            return Err(ureq::Error::Io(std::io::ErrorKind::PermissionDenied.into()));
        }
        Ok(addrs)
    }
}
pub fn validate(s: &str) -> Result<Url> {
    ensure!(s.len() <= 16384, "Address too long.");
    let u = Url::parse(s)?;
    ensure!(
        u.scheme() == "https"
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && u.host_str().is_some_and(|host| {
                let host = host.trim_end_matches('.');
                host != "localhost" && !host.ends_with(".localhost")
            }),
        "Expected a secure web address."
    );
    if let Some(ip) = u
        .host_str()
        .and_then(|h| h.trim_matches(['[', ']']).parse().ok())
    {
        ensure!(public(ip), "Private network address.")
    }
    Ok(u)
}
/// Check the destination on each direct connection, including redirects.
/// For a user-configured proxy, the proxy owns destination resolution.
pub fn public_https_agent(
    builder: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>,
) -> ureq::Agent {
    let config = builder.https_only(true).build();
    if config.proxy().is_some() {
        config.into()
    } else {
        ureq::Agent::with_parts(config, DefaultConnector::default(), PublicOnly::default())
    }
}

/// The one agent every module's downloads go through.
pub fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        public_https_agent(ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(35)))
            .timeout_per_read(Some(Duration::from_secs(20)))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36")
        )
    })
}
pub fn error(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::StatusCode(429) => {
            anyhow::anyhow!("The site declined the request (HTTP 429, too many requests).")
        }
        ureq::Error::StatusCode(status) => anyhow::anyhow!("The site answered {status}."),
        _ => anyhow::anyhow!("Could not reach the site securely."),
    }
}
pub fn get(
    s: &str,
    referer: &str,
    range: Option<&str>,
) -> Result<ureq::http::Response<ureq::Body>> {
    let mut url = validate(s)?;
    for _ in 0..6 {
        let mut req = agent()
            .get(url.as_str())
            .header("Accept-Encoding", "identity");
        if !referer.is_empty() {
            req = req.header("Referer", referer);
        }
        // A media response can outlive a whole film. Bound idle reads
        // separately so a healthy stream is not cut off after 35 seconds.
        if let Some(range) = range {
            req = req
                .config()
                .timeout_global(Some(Duration::from_secs(6 * 3600)))
                .timeout_resolve(Some(Duration::from_secs(8)))
                .timeout_recv_response(Some(Duration::from_secs(20)))
                .build();
            if !range.is_empty() {
                req = req.header("Range", range);
            }
        }
        let r = req.call().map_err(error)?;
        if r.status().is_redirection() {
            let loc = r
                .headers()
                .get("location")
                .ok_or_else(|| anyhow::anyhow!("Missing redirect."))?
                .to_str()?;
            url = validate(url.join(loc)?.as_str())?;
        } else {
            ensure!(r.status().is_success(), "Unexpected site response.");
            return Ok(r);
        }
    }
    bail!("Too many redirects.")
}
pub fn bytes(s: &str, referer: &str, max: u64) -> Result<Vec<u8>> {
    get(s, referer, None)?
        .body_mut()
        .with_config()
        .limit(max)
        .read_to_vec()
        .map_err(error)
}
/// An optional public video lookup must not inherit credentials, follow
/// redirects to other services, or hold up the player's normal retry path.
pub fn video_api(s: &str, timeout: Duration) -> Result<Value> {
    let mut response = agent()
        .get(validate(s)?.as_str())
        .header("Accept", "application/json")
        .config()
        .timeout_global(Some(timeout))
        .timeout_resolve(Some(timeout))
        .build()
        .call()
        .map_err(error)?;
    ensure!(response.status().is_success(), "Video service unavailable.");
    response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_json()
        .map_err(error)
}
/// What a Stremio add-on answers. Its lists may be kept on another host, so
/// redirects are followed, each one checked like the first address, and all of
/// them within one time limit. Errors never name the address: it can hold a
/// sign-in.
pub fn addon_json(s: &str, timeout: Duration, max: u64) -> Result<Value> {
    let until = Instant::now() + timeout;
    let mut url = validate(s)?;
    for _ in 0..4 {
        let left = until.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "It took too long to answer.");
        let mut r = agent()
            .get(url.as_str())
            .header("Accept", "application/json")
            .config()
            .timeout_global(Some(left))
            .timeout_resolve(Some(left))
            .build()
            .call()
            .map_err(error)?;
        if r.status().is_redirection() {
            let to = r
                .headers()
                .get("location")
                .and_then(|l| l.to_str().ok())
                .ok_or_else(|| anyhow::anyhow!("Missing redirect."))?;
            url = validate(url.join(to)?.as_str())?;
            continue;
        }
        ensure!(r.status().is_success(), "Unexpected answer.");
        return r
            .body_mut()
            .with_config()
            .limit(max)
            .read_json()
            .map_err(error);
    }
    bail!("Too many redirects.")
}
pub fn text(s: &str, referer: &str) -> Result<String> {
    Ok(String::from_utf8(bytes(s, referer, 8 * 1024 * 1024)?)?)
}
pub fn playlist(s: &str, referer: &str) -> Result<(Url, String)> {
    let mut r = get(s, referer, None)?;
    Ok((
        validate(&r.get_uri().to_string())?,
        r.body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_string()
            .map_err(error)?,
    ))
}
/// Send `data` as JSON and read the JSON that comes back.
pub fn post(url: &str, data: &Value) -> Result<Value> {
    let mut r = agent()
        .post(url)
        .header("Accept", "application/json")
        .send_json(data)
        .map_err(error)?;
    ensure!(r.status().is_success(), "Unexpected API redirect.");
    r.body_mut()
        .with_config()
        .limit(24 * 1024 * 1024)
        .read_json()
        .map_err(error)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_destinations() {
        for u in [
            "file:///etc/",
            "http://example.org",
            "https://user@site.org",
            "https://example.org:8080",
            "https://127.1/",
            "https://[::1]/",
            "https://[::ffff:10.1.1.1]/",
            "https://169.254.169.254/",
            "https://[fd00::2]/",
            "https://[64:ff9b::a00:1]/",
            "https://192.168.10.1/",
        ] {
            assert!(validate(u).is_err(), "{u}");
        }
        assert!(validate("https://i.ytimg.com/").is_ok());
    }
}

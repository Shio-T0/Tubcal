//! One request to AniList, and what its refusals mean.
use super::*;

const ANILIST: &str = "https://graphql.anilist.co";

/// Where to ask. A debug build can be given a stand-in, to be tried without an
/// account.
fn door() -> (ureq::Agent, String) {
    if cfg!(debug_assertions)
        && let Ok(at) = std::env::var("TUBCAL_ANILIST_AT")
    {
        // the backend's own only goes to https
        return (ureq::Agent::new_with_defaults(), at);
    }
    (net::agent().clone(), ANILIST.into())
}

fn anilist_status(status: u16, headers: &ureq::http::HeaderMap, now: i64) -> Result<()> {
    match status {
        429 => {
            let seconds = |name| headers.get(name)?.to_str().ok()?.trim().parse::<i64>().ok();
            let wait = seconds("retry-after")
                .filter(|n| *n > 0)
                .or_else(|| seconds("x-ratelimit-reset")?.checked_sub(now))
                .filter(|n| (1..=86400).contains(n));
            let message = if wait.is_some() {
                "AniList is temporarily limiting requests (HTTP 429)."
            } else {
                "AniList is temporarily limiting requests (HTTP 429). Try again later."
            };
            Err(ReadError {
                message: message.to_string(),
                retry_after: wait.map(|s| Duration::from_secs(s as u64)),
                previous_page: None,
                rate_limited: true,
            }
            .into())
        }
        401 => bail!("AniList needs you to reconnect in Settings."),
        403 => bail!("AniList denied access to this page (HTTP 403)."),
        404 => bail!("AniList could not find this page."),
        500..=599 => bail!("AniList is unavailable (HTTP {status})."),
        200..=299 => Ok(()),
        _ => bail!("AniList returned HTTP {status}."),
    }
}

/// Ask AniList's API, as the account `token` belongs to if there is one.
pub fn post(data: &Value, token: Option<&str>) -> Result<Value> {
    // Keep the response headers so the UI can retry when AniList asks.
    let (agent, address) = door();
    let mut req = agent
        .post(&address)
        .header("Accept", "application/json")
        .config()
        .http_status_as_error(false)
        .build();
    if let Some(t) = token {
        req = req.header("Authorization", format!("Bearer {t}"));
    }
    let mut r = req.send_json(data).map_err(net::error)?;
    anilist_status(r.status().as_u16(), r.headers(), now())?;
    ensure!(r.status().is_success(), "Unexpected API redirect.");
    let body = r
        .body_mut()
        .with_config()
        .limit(24 * 1024 * 1024)
        .read_to_vec()
        .map_err(net::error)?;
    let response = deep::read(body)?;
    if let Some(status) = response
        .list("errors")
        .iter()
        .filter_map(|e| e.i("status"))
        .find(|n| *n >= 400 && *n <= 599)
    {
        anilist_status(status as u16, r.headers(), now())?;
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_retry_time_and_auth_errors_are_distinct() {
        let mut headers = ureq::http::HeaderMap::new();
        headers.insert("x-ratelimit-reset", "123".parse().unwrap());
        let wait = |headers: &ureq::http::HeaderMap| {
            ReadError::from(anilist_status(429, headers, 100).unwrap_err()).retry_after
        };
        assert_eq!(wait(&headers), Some(Duration::from_secs(23)));
        headers.insert("retry-after", "5".parse().unwrap());
        assert_eq!(wait(&headers), Some(Duration::from_secs(5)));
        assert_eq!(wait(&ureq::http::HeaderMap::new()), None);
        let auth = ReadError::from(anilist_status(401, &headers, 100).unwrap_err());
        assert!(auth.retry_after.is_none() && auth.message.contains("reconnect"));
        assert!(anilist_status(200, &headers, 100).is_ok());
    }
}

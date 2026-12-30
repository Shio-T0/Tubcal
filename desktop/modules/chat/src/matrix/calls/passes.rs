//! The way in: which servers carry a call's sound, and the pass each wants. Your
//! own homeserver says which one is yours; the others in the call name theirs.
//!
//! An address somebody else wrote down is only spoken to when it's on the open
//! internet: nobody in a room can send this computer to a box on your network.

use super::wire::{self, Carrier};
use crate::matrix::account;
use crate::matrix::engine::{Live, http_words, short};
use matrix_sdk::reqwest::dns::{Addrs, Name, Resolve, Resolving};
use matrix_sdk::reqwest::{Client as Http, redirect};
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::api::client::account::request_openid_token::v3 as openid;
use matrix_sdk::ruma::api::client::rtc::livekit::get_token::v1 as get_token;
use matrix_sdk::ruma::api::error::ErrorKind;
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tubcal_core::backend::public_ip;
use url::{Host, Url};

/// More than any answer here needs.
const MOST: usize = 64 * 1024;

/// What lets a device in at a server.
#[derive(Clone, PartialEq)]
pub struct Pass {
    pub url: String,
    pub jwt: String,
}

/// Why there's none.
#[derive(Clone, Debug, PartialEq)]
pub enum No {
    /// The server doesn't know this way of asking.
    Unknown,
    /// In words.
    Because(String),
}

/// Who asks, and for which call.
#[derive(Clone)]
pub struct Asker {
    pub live: Arc<Live>,
    pub room: OwnedRoomId,
    pub device: String,
    /// What this device calls itself in the call.
    pub member: String,
}

/// The servers this account's homeserver names, the best first. None is an answer too:
/// it carries no calls.
pub async fn servers(live: &Live) -> Result<Vec<Carrier>, String> {
    let l = live.client.discover_rtc_transports().await.map_err(|e| http_words(&e))?.unwrap_or_default();
    Ok(Carrier::all(&Value::Array(l.iter().filter_map(|t| serde_json::to_value(t).ok()).collect())))
}

/// Resolves as usual, then refuses a host with any address that isn't public.
struct Open;

impl Resolve for Open {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let l: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if l.is_empty() || l.iter().any(|a| !public_ip(a.ip())) {
                return Err("not on the open internet".into());
            }
            Ok(Box::new(l.into_iter()) as Addrs)
        })
    }
}

fn literal(u: &Url) -> Option<IpAddr> {
    match u.host()? {
        Host::Ipv4(a) => Some(a.into()),
        Host::Ipv6(a) => Some(a.into()),
        Host::Domain(_) => None,
    }
}

/// An address that may be spoken to. `ours`: your own homeserver named it.
fn fit(address: &str, schemes: [&str; 2], ours: bool, home_here: bool) -> Result<Url, No> {
    let bad = || No::Because("The address of the call’s server isn’t a safe one.".into());
    let u = Url::parse(address).map_err(|_| bad())?;
    let here = ours && home_here && account::on_this_computer(&u);
    let kind = u.scheme() == schemes[0] || (u.scheme() == schemes[1] && here);
    let plain = u.username().is_empty() && u.password().is_none() && u.host().is_some();
    let open = ours || literal(&u).is_none_or(public_ip);
    if kind && plain && open { Ok(u) } else { Err(bad()) }
}

fn http(ours: bool, loopback: bool) -> Result<Http, No> {
    let b = account::plain(loopback).map_err(No::Because)?;
    let b = b.redirect(redirect::Policy::none()).timeout(Duration::from_secs(12));
    let b = if ours { b } else { b.dns_resolver(Arc::new(Open)) };
    b.build().map_err(|e| No::Because(short(&e.to_string())))
}

impl Asker {
    fn home_here(&self) -> bool {
        account::on_this_computer(&self.live.client.homeserver())
    }

    /// A pass for a server. `speak`: your own sound goes out there. `ours`: it's
    /// your homeserver's.
    pub async fn pass(&self, c: &Carrier, speak: bool, ours: bool) -> Result<Pass, String> {
        let mut no = No::Unknown;
        if let Some(url) = &c.url {
            match self.from_home(url, c.server.as_deref(), ours).await {
                Ok(p) => return Ok(p),
                Err(n) => no = n,
            }
        }
        if let Some(service) = &c.service {
            match self.from_service(service, speak, ours).await {
                Ok(p) => return Ok(p),
                Err(n) => no = n,
            }
        }
        Err(match no {
            No::Because(w) => w,
            No::Unknown => format!("{} doesn’t let Tubcal in.", c.host()),
        })
    }

    /// The homeserver gives one, for its own server or by way of another's.
    async fn from_home(&self, url: &str, server: Option<&str>, ours: bool) -> Result<Pass, No> {
        fit(url, ["wss", "ws"], ours, self.home_here())?;
        let mut q = get_token::Request::new(url.into(), self.room.clone(), wire::SLOT.into(), self.member.clone());
        q.server_name = server.and_then(|s| s.try_into().ok());
        match self.live.client.send(q).await {
            Ok(r) => Ok(Pass { url: url.into(), jwt: r.jwt }),
            Err(e) => Err(match e.client_api_error_kind() {
                Some(ErrorKind::Unrecognized | ErrorKind::NotFound) => No::Unknown,
                _ => No::Because(http_words(&e)),
            }),
        }
    }

    /// The service beside it gives one to whoever proves who they are: with a token
    /// of the homeserver's that's good for nothing else.
    async fn from_service(&self, service: &str, speak: bool, ours: bool) -> Result<Pass, No> {
        let home_here = self.home_here();
        let base = fit(service, ["https", "http"], ours, home_here)?;
        let t = self.live.client.send(openid::Request::new(self.live.user.clone())).await.map_err(|e| No::Because(http_words(&e)))?;
        let token = json!({
            "access_token": t.access_token,
            "token_type": t.token_type,
            "matrix_server_name": t.matrix_server_name,
            "expires_in": t.expires_in.as_secs(),
        });
        let h = http(ours, ours && home_here)?;
        let older = json!({ "room": self.room, "openid_token": token, "device_id": self.device });
        let newer = json!({
            "room_id": self.room,
            "slot_id": wire::SLOT,
            "openid_token": token,
            "member": { "id": self.member, "claimed_user_id": self.live.user, "claimed_device_id": self.device },
        });
        // whoever speaks is known there by the name the others work out from the
        // room, which only the older way of asking gives
        let r = if speak {
            post(&h, &base, "sfu/get", &older).await
        } else {
            match post(&h, &base, "get_token", &newer).await {
                Err(No::Unknown) => post(&h, &base, "sfu/get", &older).await,
                r => r,
            }
        }?;
        let of = |k: &str| r[k].as_str().map(str::to_string);
        let (Some(url), Some(jwt)) = (of("url"), of("jwt")) else {
            return Err(No::Because("The call’s server gave an answer that makes no sense.".into()));
        };
        let u = fit(&url, ["wss", "ws"], ours, home_here)?;
        if !ours {
            open_host(&u).await?;
        }
        Ok(Pass { url, jwt })
    }
}

/// The program that carries the sound looks the name up by itself: this is asked
/// before it does.
async fn open_host(u: &Url) -> Result<(), No> {
    let bad = No::Because("The address of the call’s server isn’t a safe one.".into());
    let Some(Host::Domain(d)) = u.host() else { return Ok(()) };
    let l: Vec<SocketAddr> = tokio::net::lookup_host((d, 0)).await.map_err(|_| No::Because(format!("{d} can’t be reached.")))?.collect();
    if l.is_empty() || l.iter().any(|a| !public_ip(a.ip())) { Err(bad) } else { Ok(()) }
}

async fn post(h: &Http, base: &Url, path: &str, body: &Value) -> Result<Value, No> {
    let host = base.host_str().unwrap_or_default().to_string();
    let at = format!("{}/{path}", base.as_str().trim_end_matches('/'));
    let mut r = h
        .post(at)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|_| No::Because(format!("{host} can’t be reached.")))?;
    let status = r.status();
    let mut got = vec![];
    while let Ok(Some(b)) = r.chunk().await {
        if got.len() + b.len() > MOST {
            return Err(No::Because("The call’s server gave an answer that makes no sense.".into()));
        }
        got.extend_from_slice(&b);
    }
    if status.is_success() {
        return serde_json::from_slice(&got).map_err(|_| No::Because("The call’s server gave an answer that makes no sense.".into()));
    }
    Err(match status.as_u16() {
        404 | 405 => No::Unknown,
        401 | 403 => No::Because(format!("{host} doesn’t let you in.")),
        429 => No::Because(format!("{host} is limiting requests. Try again in a minute.")),
        s => No::Because(format!("{host} refused ({s}).")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_somebody_wrote_down_is_on_the_open_internet() {
        let ok = |a: &str, ours, here| fit(a, ["https", "http"], ours, here).is_ok();
        assert!(ok("https://jwt.example.org/livekit", false, false));
        for a in ["http://jwt.example.org", "https://127.0.0.1", "https://192.168.1.1/x", "https://[::1]", "https://a:b@example.org", "file:///etc/passwd", "x"] {
            assert!(!ok(a, false, false), "{a}");
            assert!(!ok(a, false, true), "{a}");
        }
        // your own homeserver may be a box at home, and one on this computer needs no TLS
        assert!(ok("https://192.168.1.1/x", true, false));
        assert!(!ok("http://192.168.1.1/x", true, true));
        assert!(!ok("http://127.0.0.1:8080", true, false));
        assert!(ok("http://127.0.0.1:8080", true, true));
        assert!(fit("wss://sfu.example.org", ["wss", "ws"], false, false).is_ok());
        assert!(fit("ws://sfu.example.org", ["wss", "ws"], true, true).is_err());
    }
}

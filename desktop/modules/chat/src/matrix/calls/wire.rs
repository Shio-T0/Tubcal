//! How a call is written down in a room (MatrixRTC, as Element Call's default has
//! it): each device that's in one says so in a state event of its own, with the
//! server its sound goes out by; whoever starts one lets the others' devices ring.
//! Nothing here talks to anybody.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Who's in: a state event each.
pub const MEMBER: &str = "org.matrix.msc3401.call.member";
/// The key somebody's sound is encrypted with, from device to device.
pub const KEYS: &str = "io.element.call.encryption_keys";
pub const RING: &str = "org.matrix.msc4075.rtc.notification";
pub const DECLINE: &str = "org.matrix.msc4310.rtc.decline";
/// How a room called before there was any of this.
pub const OLD: &str = "m.call.invite";
/// What the calls of a room are called where they need a name.
pub const SLOT: &str = "m.call#ROOM";

/// Without word of it, somebody's still in for this long.
const LASTS: i64 = 4 * 3600 * 1000;
/// Nobody's word is taken for longer than this.
const AT_MOST: i64 = 24 * 3600 * 1000;
/// How long a call rings, and how long one may.
pub const RINGS: i64 = 90 * 1000;
const RINGS_AT_MOST: i64 = 120 * 1000;

/// A server that carries sound, as it's named in a room or by a homeserver.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Carrier {
    /// LiveKit's own address. The homeserver gives the pass.
    pub url: Option<String>,
    /// The homeserver that belongs to it.
    pub server: Option<String>,
    /// The service beside it that gives passes to whoever proves who they are.
    pub service: Option<String>,
}

impl Carrier {
    pub fn read(v: &Value) -> Option<Carrier> {
        if !matches!(v["type"].as_str()?, "livekit" | "m.livekit") {
            return None;
        }
        let of = |k: &str| v[k].as_str().filter(|s| !s.is_empty() && s.len() < 1000).map(|s| s.trim_end_matches('/').to_string());
        let c = Carrier { url: of("url"), server: of("server_name").filter(|_| v["url"].is_string()), service: of("livekit_service_url") };
        (c.url.is_some() || c.service.is_some()).then_some(c)
    }

    /// The ones in a list, the newer kind first.
    pub fn all(list: &Value) -> Vec<Carrier> {
        let Some(l) = list.as_array() else { return vec![] };
        let new = |v: &&Value| v["type"] == "m.livekit";
        l.iter().filter(new).chain(l.iter().filter(|v| !new(v))).take(16).filter_map(Carrier::read).collect()
    }

    fn write(&self, room: &str) -> Value {
        let mut v = json!({ "type": "livekit" });
        if let Some(u) = &self.url {
            v["url"] = json!(u);
        }
        if let Some(s) = &self.server {
            v["server_name"] = json!(s);
        }
        if let Some(s) = &self.service {
            v["livekit_service_url"] = json!(s);
            v["livekit_alias"] = json!(room);
        }
        v
    }

    /// The same one, though one of the two may know less about it.
    pub fn same(&self, o: &Carrier) -> bool {
        (self.url.is_some() && self.url == o.url) || (self.service.is_some() && self.service == o.service)
    }

    /// Its name, for people.
    pub fn host(&self) -> String {
        self.service
            .as_ref()
            .or(self.url.as_ref())
            .and_then(|a| url::Url::parse(a).ok())
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default()
    }
}

/// Somebody in a call, on one device.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub user: String,
    pub device: String,
    /// What they call themselves in this call.
    pub id: String,
    /// The event that says so.
    pub event: String,
    /// Milliseconds: since when, and until when if nothing more is heard.
    pub since: i64,
    pub until: i64,
    pub video: bool,
    pub carriers: Vec<Carrier>,
}

impl Member {
    /// Where their sound goes out.
    pub fn carrier(&self) -> Option<&Carrier> {
        self.carriers.first()
    }
}

/// What the servers that carry the sound may call somebody: which of the two
/// depends on how they got in, and whoever only listens may be there by the other.
pub fn names(user: &str, device: &str, id: &str) -> Vec<String> {
    vec![STANDARD_NO_PAD.encode(Sha256::digest(json!([user, id]).to_string())), format!("{user}:{device}")]
}

pub fn member_id(user: &str, device: &str) -> String {
    format!("{user}:{device}")
}

/// Under which key a device says it's in.
pub fn state_key(user: &str, device: &str) -> String {
    format!("_{user}_{device}_m.call")
}

/// The one a state event tells of. `None` for somebody who left, or another kind of
/// session than a call of the whole room. A room keeps a person from writing under
/// another's key, but a key can hold any text: it has to be about the sender.
pub fn member(e: &Value) -> Option<Member> {
    let c = &e["content"];
    let user = e["sender"].as_str()?;
    let key = e["state_key"].as_str()?;
    let device = c["device_id"].as_str().filter(|d| !d.is_empty() && d.len() < 256)?;
    if c["application"] != "m.call" || c["call_id"].as_str() != Some("") || c["focus_active"]["type"].as_str().is_none() {
        return None;
    }
    if c["scope"].as_str().is_some_and(|s| s != "m.room") || !key.trim_start_matches('_').starts_with(user) {
        return None;
    }
    let sent = e["origin_server_ts"].as_i64()?;
    // a claim to have been here before the event is only believed that way round
    let since = c["created_ts"].as_i64().filter(|t| *t > 0 && *t <= sent).unwrap_or(sent);
    let lasts = c["expires"].as_i64().filter(|x| *x > 0).unwrap_or(LASTS);
    Some(Member {
        user: user.into(),
        device: device.into(),
        id: c["membershipID"].as_str().filter(|i| !i.is_empty() && i.len() < 512).map(str::to_string).unwrap_or_else(|| member_id(user, device)),
        event: e["event_id"].as_str().unwrap_or_default().into(),
        since,
        until: since.saturating_add(lasts).min(sent.saturating_add(AT_MOST)),
        video: c["m.call.intent"] == "video",
        carriers: Carrier::all(&c["foci_preferred"]),
    })
}

/// The members a room's events tell of, those who came first at the head. One
/// device is there once.
pub fn members<'a>(events: impl IntoIterator<Item = &'a Value>, now: i64) -> Vec<Member> {
    let mut l: Vec<Member> = events.into_iter().filter_map(member).filter(|m| m.until > now).collect();
    l.sort_by(|a, b| (a.since, &a.user, &a.device).cmp(&(b.since, &b.user, &b.device)));
    let mut out: Vec<Member> = vec![];
    for m in l {
        match out.iter_mut().find(|o| o.user == m.user && o.device == m.device) {
            Some(o) => *o = m,
            None => out.push(m),
        }
    }
    out
}

/// What this device says while it's in. `since` is when it first said so.
pub fn here(user: &str, device: &str, room: &str, carrier: &Carrier, video: bool, lasts: i64, since: Option<i64>) -> Value {
    let mut c = json!({
        "application": "m.call",
        "call_id": "",
        "scope": "m.room",
        "device_id": device,
        "membershipID": member_id(user, device),
        "expires": lasts,
        "m.call.intent": if video { "video" } else { "audio" },
        "focus_active": { "type": "livekit", "focus_selection": "multi_sfu" },
        "foci_preferred": [carrier.write(room)],
    });
    if let Some(t) = since {
        c["created_ts"] = json!(t);
    }
    c
}

/// The one key that's sent around: whose it is and which.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub room: String,
    pub device: String,
    pub member: String,
    pub index: u8,
    pub key: Vec<u8>,
}

pub fn key_said(user: &str, device: &str, room: &str, index: u8, key: &[u8]) -> Value {
    let id = member_id(user, device);
    let k = json!({ "index": index, "key": STANDARD.encode(key) });
    json!({
        "room_id": room,
        "member_id": id,
        "media_key": k,
        "keys": k,
        "member": { "claimed_device_id": device, "id": id },
    })
}

pub fn key_heard(sender: &str, c: &Value) -> Option<Said> {
    let one = |v: &Value| -> Option<(u8, Vec<u8>)> {
        let index = u8::try_from(v["index"].as_u64()?).ok()?;
        let text = v["key"].as_str().filter(|k| k.len() < 200)?;
        let key = STANDARD.decode(text).or_else(|_| STANDARD_NO_PAD.decode(text)).ok()?;
        (16..=64).contains(&key.len()).then_some((index, key))
    };
    let (index, key) = one(&c["media_key"]).or_else(|| one(&c["keys"]))?;
    let device = c["member"]["claimed_device_id"].as_str().filter(|d| !d.is_empty())?;
    let member = c["member_id"].as_str().or_else(|| c["member"]["id"].as_str()).map(str::to_string).unwrap_or_else(|| member_id(sender, device));
    Some(Said { room: c["room_id"].as_str()?.into(), device: device.into(), member, index, key })
}

/// A call that rings, as its event has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rung {
    pub event: String,
    pub sender: String,
    /// It rings; otherwise it's only told.
    pub loud: bool,
    pub video: bool,
    /// Milliseconds: after this it's over, answered or not.
    pub until: i64,
    /// The event of the one who started it.
    pub about: String,
}

/// `me` is asked for by it, or everybody is.
pub fn rung(e: &Value, me: &str) -> Option<Rung> {
    let c = &e["content"];
    let m = &c["m.mentions"];
    let asked = m["room"] == true || m["user_ids"].as_array().is_some_and(|l| l.iter().any(|u| u == me));
    if !asked {
        return None;
    }
    let sent = e["origin_server_ts"].as_i64()?;
    let theirs = c["sender_ts"].as_i64().unwrap_or(sent);
    // a clock that's wrong isn't believed
    let from = if (theirs - sent).abs() > 20_000 { sent } else { theirs };
    let lasts = c["lifetime"].as_i64().unwrap_or(RINGS).clamp(0, RINGS_AT_MOST);
    Some(Rung {
        event: e["event_id"].as_str()?.into(),
        sender: e["sender"].as_str()?.into(),
        loud: c["notification_type"] == "ring",
        video: c["m.call.intent"] == "video",
        until: from.saturating_add(lasts),
        about: c["m.relates_to"]["event_id"].as_str().unwrap_or_default().into(),
    })
}

/// Lets the others' devices ring, or in a group only tells them.
pub fn ring(mine: &str, loud: bool, video: bool, now: i64) -> Value {
    json!({
        "slot_id": SLOT,
        "m.mentions": { "user_ids": [], "room": true },
        "notification_type": if loud { "ring" } else { "notification" },
        "m.relates_to": { "rel_type": "m.reference", "event_id": mine },
        "sender_ts": now,
        "lifetime": RINGS,
        "m.call.intent": if video { "video" } else { "audio" },
    })
}

pub fn decline(rung: &str) -> Value {
    json!({ "m.relates_to": { "rel_type": "m.reference", "event_id": rung } })
}

/// One of the events here that a call is made of, by its kind.
pub fn is_ring(kind: &str) -> bool {
    matches!(kind, RING | "m.rtc.notification")
}

pub fn is_decline(kind: &str) -> bool {
    matches!(kind, DECLINE | "m.rtc.decline")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(user: &str, device: &str, at: i64, change: impl FnOnce(&mut Value)) -> Value {
        let c = Carrier { service: Some("https://jwt.example.org".into()), ..Default::default() };
        let mut content = here(user, device, "!r:example.org", &c, false, LASTS, None);
        change(&mut content);
        json!({ "type": MEMBER, "sender": user, "state_key": state_key(user, device), "event_id": format!("${user}{device}"), "origin_server_ts": at, "content": content })
    }

    #[test]
    fn what_is_said_is_understood() {
        let e = event("@anna:example.org", "PHONE", 1000, |_| {});
        let m = member(&e).unwrap();
        assert_eq!((m.user.as_str(), m.device.as_str(), m.id.as_str()), ("@anna:example.org", "PHONE", "@anna:example.org:PHONE"));
        assert_eq!((m.since, m.until), (1000, 1000 + LASTS));
        assert_eq!(m.carrier().unwrap().host(), "jwt.example.org");
        assert_eq!(e["state_key"], "_@anna:example.org_PHONE_m.call");
        assert_eq!(e["content"]["foci_preferred"][0]["livekit_alias"], "!r:example.org");
    }

    #[test]
    fn who_left_or_is_not_in_a_call_is_not_there() {
        for f in [
            (|c: &mut Value| *c = json!({})) as fn(&mut Value),
            |c| c["application"] = json!("m.whiteboard"),
            |c| c["call_id"] = json!("other"),
            |c| c["scope"] = json!("m.user"),
            |c| c["device_id"] = json!(7),
            |c| c["focus_active"] = json!(null),
        ] {
            assert_eq!(member(&event("@a:x", "D", 5, f)), None);
        }
    }

    #[test]
    fn nobody_speaks_for_another() {
        let mut e = event("@a:x", "D", 5, |_| {});
        e["sender"] = json!("@b:x");
        assert_eq!(member(&e), None);
    }

    #[test]
    fn somebody_who_vanished_is_gone_after_a_while() {
        let e = event("@a:x", "D", 1000, |c| c["expires"] = json!(5000));
        assert_eq!(members([&e], 5999).len(), 1);
        assert_eq!(members([&e], 6000).len(), 0);
        // it's said again with the time it began
        let e = event("@a:x", "D", 4000, |c| {
            c["expires"] = json!(9000);
            c["created_ts"] = json!(1000);
        });
        assert_eq!(members([&e], 9999).len(), 1);
        assert_eq!(members([&e], 10_000).len(), 0);
        // nobody stays for ever, and nobody was here later than they said it
        let e = event("@a:x", "D", 1000, |c| {
            c["expires"] = json!(i64::MAX);
            c["created_ts"] = json!(99_999_999);
        });
        let m = member(&e).unwrap();
        assert_eq!((m.since, m.until), (1000, 1000 + AT_MOST));
    }

    #[test]
    fn a_device_is_there_once_and_the_first_comes_first() {
        let (a, b) = (event("@a:x", "D", 2000, |_| {}), event("@b:x", "E", 1000, |_| {}));
        let mut again = event("@a:x", "D", 3000, |_| {});
        again["state_key"] = json!("@a:x_D");
        let l = members([&a, &b, &again], 4000);
        assert_eq!(l.iter().map(|m| (m.user.as_str(), m.since)).collect::<Vec<_>>(), [("@b:x", 1000), ("@a:x", 3000)]);
    }

    #[test]
    fn carriers_of_both_kinds_are_read() {
        let l = json!([
            { "type": "livekit", "livekit_service_url": "https://a.example/" },
            { "type": "m.livekit", "url": "wss://b.example/sfu", "server_name": "b.example" },
            { "type": "full_mesh" }, { "type": "livekit" }, 4,
        ]);
        let c = Carrier::all(&l);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].url.as_deref(), c[0].server.as_deref(), c[0].service.as_deref()), (Some("wss://b.example/sfu"), Some("b.example"), None));
        assert_eq!(c[1].service.as_deref(), Some("https://a.example"));
        assert!(!c[0].same(&c[1]));
        assert!(c[1].same(&Carrier { url: Some("wss://a.example".into()), server: None, service: c[1].service.clone() }));
        assert!(!Carrier::default().same(&Carrier::default()));
    }

    #[test]
    fn a_name_at_the_server_is_the_one_others_work_out() {
        // sha256 of the text ["@alice:example.org","m1"], without padding
        let n = names("@alice:example.org", "D", "m1");
        assert_eq!(n[0], STANDARD_NO_PAD.encode(Sha256::digest(br#"["@alice:example.org","m1"]"#)));
        assert_eq!(n[0].len(), 43);
        assert_eq!(n[1], "@alice:example.org:D");
    }

    #[test]
    fn a_key_goes_around_and_comes_back() {
        let v = key_said("@a:x", "D", "!r:x", 3, &[7; 32]);
        let k = key_heard("@a:x", &v).unwrap();
        assert_eq!(k, Said { room: "!r:x".into(), device: "D".into(), member: "@a:x:D".into(), index: 3, key: vec![7; 32] });
        // as an older app says it
        let old = json!({ "room_id": "!r:x", "keys": { "index": 0, "key": STANDARD_NO_PAD.encode([1; 16]) }, "member": { "claimed_device_id": "D" } });
        assert_eq!(key_heard("@a:x", &old).unwrap().member, "@a:x:D");
        for bad in [json!({}), json!({ "room_id": "!r:x", "keys": { "index": 256, "key": STANDARD.encode([1; 16]) }, "member": { "claimed_device_id": "D" } })] {
            assert_eq!(key_heard("@a:x", &bad), None);
        }
        let mut short = key_said("@a:x", "D", "!r:x", 3, &[7; 4]);
        assert_eq!(key_heard("@a:x", &short), None);
        short["media_key"]["key"] = json!("not base64 !");
        assert_eq!(key_heard("@a:x", &short), None);
    }

    fn a_ring(change: impl FnOnce(&mut Value)) -> Value {
        let mut e = json!({ "type": RING, "event_id": "$ring", "sender": "@a:x", "origin_server_ts": 1_000_000, "content": ring("$m", true, true, 1_000_500) });
        change(&mut e);
        e
    }

    #[test]
    fn a_ring_is_for_whom_it_names_and_ends() {
        let r = rung(&a_ring(|_| {}), "@me:x").unwrap();
        assert_eq!((r.loud, r.video, r.until, r.about.as_str()), (true, true, 1_000_500 + RINGS, "$m"));
        assert_eq!(rung(&a_ring(|e| e["content"]["m.mentions"] = json!({ "user_ids": ["@b:x"] })), "@me:x"), None);
        assert!(rung(&a_ring(|e| e["content"]["m.mentions"] = json!({ "user_ids": ["@me:x"] })), "@me:x").is_some());
        // a clock an hour ahead, and a ring that would never stop
        let r = rung(&a_ring(|e| { e["content"]["sender_ts"] = json!(4_600_000); e["content"]["lifetime"] = json!(i64::MAX); }), "@me:x").unwrap();
        assert_eq!(r.until, 1_000_000 + RINGS_AT_MOST);
        assert!(!rung(&a_ring(|e| e["content"]["notification_type"] = json!("notification")), "@me:x").unwrap().loud);
    }
}

//! Calls (MatrixRTC). Who's in one is written in the room (`wire`), and looked at
//! here for every room of an account: a call that goes on is told of, and one that
//! rings. `session` is the call you're in yourself: its keys (`keys`) and the way to
//! the servers that carry it (`passes`). The sound and the pictures aren't Chat's:
//! `tubcal_core::calls` has them, if that module is here.

#[cfg(not(phone))]
mod keys;
#[cfg(not(phone))]
mod passes;
#[cfg(not(phone))]
pub mod session;
pub mod wire;

use super::engine::{self, Event, Line_, Live, Notice, tell};
use super::rooms::{clean, name_of, person};
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::{EncryptionInfo, VerificationLevel, VerificationState};
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::api::client::state::{get_state_event_for_key, send_state_event};
use matrix_sdk::ruma::events::room::encrypted::OriginalSyncRoomEncryptedEvent;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, StateEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, UserId};
use matrix_sdk::RoomState;
use matrix_sdk_base::deserialized_responses::RawAnySyncOrStrippedState;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;
use wire::Member;

/// Somebody in a call, as it's shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

/// A call that goes on in a conversation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Going {
    pub room: String,
    /// Each once, whoever came first at the head.
    pub people: Vec<Person>,
    /// Since when, in seconds.
    pub since: i64,
    /// You're in it, on another device.
    pub elsewhere: bool,
}

/// Somebody calls.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub account: String,
    pub room: String,
    pub room_name: String,
    /// Its event.
    pub id: String,
    pub who: Person,
    pub direct: bool,
    /// It rings; otherwise it's told of once.
    pub loud: bool,
    pub video: bool,
}

/// The calls in an account's rooms, as far as they're known.
#[derive(Default)]
pub struct Board {
    rooms: Mutex<HashMap<OwnedRoomId, Vec<Member>>>,
    turn: tokio::sync::watch::Sender<u64>,
}

impl Board {
    pub fn of(&self, room: &matrix_sdk::ruma::RoomId) -> Vec<Member> {
        self.rooms.lock().ok().and_then(|r| r.get(room).cloned()).unwrap_or_default()
    }

    #[cfg(not(phone))]
    fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.turn.subscribe()
    }

    /// Whether that was news.
    fn put(&self, room: OwnedRoomId, l: Vec<Member>) -> bool {
        let Ok(mut r) = self.rooms.lock() else { return false };
        if r.get(&room).map(|x| x.as_slice()).unwrap_or_default() == l.as_slice() {
            return false;
        }
        if l.is_empty() {
            r.remove(&room);
        } else {
            r.insert(room, l);
        }
        true
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Rings that are over because you said no to them: their events.
static REFUSED: LazyLock<broadcast::Sender<String>> = LazyLock::new(|| broadcast::Sender::new(16));

/// Follows the calls of an account for as long as it runs.
pub fn watch(live: &Arc<Live>) {
    let l = live.clone();
    live.keep(engine::go(async move { follow(l).await }));
    let l = live.clone();
    live.keep(engine::go(async move { sweep(l).await }));
    listen(live);
    #[cfg(not(phone))]
    session::listen(live);
}

/// The ones in a room now.
async fn read(room: &Room) -> Vec<Member> {
    if room.state() != RoomState::Joined {
        return vec![];
    }
    let l = room.get_state_events(StateEventType::from(wire::MEMBER)).await.unwrap_or_default();
    let l: Vec<Value> = l
        .iter()
        .filter_map(|e| match e {
            RawAnySyncOrStrippedState::Sync(r) => serde_json::from_str(r.json().get()).ok(),
            RawAnySyncOrStrippedState::Stripped(_) => None,
        })
        .collect();
    let mut out = vec![];
    for m in wire::members(&l, now_ms()) {
        // whoever left the room, or was sent out of it, isn't in its call
        let there = match <&UserId>::try_from(m.user.as_str()) {
            Ok(u) => room.get_member_no_sync(u).await.ok().flatten().is_none_or(|x| *x.membership() == MembershipState::Join),
            Err(_) => false,
        };
        if there {
            out.push(m);
        }
    }
    out
}

async fn who(room: &Room, id: &str) -> Person {
    let m = match <&UserId>::try_from(id) {
        Ok(u) => room.get_member_no_sync(u).await.ok().flatten(),
        Err(_) => None,
    };
    Person {
        id: id.into(),
        name: person(m.as_ref().and_then(|m| m.display_name()), id),
        avatar: m.as_ref().and_then(|m| m.avatar_url()).map(|u| u.to_string()),
    }
}

async fn follow(l: Arc<Live>) {
    let mut updates = l.client.subscribe_to_all_room_updates();
    let everywhere = |l: &Live| -> HashSet<OwnedRoomId> { l.client.joined_rooms().iter().map(|r| r.room_id().to_owned()).collect() };
    let mut dirty = everywhere(&l);
    let mut told: Vec<Going> = vec![];
    loop {
        let mut news = false;
        for id in dirty.drain() {
            let now = match l.client.get_room(&id) {
                Some(r) => read(&r).await,
                None => vec![],
            };
            news |= l.calls.put(id, now);
        }
        if news {
            l.calls.turn.send_modify(|t| *t += 1);
        }
        let all: Vec<(OwnedRoomId, Vec<Member>)> = l.calls.rooms.lock().map(|r| r.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
        if news {
            let mut list = vec![];
            for (id, members) in &all {
                if let Some(r) = l.client.get_room(id) {
                    list.push(going(&l, &r, members).await);
                }
            }
            list.sort_by(|a, b| (a.since, &a.room).cmp(&(b.since, &b.room)));
            if list != told {
                told = list.clone();
                tell(Event::Calls(l.id.clone(), list));
            }
        }
        // somebody whose time is over leaves by themselves
        let next = all.iter().flat_map(|(_, m)| m.iter().map(|m| m.until)).min();
        let pause = next.map(|t| (t - now_ms()).clamp(500, 3_600_000)).unwrap_or(3_600_000);
        tokio::select! {
            r = updates.recv() => match r {
                Ok(u) => {
                    dirty.extend(u.left.keys().cloned());
                    for (id, r) in &u.joined {
                        let state = match &r.state {
                            matrix_sdk::sync::State::Before(l) | matrix_sdk::sync::State::After(l) => l,
                        };
                        let ours = |json: &str| json.contains(wire::MEMBER) || json.contains("m.room.member");
                        if state.iter().any(|e| ours(e.json().get())) || r.timeline.events.iter().any(|e| ours(e.raw().json().get())) {
                            dirty.insert(id.clone());
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => dirty = everywhere(&l),
                Err(_) => return,
            },
            _ = tokio::time::sleep(Duration::from_millis(pause as u64)) => dirty.extend(all.into_iter().map(|x| x.0)),
        }
    }
}

async fn going(l: &Live, room: &Room, members: &[Member]) -> Going {
    let mut people: Vec<Person> = vec![];
    for m in members {
        if !people.iter().any(|p| p.id == m.user) {
            people.push(who(room, &m.user).await);
        }
    }
    let device = l.client.device_id().map(|d| d.to_string()).unwrap_or_default();
    Going {
        room: room.room_id().to_string(),
        people,
        since: members.iter().map(|m| m.since).min().unwrap_or(0) / 1000,
        elsewhere: members.iter().any(|m| m.user == l.user.as_str() && m.device != device),
    }
}

/// A Tubcal that was closed in the middle of a call still stands in the room as if
/// it were there: it says that it left.
async fn sweep(l: Arc<Live>) {
    for _ in 0..600 {
        if l.line() == Line_::Running {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    tokio::time::sleep(Duration::from_secs(4)).await;
    let Some(device) = l.client.device_id().map(|d| d.to_string()) else { return };
    let all: Vec<OwnedRoomId> = l.calls.rooms.lock().map(|r| r.iter().filter(|(_, m)| m.iter().any(|m| m.user == l.user.as_str() && m.device == device)).map(|x| x.0.clone()).collect()).unwrap_or_default();
    for id in all {
        #[cfg(not(phone))]
        if session::is_in(&l.id, &id) {
            continue;
        }
        if let Some(r) = l.client.get_room(&id) {
            let _ = r.send_state_event_raw(wire::MEMBER, &wire::state_key(l.user.as_str(), &device), serde_json::json!({})).await;
        }
    }
}

/// It came encrypted, from a device of the person who says they wrote it.
fn genuine(i: Option<&EncryptionInfo>) -> bool {
    i.is_some_and(|i| i.verification_state != VerificationState::Unverified(VerificationLevel::MismatchedSender))
}

/// An event a call is made of. The room's list of news leaves them to this file.
pub fn is_ours(json: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct Kind {
        #[serde(rename = "type")]
        kind: String,
    }
    let kind = serde_json::from_str::<Kind>(json).map(|k| k.kind).unwrap_or_default();
    wire::is_ring(&kind) || wire::is_decline(&kind) || kind == wire::MEMBER || kind.starts_with("m.call.")
}

/// Hears it ring.
fn listen(live: &Arc<Live>) {
    let w = Arc::downgrade(live);
    live.client.add_event_handler(move |raw: Raw<AnySyncMessageLikeEvent>, room: Room, info: Option<EncryptionInfo>| {
        let w = w.clone();
        async move {
            let Some(l) = w.upgrade() else { return };
            let kind = raw.get_field::<String>("type").ok().flatten().unwrap_or_default();
            if info.is_none() && kind == "m.room.encrypted" {
                // a ring whose key is still on the way. Only looked for where a call is
                let at = raw.get_field::<i64>("origin_server_ts").ok().flatten().unwrap_or(0);
                if now_ms() - at > wire::RINGS {
                    return;
                }
                drop(l);
                engine::go(async move {
                    let raw = raw.cast_unchecked::<OriginalSyncRoomEncryptedEvent>();
                    for pause in [700, 1500, 3000, 6000, 12_000] {
                        tokio::time::sleep(Duration::from_millis(pause)).await;
                        let Some(l) = w.upgrade() else { return };
                        if l.calls.of(room.room_id()).is_empty() {
                            return;
                        }
                        if let Ok(e) = room.decrypt_event(&raw, None).await
                            && let Some(i) = e.encryption_info()
                        {
                            heard(&l, &room, e.raw().json().get(), Some(i)).await;
                            return;
                        }
                    }
                });
                return;
            }
            if is_ours(raw.json().get()) {
                heard(&l, &room, raw.json().get(), info.as_ref()).await;
            }
        }
    });
}

async fn heard(l: &Arc<Live>, room: &Room, json: &str, info: Option<&EncryptionInfo>) {
    // where messages are encrypted, one that isn't is nobody's word but the server's
    if room.encryption_state().is_encrypted() && !genuine(info) {
        return;
    }
    let Ok(e) = serde_json::from_str::<Value>(json) else { return };
    let (Some(kind), Some(sender)) = (e["type"].as_str(), e["sender"].as_str()) else { return };
    let mine = sender == l.user.as_str();
    if wire::is_decline(kind) {
        let about = e["content"]["m.relates_to"]["event_id"].as_str().unwrap_or_default();
        if mine {
            let _ = REFUSED.send(about.into());
        }
        #[cfg(not(phone))]
        if !mine {
            session::refused(&l.id, room.room_id(), about, sender);
        }
        return;
    }
    let Ok(from) = <&UserId>::try_from(sender) else { return };
    if mine || l.client.is_user_ignored(from).await || room.cached_user_defined_notification_mode() == Some(RoomNotificationMode::Mute) {
        return;
    }
    if wire::is_ring(kind) {
        if let Some(r) = wire::rung(&e, l.user.as_str()) {
            let (l, room) = (l.clone(), room.clone());
            engine::go(async move { ringing(l, room, r).await });
        }
    } else if kind == wire::OLD {
        let sent = e["origin_server_ts"].as_i64().unwrap_or(0);
        let lasts = e["content"]["lifetime"].as_i64().unwrap_or(60_000).clamp(0, 120_000);
        if now_ms() < sent + lasts {
            let p = who(room, sender).await;
            tell(Event::Notice(Notice {
                account: l.id.clone(),
                room: room.room_id().to_string(),
                room_name: clean(&name_of(room.cached_display_name())),
                who: p.name,
                direct: room.is_dm(),
                words: "Is calling from an app that Tubcal can’t talk to. Ask them to call with Element X, or write to them.".into(),
                invite: false,
            }));
        }
    }
}

/// From the first ring until it's answered, given up or over.
async fn ringing(l: Arc<Live>, room: Room, r: wire::Rung) {
    let mut refused = REFUSED.subscribe();
    let inside = |m: &[Member]| m.iter().any(|m| m.user == l.user.as_str());
    let calling = |m: &[Member]| m.iter().any(|m| m.event == r.about || m.user == r.sender);
    // the room may say a moment later that they're there
    let mut there = l.calls.of(room.room_id());
    for _ in 0..12 {
        if calling(&there) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
        there = l.calls.of(room.room_id());
    }
    if !calling(&there) || inside(&there) || now_ms() >= r.until {
        return;
    }
    let direct = room.compute_is_dm().await.unwrap_or(false) && room.active_members_count() <= 2;
    let ring = Ring {
        account: l.id.clone(),
        room: room.room_id().to_string(),
        room_name: clean(&name_of(room.cached_display_name())),
        id: r.event.clone(),
        who: who(&room, &r.sender).await,
        direct,
        loud: r.loud,
        video: r.video,
    };
    tell(Event::Ring(ring));
    if !r.loud {
        return;
    }
    let mut turn = l.calls.turn.subscribe();
    loop {
        let left = r.until - now_ms();
        let there = l.calls.of(room.room_id());
        // the one who called may give up while others are still in
        if left <= 0 || there.is_empty() || inside(&there) || (direct && !calling(&there)) {
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(left as u64)) => {}
            x = turn.changed() => if x.is_err() { break },
            x = refused.recv() => if x.is_ok_and(|x| x == r.event) { break },
        }
    }
    tell(Event::Quiet(r.event));
}

/// You don't want to. Everybody in the conversation is told, as the ring was.
pub async fn refuse(account: String, room: String, ring: String) -> Result<(), String> {
    let _ = REFUSED.send(ring.clone());
    let l = engine::need(&account)?;
    let room = l.room(&room)?;
    room.send_raw(wire::DECLINE, wire::decline(&ring)).await.map(|_| ()).map_err(|e| engine::words(&e))
}

/// Whether you may be in a call here: whoever runs the room says so.
pub async fn allowed(l: &Live, room: &Room) -> bool {
    match room.power_levels().await {
        Ok(p) => p.user_can_send_state(&l.user, StateEventType::from(wire::MEMBER)),
        Err(_) => true,
    }
}

/// Whether the others can't be in a call here and you could change that.
pub async fn shut(account: String, room: String) -> bool {
    let Ok((l, room)) = engine::need(&account).and_then(|l| l.room(&room).map(|r| (l, r))) else { return false };
    let Ok(p) = room.power_levels().await else { return false };
    p.users_default < p.for_state(StateEventType::from(wire::MEMBER)) && p.user_can_send_state(&l.user, StateEventType::RoomPowerLevels)
}

pub async fn allow(account: String, room: String) -> Result<(), String> {
    let l = engine::need(&account)?;
    let id = l.room(&room)?.room_id().to_owned();
    let_in(&l, id).await
}

/// Lets everybody in a room be in its calls: a room starts out with only its
/// moderators allowed to.
pub async fn let_in(l: &Live, room: OwnedRoomId) -> Result<(), String> {
    let q = get_state_event_for_key::v3::Request::new(room.clone(), StateEventType::RoomPowerLevels, String::new());
    let now = l.client.send(q).await.map_err(|e| engine::http_words(&e))?;
    let now: Value = serde_json::from_str(now.event_or_content.get()).map_err(|_| "The room’s permissions can’t be read.")?;
    let Some(new) = open_to_all(now) else { return Ok(()) };
    let new = Raw::new(&new).map_err(|e| e.to_string())?.cast_unchecked();
    let q = send_state_event::v3::Request::new_raw(room, StateEventType::RoomPowerLevels, String::new(), new);
    l.client.send(q).await.map(|_| ()).map_err(|e| engine::http_words(&e))
}

/// The permissions with calls open to everybody, or nothing when they are.
fn open_to_all(mut levels: Value) -> Option<Value> {
    let o = levels.as_object_mut()?;
    let all = o.get("users_default").and_then(Value::as_i64).unwrap_or(0);
    let state = o.get("state_default").and_then(Value::as_i64).unwrap_or(50);
    let events = o.entry("events").or_insert_with(|| json!({})).as_object_mut()?;
    if events.get(wire::MEMBER).and_then(Value::as_i64).unwrap_or(state) <= all {
        return None;
    }
    events.insert(wire::MEMBER.into(), json!(all));
    Some(levels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_may_be_let_into_a_rooms_calls() {
        let was = json!({ "users": { "@a:x": 100 }, "events": { "m.room.name": 50 }, "state_default": 50 });
        let new = open_to_all(was).unwrap();
        assert_eq!(new, json!({ "users": { "@a:x": 100 }, "events": { "m.room.name": 50, wire::MEMBER: 0 }, "state_default": 50 }));
        assert!(open_to_all(new).is_none());
        assert!(open_to_all(json!({ "state_default": 0 })).is_none());
        assert_eq!(open_to_all(json!({ "users_default": 10 })).unwrap()["events"][wire::MEMBER], 10);
        assert!(open_to_all(json!([])).is_none());
    }

    #[test]
    fn a_message_about_calls_is_still_a_message() {
        assert!(is_ours(r#"{"type":"m.rtc.notification","content":{}}"#));
        assert!(is_ours(r#"{"type":"m.call.invite","content":{}}"#));
        assert!(!is_ours(r#"{"type":"m.room.message","content":{"body":"\"type\":\"m.call.invite\" org.matrix.msc4310.rtc.decline"}}"#));
        assert!(!is_ours("nothing"));
    }

    #[test]
    fn a_board_says_when_something_changed() {
        let b = Board::default();
        let room: OwnedRoomId = matrix_sdk::ruma::owned_room_id!("!r:x");
        let m = Member { user: "@a:x".into(), device: "D".into(), id: "i".into(), event: "$e".into(), since: 1, until: 2, video: false, carriers: vec![] };
        assert!(!b.put(room.clone(), vec![]));
        assert!(b.put(room.clone(), vec![m.clone()]));
        assert!(!b.put(room.clone(), vec![m]));
        assert_eq!(b.of(&room).len(), 1);
        assert!(b.put(room.clone(), vec![]));
        assert!(b.of(&room).is_empty());
    }
}

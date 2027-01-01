//! What one device says to another without the conversation keeping it: who's
//! watching, and how far. It goes encrypted from device to device, as the keys of a
//! call do, and only to and from people who are in the conversation it's about.

use super::engine::{self, Event, Live, rules, session_words, tell, words};
use super::rooms::person;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::EncryptionInfo;
use matrix_sdk::encryption::identities::Device;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::{AnyToDeviceEvent, AnyToDeviceEventContent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{DeviceId, UserId};
use matrix_sdk_base::crypto::CollectStrategy;
use serde_json::{Value, json, value::to_raw_value};
use std::sync::Arc;
use std::time::Instant;

const KIND: &str = "io.github.shio_t0.tubcal.whisper";

#[derive(Clone, Debug)]
pub struct Whisper {
    pub account: String,
    pub room: String,
    pub who: String,
    pub device: String,
    pub name: String,
    pub avatar: Option<String>,
    /// When it got here.
    pub came: Instant,
    pub body: Value,
}

/// Somebody, on one device of theirs.
pub type At = (String, String);

/// How many it's said to at once: more aren't watching.
const MOST: usize = 64;

/// This device, as the others know it.
pub fn me(account: &str) -> Option<At> {
    let l = engine::live(account)?;
    Some((l.user.to_string(), l.client.device_id()?.to_string()))
}

/// A device of somebody's. One that's new, or of somebody never written to, is asked
/// for first.
pub async fn device(l: &Live, user: &str, device: &str) -> Option<Device> {
    let u = <&UserId>::try_from(user).ok()?;
    let d = <&DeviceId>::from(device);
    let e = l.client.encryption();
    if let Ok(Some(d)) = e.get_device(u, d).await {
        return Some(d);
    }
    let _ = e.request_user_identity(u).await;
    e.get_device(u, d).await.ok().flatten()
}

async fn member(room: &Room, who: &str) -> Option<matrix_sdk::room::RoomMember> {
    let u = <&UserId>::try_from(who).ok()?;
    let m = match room.get_member_no_sync(u).await {
        Ok(Some(m)) => m,
        _ => room.get_member(u).await.ok()??,
    };
    (*m.membership() == MembershipState::Join).then_some(m)
}

pub fn listen(live: &Arc<Live>) {
    let w = Arc::downgrade(live);
    live.client.add_event_handler(move |raw: Raw<AnyToDeviceEvent>, info: Option<EncryptionInfo>| {
        let w = w.clone();
        let came = Instant::now();
        async move {
            if raw.get_field::<String>("type").ok().flatten().as_deref() != Some(KIND) {
                return;
            }
            // one that came in the clear could be anybody's
            let (Some(l), Some(i)) = (w.upgrade(), info) else { return };
            let (Ok(Some(sender)), Ok(Some(c))) = (raw.get_field::<String>("sender"), raw.get_field::<Value>("content")) else { return };
            let Some(device) = i.sender_device.filter(|_| i.sender.as_str() == sender) else { return };
            let Some(room) = c["room"].as_str().and_then(|r| l.room(r).ok()) else { return };
            if !c["body"].is_object() || l.client.is_user_ignored(&i.sender).await {
                return;
            }
            let Some(m) = member(&room, &sender).await else { return };
            tell(Event::Whisper(Whisper {
                account: l.id.clone(),
                room: room.room_id().to_string(),
                name: person(m.display_name(), &sender),
                avatar: m.avatar_url().map(|u| u.to_string()),
                who: sender,
                device: device.to_string(),
                came,
                body: c["body"].clone(),
            }));
        }
    });
}

/// Says it to each, and answers with those it couldn't be said to: they left the
/// conversation, or nobody confirmed the device and your settings keep to confirmed ones.
pub async fn say(account: String, room: String, to: Vec<At>, body: Value) -> Result<Vec<At>, String> {
    let l = engine::need(&account)?;
    let room = l.room(&room)?;
    let (mut devices, mut shut) = (vec![], vec![]);
    for at in to.into_iter().take(MOST) {
        let found = if member(&room, &at.0).await.is_some() { device(&l, &at.0, &at.1).await } else { None };
        match found {
            Some(d) => devices.push(d),
            None => shut.push(at),
        }
    }
    if devices.is_empty() {
        return Ok(shut);
    }
    let content = json!({ "room": room.room_id(), "body": body });
    let raw: Raw<AnyToDeviceEventContent> = Raw::from_json(to_raw_value(&content).map_err(|e| e.to_string())?);
    let how = if rules().strict { CollectStrategy::IdentityBasedStrategy } else { CollectStrategy::AllDevices };
    match l.client.encryption().encrypt_and_send_raw_to_device(devices.iter().collect(), KIND, raw, how).await {
        Ok(failed) => {
            shut.extend(failed.into_iter().map(|(u, d)| (u.to_string(), d.to_string())));
            Ok(shut)
        }
        Err(e) => {
            let e = words(&e);
            match session_words(&e) {
                Some(w) => Err(w.into()),
                None => Err(e),
            }
        }
    }
}

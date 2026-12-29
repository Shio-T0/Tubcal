//! Letters: what another module (Minigames) says to a friend's Tubcal, inside a
//! conversation the two already have. A letter is an encrypted event of a kind
//! of its own, which no program shows, or a message whose words anybody can read
//! with the letter beside them.
//!
//! Only encrypted conversations of two carry them.

use super::engine::{self, Event, Live, tell, words};
use super::rooms::person;
use super::verify;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::{EncryptionInfo, VerificationLevel, VerificationState};
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::events::room::encrypted::OriginalSyncRoomEncryptedEvent;
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedUserId, RoomId, UInt};
use matrix_sdk::send_queue::LocalEchoContent;
use serde_json::{Value, json, value::to_raw_value};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const KIND: &str = "io.github.shio_t0.tubcal.letter";
/// How far back a look goes, in events.
const LOOK: u32 = 60;

/// Somebody here reads letters. Without them nothing is looked through.
static WANTED: AtomicBool = AtomicBool::new(false);

pub fn want(yes: bool) {
    WANTED.store(yes, Ordering::Relaxed);
}

/// An event with a letter that somebody here reads.
pub fn for_another(json: &str) -> bool {
    WANTED.load(Ordering::Relaxed) && json.contains(KIND)
}

#[derive(Clone, Debug)]
pub struct Letter {
    pub account: String,
    pub room: String,
    pub sender: String,
    pub name: String,
    pub mine: bool,
    pub at: i64,
    pub body: Value,
}

/// The letter in an event's content, if there's one.
fn within(kind: &str, content: &Value) -> Option<Value> {
    match kind {
        KIND => content.get("letter"),
        "m.room.message" => content.get(KIND),
        _ => None,
    }
    .filter(|l| l.is_object())
    .cloned()
}

/// It came encrypted, from a device of the person who says they wrote it. An
/// event the server made up isn't.
fn genuine(i: Option<&EncryptionInfo>) -> bool {
    i.is_some_and(|i| i.verification_state != VerificationState::Unverified(VerificationLevel::MismatchedSender))
}

/// The one that comes with a message in the open conversation.
pub fn beside(raw: &Raw<AnySyncTimelineEvent>, info: Option<&EncryptionInfo>) -> Option<Value> {
    if !raw.json().get().contains(KIND) || !genuine(info) {
        return None;
    }
    within("m.room.message", &raw.get_field::<Value>("content").ok()??)
}

fn of_two(room: &Room) -> bool {
    room.active_members_count() <= 2 && room.encryption_state().is_encrypted()
}

async fn read(live: &Live, room: &Room, json: &str, info: Option<&EncryptionInfo>) -> Option<Letter> {
    if !json.contains(KIND) || !genuine(info) || !of_two(room) {
        return None;
    }
    let e: Value = serde_json::from_str(json).ok()?;
    let body = within(e["type"].as_str()?, &e["content"])?;
    let sender: OwnedUserId = e["sender"].as_str()?.try_into().ok()?;
    let mine = sender == live.user;
    if !mine && live.client.is_user_ignored(&sender).await {
        return None;
    }
    let who = room.get_member_no_sync(&sender).await.ok().flatten();
    Some(Letter {
        account: live.id.clone(),
        room: room.room_id().to_string(),
        name: person(who.as_ref().and_then(|m| m.display_name()), sender.as_str()),
        sender: sender.to_string(),
        mine,
        at: e["origin_server_ts"].as_i64()? / 1000,
        body,
    })
}

/// Listens for them for as long as the account runs.
pub fn watch(live: &Arc<Live>) {
    let w = Arc::downgrade(live);
    live.client.add_event_handler(move |raw: Raw<AnySyncMessageLikeEvent>, room: Room, info: Option<EncryptionInfo>| {
        let w = w.clone();
        async move {
            if !WANTED.load(Ordering::Relaxed) {
                return;
            }
            let Some(l) = w.upgrade() else { return };
            if info.is_none() && of_two(&room) && raw.get_field::<String>("type").ok().flatten().as_deref() == Some("m.room.encrypted") {
                // its key is still on the way
                drop(l);
                engine::go(async move {
                    let raw = raw.cast_unchecked::<OriginalSyncRoomEncryptedEvent>();
                    for pause in [1, 3, 8, 20, 60] {
                        tokio::time::sleep(Duration::from_secs(pause)).await;
                        let Some(l) = w.upgrade() else { return };
                        if let Ok(e) = room.decrypt_event(&raw, None).await
                            && let Some(i) = e.encryption_info()
                        {
                            if let Some(x) = read(&l, &room, e.raw().json().get(), Some(i)).await {
                                tell(Event::Letters(vec![x]));
                            }
                            return;
                        }
                    }
                });
                return;
            }
            if let Some(x) = read(&l, &room, raw.json().get(), info.as_ref()).await {
                tell(Event::Letters(vec![x]));
            }
        }
    });
}

/// The letters among the last things said, the oldest first.
pub async fn look(account: String, room: String) -> Result<Vec<Letter>, String> {
    let l = engine::need(&account)?;
    let room = l.room(&room)?;
    let mut o = MessagesOptions::backward();
    o.limit = UInt::from(LOOK);
    let m = room.messages(o).await.map_err(|e| words(&e))?;
    let mut out = vec![];
    for e in m.chunk.iter().rev() {
        if let Some(x) = read(&l, &room, e.raw().json().get(), e.encryption_info().map(|i| &**i)).await {
            out.push(x);
        }
    }
    Ok(out)
}

pub async fn send(account: String, room: String, body: Value, said: Option<String>) -> Result<(), String> {
    let l = engine::need(&account)?;
    let room = l.room(&room)?;
    if !of_two(&room) {
        return Err("That’s no longer an encrypted one-to-one conversation.".into());
    }
    if verify::held(&l, &room).await {
        return Err(verify::HELD.into());
    }
    let (kind, content) = match said {
        Some(w) => ("m.room.message", json!({ "msgtype": "m.text", "body": w, "m.mentions": {}, KIND: body })),
        None => (KIND, json!({ "letter": body })),
    };
    let raw = Raw::from_json(to_raw_value(&content).map_err(|e| e.to_string())?);
    room.send_queue().send_raw(raw, kind.into()).await.map_err(|e| engine::short(&e.to_string()))?;
    Ok(())
}

/// A letter that can't go out would hold up everything written after it in that
/// conversation, and nobody sees it there. It's taken out, and whoever wrote it
/// hears of it.
pub async fn unstick(live: &Live, only: Option<(&RoomId, &matrix_sdk::Error)>) {
    let Ok(all) = live.client.send_queue().local_echoes().await else { return };
    for (id, echoes) in all {
        if only.is_some_and(|(o, _)| o != id) {
            continue;
        }
        let mut stuck = false;
        for e in echoes {
            let LocalEchoContent::Event { serialized_event, send_handle, send_error: Some(_) } = e.content else { continue };
            let (raw, kind) = serialized_event.raw();
            let here = raw.json().get().parse::<Value>().is_ok_and(|c| within(kind, &c).is_some());
            stuck |= here && send_handle.abort().await.unwrap_or(false);
        }
        if stuck {
            let why = only.map(|(_, e)| words(e)).unwrap_or_default();
            tell(Event::Unsent { account: live.id.clone(), room: id.to_string(), why });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_is_found_in_both_kinds_of_event() {
        let l = json!({ "game": "chess", "id": "x" });
        assert_eq!(within(KIND, &json!({ "letter": l })), Some(l.clone()));
        assert_eq!(within("m.room.message", &json!({ "msgtype": "m.text", "body": "a", KIND: l })), Some(l.clone()));
        assert_eq!(within("m.room.message", &json!({ "body": KIND })), None);
        assert_eq!(within("m.room.message", &json!({ KIND: "words" })), None);
        assert_eq!(within("m.sticker", &json!({ KIND: l })), None);
    }

    #[test]
    fn a_letter_that_was_not_encrypted_is_nobody_s() {
        assert!(!genuine(None));
        let raw = Raw::<AnySyncTimelineEvent>::from_json_string(json!({ "type": "m.room.message", "content": { KIND: { "id": "x" } } }).to_string()).unwrap();
        assert!(beside(&raw, None).is_none());
    }
}

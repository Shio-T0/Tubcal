//! The messages kept on this computer, looked through without asking the
//! server. What's in the encrypted store is what was read, or what came while
//! Tubcal was open: older messages the server has aren't in it.

use super::engine::{self, Live};
use super::rooms::person;
use super::{send, talk, verify};
use matrix_sdk::Room;
use matrix_sdk_base::cross_process_lock::MappedCrossProcessLockState;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::events::room::message::{MessageType, OriginalSyncRoomMessageEvent, Relation, SyncRoomMessageEvent};
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};
use std::collections::HashMap;
use std::sync::Arc;
use tubcal_core::ask::{fit, fold, stem};

/// Rooms looked through at most, the latest first, and messages in each.
const ROOMS: usize = 80;
const EACH: usize = 4000;

#[derive(Clone, Debug)]
pub struct Said {
    pub account: String,
    pub room: String,
    pub event: String,
    pub who: String,
    pub mine: bool,
    pub at: i64,
    pub words: String,
    pub score: f32,
}

/// The newest thing of a room that's here, of one kind or any: who did it, and when.
pub async fn newest(l: &Live, room: &Room, kind: Option<&str>) -> Option<(OwnedUserId, i64)> {
    let store = match l.client.event_cache_store().lock().await.ok()? {
        MappedCrossProcessLockState::Clean(s) | MappedCrossProcessLockState::Dirty(s) => s,
    };
    let all = store.get_room_events(room.room_id(), kind, None).await.ok()?;
    all.iter().filter_map(|e| Some((e.sender()?, i64::from(e.timestamp()?.as_secs())))).max_by_key(|x| x.1)
}

/// The messages of a room that are here, the oldest first, as they stand after
/// their edits. Nobody you ignore is in it.
async fn messages(l: &Live, room: &Room) -> Vec<(OwnedUserId, String, i64, MessageType)> {
    let Ok(lock) = l.client.event_cache_store().lock().await else { return vec![] };
    let store = match lock {
        MappedCrossProcessLockState::Clean(s) | MappedCrossProcessLockState::Dirty(s) => s,
    };
    let Ok(all) = store.get_room_events(room.room_id(), Some("m.room.message"), None).await else { return vec![] };
    drop(store);
    let mut said: Vec<OriginalSyncRoomMessageEvent> = Vec::new();
    let mut edits: HashMap<_, (i64, OwnedUserId, MessageType)> = HashMap::new();
    for e in all {
        let Ok(AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(SyncRoomMessageEvent::Original(m)))) = e.raw().deserialize() else { continue };
        if let Some(Relation::Replacement(r)) = &m.content.relates_to {
            let at = i64::from(m.origin_server_ts.get());
            let last = edits.entry(r.event_id.clone()).or_insert((0, m.sender.clone(), r.new_content.msgtype.clone()));
            if at >= last.0 {
                *last = (at, m.sender.clone(), r.new_content.msgtype.clone());
            }
            continue;
        }
        said.push(m);
    }
    said.sort_by_key(|m| m.origin_server_ts);
    let skip = said.len().saturating_sub(EACH);
    let mut ignored: HashMap<OwnedUserId, bool> = HashMap::new();
    let mut out = Vec::with_capacity(said.len() - skip);
    for m in said.into_iter().skip(skip) {
        if !ignored.contains_key(&m.sender) {
            let yes = l.client.is_user_ignored(&m.sender).await;
            ignored.insert(m.sender.clone(), yes);
        }
        if ignored[&m.sender] {
            continue;
        }
        // only the one who wrote it changes it
        let now = edits.remove(&m.event_id).filter(|(_, who, _)| *who == m.sender).map(|(_, _, t)| t).unwrap_or(m.content.msgtype);
        out.push((m.sender, m.event_id.to_string(), i64::from(m.origin_server_ts.get()) / 1000, now));
    }
    out
}

async fn name(room: &Room, who: &OwnedUserId, known: &mut HashMap<OwnedUserId, String>) -> String {
    if let Some(n) = known.get(who) {
        return n.clone();
    }
    let m = room.get_member_no_sync(who).await.ok().flatten();
    let n = person(m.as_ref().and_then(|m| m.display_name()), who.as_str());
    known.insert(who.clone(), n.clone());
    n
}

/// What was said with these words in it, the best fit first. `rooms` is
/// (account, room, its name), the latest first.
pub async fn search(rooms: Vec<(String, String, String)>, words: Vec<String>, since: i64, most: usize) -> Vec<Said> {
    let one = |(account, id, title): (String, String, String)| {
        let words = &words;
        async move {
            let (Ok(l), mut out) = (engine::need(&account), Vec::new()) else { return vec![] };
            let Ok(room) = l.room(&id) else { return vec![] };
            let mut names = HashMap::new();
            for (who, event, at, t) in messages(&l, &room).await {
                if at < since {
                    continue;
                }
                let said = talk::message_words(&t);
                // a name costs a look, so only for what might fit
                let folded = fold(&said);
                let near = words.iter().any(|w| folded.contains(stem(w)) || fold(&title).contains(w.as_str()) || fold(who.as_str()).contains(w.as_str()));
                if !near {
                    continue;
                }
                let mine = who == l.user;
                let shown = name(&room, &who, &mut names).await;
                // the words count, and who said them or where only besides
                if fit(words, "", "", &said) <= 0.0 && words.len() > 1 {
                    continue;
                }
                let score = fit(words, "", &format!("{shown} {title}"), &said);
                if score > 0.0 {
                    out.push(Said { account: account.clone(), room: id.clone(), event, who: shown, mine, at, words: said, score });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.at.cmp(&a.at)));
            // a room where it's all about one thing leaves space for others
            out.truncate(3);
            out
        }
    };
    let all = futures_util::future::join_all(rooms.into_iter().take(ROOMS).map(one)).await;
    let mut out: Vec<Said> = all.into_iter().flatten().collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.at.cmp(&a.at)));
    out.truncate(most);
    out
}

/// A stretch of a conversation: around a message, or its end.
pub async fn stretch(account: String, room: String, around: Option<String>, most: usize) -> Result<Vec<Said>, String> {
    let l: Arc<Live> = engine::need(&account)?;
    let r = l.room(&room)?;
    let all = messages(&l, &r).await;
    let end = match around.and_then(|e| all.iter().position(|m| m.1 == e)) {
        Some(i) => (i + most / 2).min(all.len()),
        None => all.len(),
    };
    let mut names = HashMap::new();
    let mut out = Vec::new();
    for (who, event, at, t) in &all[end.saturating_sub(most)..end] {
        out.push(Said {
            account: account.clone(),
            room: room.clone(),
            event: event.clone(),
            who: name(&r, who, &mut names).await,
            mine: *who == l.user,
            at: *at,
            words: talk::message_words(t),
            score: 0.0,
        });
    }
    Ok(out)
}

/// Sends a message to a conversation that isn't open.
pub async fn write(account: String, room: String, text: String) -> Result<(), String> {
    let l = engine::need(&account)?;
    let r = l.room(&room)?;
    if verify::held(&l, &r).await {
        return Err(verify::HELD.into());
    }
    let content = send::compose(&send::Draft { text, names: vec![] });
    r.send_queue().send(matrix_sdk::ruma::events::room::message::RoomMessageEventContent::from(content).into()).await.map_err(|e| engine::short(&e.to_string()))?;
    Ok(())
}

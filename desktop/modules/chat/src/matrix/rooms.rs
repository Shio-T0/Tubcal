//! The conversations of an account, as cards for the list, and its spaces.

use super::engine::{self, Event, Live, Notice, tell};
use super::talk::sum_up;
use futures_util::StreamExt;
use matrix_sdk::Room;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};
use matrix_sdk::{RoomDisplayName, RoomState};
use matrix_sdk_ui::spaces::SpaceService;
use matrix_sdk_ui::timeline::{LatestEventValue, LatestEventValueLocalState, RoomExt, TimelineDetails, TimelineItemContent};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// How the newest message is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Going {
    #[default]
    Here,
    Sending,
    Failed,
}

/// Whose notifications come through.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Ring {
    #[default]
    All,
    Mentions,
    Never,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Invite {
    pub name: String,
    pub id: String,
}

/// A conversation in the list.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Card {
    pub account: String,
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    /// Between you and one other person.
    pub direct: bool,
    /// A space. It has a card only while you're invited to it.
    pub space: bool,
    pub other: Option<String>,
    pub encrypted: bool,
    pub public: bool,
    /// Who's in it or invited, and who's in it.
    pub members: u64,
    pub joined: u64,
    pub topic: String,
    pub alias: Option<String>,
    /// Messages you haven't read; those that ring; those that name you.
    pub unread: u64,
    pub rings: u64,
    pub mentions: u64,
    pub marked: bool,
    /// Seconds.
    pub at: i64,
    pub who: String,
    pub mine: bool,
    pub words: String,
    /// Not a message: something that happened there.
    pub noted: bool,
    pub going: Going,
    pub favourite: bool,
    pub low: bool,
    pub ring: Ring,
    pub invite: Option<Invite>,
    /// The room moved: where to.
    pub moved: Option<String>,
}

/// A space: a group of rooms somebody arranged.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Space {
    pub account: String,
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    /// Every room under it that you're in, however deep.
    pub rooms: Vec<String>,
}

pub fn name_of(n: Option<RoomDisplayName>) -> String {
    match n {
        Some(RoomDisplayName::Named(n) | RoomDisplayName::Aliased(n) | RoomDisplayName::Calculated(n)) => n,
        Some(RoomDisplayName::EmptyWas(n)) => n,
        _ => "Empty room".into(),
    }
}

/// A name somebody chose, fit to be shown in a line of ours: no control or
/// direction-changing characters, no blank names, no essays.
pub fn clean(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{00ad}'))
        .take(120)
        .collect();
    // joiners stay (emoji and some scripts need them), but not on their own
    if s.chars().all(|c| c == ' ' || matches!(c, '\u{200c}' | '\u{200d}')) {
        return String::new();
    }
    s.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A name to show for a person: theirs, or the first part of their ID.
pub fn person(name: Option<&str>, id: &str) -> String {
    let n = clean(name.unwrap_or_default());
    if n.is_empty() { id.trim_start_matches('@').split(':').next().unwrap_or(id).to_string() } else { n }
}

async fn card(live: &Live, room: &Room) -> Option<Card> {
    let state = room.state();
    if !matches!(state, RoomState::Joined | RoomState::Invited) || (room.is_space() && state != RoomState::Invited) {
        return None;
    }
    let mut c = Card { account: live.id.clone(), id: room.room_id().to_string(), ..Default::default() };
    c.name = match room.cached_display_name() {
        Some(n) => name_of(Some(n)),
        None => name_of(room.display_name().await.ok()),
    };
    c.name = clean(&c.name);
    c.space = room.is_space();
    c.direct = !c.space && room.compute_is_dm().await.unwrap_or(false) && room.active_members_count() <= 2;
    let heroes = room.heroes().await;
    if c.direct {
        c.other = heroes.first().map(|h| h.user_id.to_string()).or_else(|| room.direct_targets().into_iter().next().map(|t| t.to_string()));
    }
    c.avatar = room.avatar_url().or_else(|| if c.direct { heroes.first().and_then(|h| h.avatar_url.clone()) } else { None }).map(|u| u.to_string());
    c.encrypted = room.encryption_state().is_encrypted();
    c.public = room.is_public().unwrap_or(false);
    c.members = room.active_members_count();
    c.joined = room.joined_members_count();
    c.topic = clean_topic(&room.topic().unwrap_or_default());
    c.alias = room.canonical_alias().map(|a| a.to_string());
    if state == RoomState::Invited {
        let inv = room.invite_details().await.ok();
        let (id, name) = match &inv {
            Some(i) => (i.inviter_id.to_string(), person(i.inviter.as_ref().and_then(|m| m.display_name()), i.inviter_id.as_str())),
            None => (String::new(), "Somebody".into()),
        };
        c.invite = Some(Invite { name, id });
        if !engine::rules().invite_pictures {
            c.avatar = None;
        }
        c.at = room.latest_event_timestamp().map(|t| i64::from(t.as_secs())).unwrap_or(0);
        return Some(c);
    }
    c.unread = room.num_unread_messages();
    c.rings = room.num_unread_notifications();
    c.mentions = room.num_unread_mentions();
    c.marked = room.is_marked_unread();
    c.favourite = room.is_favourite();
    c.low = room.is_low_priority();
    c.ring = match room.cached_user_defined_notification_mode() {
        Some(RoomNotificationMode::Mute) => Ring::Never,
        Some(RoomNotificationMode::MentionsAndKeywordsOnly) => Ring::Mentions,
        _ => Ring::All,
    };
    c.moved = room.successor_room().map(|t| t.room_id.to_string());
    let me = live.user.as_str();
    match RoomExt::latest_event(room).await {
        LatestEventValue::Remote { timestamp, sender, is_own, profile, content } => {
            c.at = i64::from(timestamp.as_secs());
            c.mine = is_own;
            c.who = match &profile {
                TimelineDetails::Ready(p) => person(p.display_name.as_deref(), sender.as_str()),
                _ => person(None, sender.as_str()),
            };
            c.noted = !matches!(content, TimelineItemContent::MsgLike(_));
            c.words = sum_up(&content, &c.who, sender.as_str());
        }
        LatestEventValue::Local { timestamp, content, state, .. } => {
            c.at = i64::from(timestamp.as_secs());
            c.mine = true;
            c.words = sum_up(&content, "", me);
            c.going = match state {
                LatestEventValueLocalState::IsSending => Going::Sending,
                LatestEventValueLocalState::CannotBeSent => Going::Failed,
                LatestEventValueLocalState::HasBeenSent => Going::Here,
            };
        }
        _ => c.at = room.latest_event_timestamp().map(|t| i64::from(t.as_secs())).unwrap_or(0),
    }
    // the kit leaves out what it can't read: on a new device the last thing would be
    // somebody joining, or nothing at all
    if c.encrypted
        && (c.words.is_empty() || c.noted)
        && let Some((who, at)) = super::kept::newest(live, room, Some("m.room.encrypted")).await
        && at >= c.at
    {
        c.at = at;
        c.mine = who == me;
        c.noted = false;
        c.who = person(room.get_member_no_sync(&who).await.ok().flatten().and_then(|m| m.display_name().map(str::to_string)).as_deref(), who.as_str());
        c.words = "A message this device can’t read".into();
    }
    // one just made belongs at the top, not under everything
    if c.at == 0 {
        match super::kept::newest(live, room, None).await {
            Some((_, at)) => {
                c.at = at;
                if c.words.is_empty() {
                    c.noted = true;
                    c.words = "No messages yet".into();
                }
            }
            None => ask_newest(room),
        }
    }
    Some(c)
}

/// Nothing of a room is here, as after somebody in it isn't ignored any more: the
/// server is asked for its newest, once a minute at most. Its card follows by itself.
fn ask_newest(room: &Room) {
    static ASKED: Mutex<Vec<(OwnedRoomId, Instant)>> = Mutex::new(Vec::new());
    let id = room.room_id().to_owned();
    let Ok(mut l) = ASKED.lock() else { return };
    l.retain(|x| x.1.elapsed() < Duration::from_secs(60));
    if l.iter().any(|x| x.0 == id) {
        return;
    }
    l.push((id, Instant::now()));
    let room = room.clone();
    engine::go(async move {
        let client = room.client();
        if let Some(all) = client.event_cache()
            && let Ok((cache, _keep)) = all.room(room.room_id()).await
        {
            let _ = cache.pagination().run_backwards_once(20).await;
        }
    });
}

fn clean_topic(t: &str) -> String {
    t.lines().map(clean).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Keeps the cards up to date for as long as the account runs.
pub fn watch(live: &Arc<Live>) {
    let l = live.clone();
    live.keep(engine::go(async move { watch_rooms(l).await }));
    let l = live.clone();
    live.keep(engine::go(async move { watch_spaces(l).await }));
    let l = live.clone();
    live.keep(engine::go(async move { watch_notices(l).await }));
}

async fn watch_rooms(l: Arc<Live>) {
    let mut notable = l.client.room_info_notable_update_receiver();
    let mut updates = l.client.subscribe_to_all_room_updates();
    let mut queue = l.client.send_queue().subscribe();
    let mut cards: HashMap<OwnedRoomId, Card> = HashMap::new();
    let mut dirty: HashSet<OwnedRoomId> = HashSet::new();
    let mut all = true;
    let mut listening: HashSet<OwnedRoomId> = HashSet::new();
    loop {
        if all {
            dirty = l.client.rooms().iter().map(|r| r.room_id().to_owned()).collect();
            dirty.extend(cards.keys().cloned());
            all = false;
        }
        let mut changed = false;
        for id in dirty.drain() {
            let room = l.client.get_room(&id);
            // the newest message is only worked out for rooms somebody asks about
            if let Some(r) = &room
                && r.state() == RoomState::Joined
                && listening.insert(id.clone())
                && let Some(le) = l.client.latest_events().await
            {
                let _ = le.listen_to_room(&id).await;
            }
            let new = match &room {
                Some(r) => card(&l, r).await,
                None => None,
            };
            match new {
                Some(c) => {
                    if cards.get(&id) != Some(&c) {
                        cards.insert(id, c);
                        changed = true;
                    }
                }
                None => changed |= cards.remove(&id).is_some(),
            }
        }
        if changed {
            let list: Vec<Card> = cards.values().cloned().collect();
            if let Ok(mut c) = l.cards.lock() {
                *c = list.clone();
            }
            tell(Event::Rooms(l.id.clone(), list));
        }
        // wait for something, then a moment more for what comes with it
        let mut first = true;
        loop {
            let pause = if first { Duration::from_secs(3600) } else { Duration::from_millis(120) };
            tokio::select! {
                r = notable.recv() => match r {
                    Ok(u) => { dirty.insert(u.room_id); }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => all = true,
                    Err(_) => return,
                },
                r = updates.recv() => match r {
                    Ok(u) => dirty.extend(u.iter_all_room_ids().cloned()),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => all = true,
                    Err(_) => return,
                },
                r = queue.recv() => if let Ok(u) = r { dirty.insert(u.room_id); },
                _ = tokio::time::sleep(pause) => break,
            }
            first = false;
        }
    }
}

async fn watch_spaces(l: Arc<Live>) {
    let service = l.spaces.get_or_init(|| SpaceService::new(l.client.clone())).await;
    let (_, stream) = service.subscribe_to_space_filters().await;
    let mut stream = Box::pin(stream);
    loop {
        let list: Vec<Space> = service
            .space_filters()
            .await
            .into_iter()
            .filter(|f| f.level == 0)
            .map(|f| Space {
                account: l.id.clone(),
                id: f.space_room.room_id.to_string(),
                name: clean(&f.space_room.display_name),
                avatar: f.space_room.avatar_url.map(|u| u.to_string()),
                rooms: f.descendants.iter().map(|r| r.to_string()).collect(),
            })
            .collect();
        let new = l.trees.lock().map(|mut t| { let n = *t != list; *t = list.clone(); n }).unwrap_or(false);
        if new {
            tell(Event::Spaces(l.id.clone(), list));
        }
        if stream.next().await.is_none() {
            return;
        }
    }
}

/// What the account's own rules say is worth telling. They're worked out here,
/// from the decrypted message: the server never sees it.
async fn watch_notices(l: Arc<Live>) {
    let id = l.id.clone();
    // what waited while Tubcal was closed is in the list, not shouted
    let started = SystemTime::now() - Duration::from_secs(60);
    l.client
        .register_notification_handler(move |n, room, client| {
            let id = id.clone();
            async move {
                use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent as E;
                let direct = room.is_dm();
                let room_name = clean(&name_of(room.cached_display_name()));
                let mut out = Notice { account: id, room: room.room_id().to_string(), room_name, who: String::new(), direct, words: String::new(), invite: false };
                match n.event {
                    E::Stripped(_) => {
                        let Ok(i) = room.invite_details().await else { return };
                        out.who = person(i.inviter.as_ref().and_then(|m| m.display_name()), i.inviter_id.as_str());
                        out.invite = true;
                    }
                    E::Sync(raw) => {
                        // whoever opens the letter tells of it, and calls ring
                        if super::letters::for_another(raw.json().get()) || super::calls::is_ours(raw.json().get()) {
                            return;
                        }
                        let Ok(ev) = raw.deserialize() else { return };
                        if client.user_id().is_some_and(|u| u == ev.sender()) {
                            return;
                        }
                        let from = engine::news_from().unwrap_or(started);
                        if ev.origin_server_ts().to_system_time().is_none_or(|t| t < from) {
                            return;
                        }
                        let who = room.get_member_no_sync(ev.sender()).await.ok().flatten();
                        out.who = person(who.as_ref().and_then(|m| m.display_name()), ev.sender().as_str());
                        if let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(e)) = &ev {
                            // its key is often a moment behind it. Nothing waits for that
                            let id = e.event_id().to_owned();
                            engine::go(async move {
                                match opened(&room, &id).await {
                                    Some((m, true)) if !super::letters::for_another(&m.1) && !super::calls::is_ours(&m.1) => out.words = said(&m.0),
                                    // read now, and it isn't worth telling
                                    Some(_) => return,
                                    None => out.words = "Sent a message this device can’t read".into(),
                                }
                                tell(Event::Notice(out));
                            });
                            return;
                        }
                        out.words = match &ev {
                            AnySyncTimelineEvent::MessageLike(m) => said(m),
                            _ => return,
                        };
                    }
                }
                tell(Event::Notice(out));
            }
        })
        .await;
}

/// An event whose key came after it, with its text as it was sent, and whether
/// your rules say it's worth telling.
async fn opened(room: &Room, id: &matrix_sdk::ruma::EventId) -> Option<((AnySyncMessageLikeEvent, String), bool)> {
    for pause in [500, 1500, 3000, 6000, 12_000] {
        tokio::time::sleep(Duration::from_millis(pause)).await;
        if let Ok(e) = room.event(id, None).await
            && e.encryption_info().is_some()
            && let Ok(AnySyncTimelineEvent::MessageLike(m)) = e.raw().deserialize()
        {
            let loud = e.push_actions().is_none_or(|a| a.iter().any(|a| a.should_notify()));
            return Some(((m, e.raw().json().get().to_string()), loud));
        }
    }
    None
}

fn said(m: &AnySyncMessageLikeEvent) -> String {
    use matrix_sdk::ruma::events::AnyMessageLikeEventContent as C;
    match m.original_content() {
        Some(C::RoomMessage(c)) => super::talk::message_words(&c.msgtype),
        Some(C::Sticker(_)) => "Sent a sticker".into(),
        Some(C::Reaction(r)) => format!("Reacted {}", clean(&r.relates_to.key)),
        Some(C::RoomEncrypted(_)) => "Sent a message this device can’t read".into(),
        _ => "Sent something".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_turn_the_line_around_or_hide() {
        assert_eq!(clean("Anna\u{202e}gnp.exe"), "Annagnp.exe");
        assert_eq!(clean("  Anna \n\t Berg\u{200b} "), "Anna Berg");
        assert_eq!(person(Some("\u{200b}\u{2066}"), "@anna:example.org"), "anna");
        assert_eq!(person(Some("\u{200d}\u{200d}"), "@anna:example.org"), "anna");
        assert_eq!(clean("Mia 👩\u{200d}💻"), "Mia 👩\u{200d}💻");
        assert_eq!(person(None, "@anna:example.org"), "anna");
        assert_eq!(clean(&"a".repeat(900)).chars().count(), 120);
    }

    #[test]
    fn a_topic_keeps_its_lines() {
        assert_eq!(clean_topic("One\n\n  two \u{202e}"), "One\ntwo");
    }
}

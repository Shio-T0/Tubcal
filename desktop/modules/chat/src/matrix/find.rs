//! Finding people and rooms, and what's done to a room: made, joined, named,
//! left.

use super::calls;
use super::engine::{self, http_words, words};
use super::rooms::{Ring, clean, person};
use super::verify;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::api::client::directory::get_public_rooms_filtered;
use matrix_sdk::ruma::api::client::room::create_room::v3::{Request as Create, RoomPreset};
use matrix_sdk::ruma::directory::Filter;
use matrix_sdk::ruma::events::InitialStateEvent;
use matrix_sdk::ruma::events::room::encryption::RoomEncryptionEventContent;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::{MatrixToUri, MatrixUri, OwnedServerName, RoomOrAliasId, ServerName, UInt, UserId, matrix_uri::MatrixId};
use matrix_sdk::{RoomMemberships, RoomState};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    /// "yes", "changed" or "".
    pub sure: &'static str,
    /// What they are in a room: "Admin", "Moderator", "Invited" or "".
    pub role: &'static str,
    pub me: bool,
    pub ignored: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Found {
    /// An address to join by: an alias where there is one.
    pub address: String,
    pub id: String,
    pub name: String,
    pub topic: String,
    pub avatar: Option<String>,
    pub members: u64,
    pub inside: bool,
    /// You can go in without being asked: "open", else "ask" or "invite".
    pub door: &'static str,
    pub space: bool,
    pub via: Vec<String>,
}

/// People by name or ID. The words go to your own server and nowhere else.
pub async fn people(account: String, typed: String) -> Result<Vec<Person>, String> {
    let l = engine::need(&account)?;
    let t = typed.trim().to_string();
    if t.is_empty() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    let r = l.client.search_users(&t, 20).await.map_err(|e| http_words(&e));
    for u in r.map(|r| r.results).unwrap_or_default() {
        if u.user_id != l.user {
            out.push(Person {
                name: person(u.display_name.as_deref(), u.user_id.as_str()),
                sure: verify::sure_of(&l, &u.user_id).await,
                avatar: u.avatar_url.map(|a| a.to_string()),
                id: u.user_id.to_string(),
                ..Default::default()
            });
        }
    }
    // a whole ID needs no directory to have it
    if let Ok(u) = UserId::parse(&t)
        && t.starts_with('@')
        && u != l.user
        && !out.iter().any(|p| p.id == t)
    {
        let p = l.client.account().fetch_user_profile_of(&u).await.ok();
        let field = |k: &str| p.as_ref().and_then(|p| p.get(k)).and_then(|v| v.as_str().map(str::to_string));
        out.insert(0, Person { name: person(field("displayname").as_deref(), &t), avatar: field("avatar_url"), id: t, ..Default::default() });
    }
    Ok(out)
}

/// Public rooms on a server (yours, unless another is named).
pub async fn rooms(account: String, typed: String, server: String, from: Option<String>) -> Result<(Vec<Found>, Option<String>), String> {
    let l = engine::need(&account)?;
    let mut q = get_public_rooms_filtered::v3::Request::new();
    q.limit = Some(UInt::from(30u32));
    q.since = from;
    let mut f = Filter::new();
    f.generic_search_term = Some(typed.trim().to_string()).filter(|t| !t.is_empty());
    q.filter = f;
    if !server.trim().is_empty() {
        q.server = Some(ServerName::parse(server.trim()).map_err(|_| "That isn’t a server’s name.")?);
    }
    let r = l.client.public_rooms_filtered(q).await.map_err(|e| http_words(&e))?;
    let list = r
        .chunk
        .into_iter()
        .map(|c| {
            let mine = l.client.get_room(&c.room_id).is_some_and(|r| r.state() == RoomState::Joined);
            Found {
                address: c.canonical_alias.as_ref().map(|a| a.to_string()).unwrap_or_else(|| c.room_id.to_string()),
                name: clean(c.name.as_deref().or(c.canonical_alias.as_ref().map(|a| a.as_str())).unwrap_or("A room without a name")),
                topic: clean(&c.topic.unwrap_or_default()),
                avatar: c.avatar_url.map(|a| a.to_string()),
                members: u64::from(c.num_joined_members),
                inside: mine,
                door: door(c.join_rule.as_str()),
                space: c.room_type.is_some_and(|t| t.as_str() == "m.space"),
                via: c.room_id.server_name().map(|s| s.to_string()).into_iter().collect(),
                id: c.room_id.to_string(),
            }
        })
        .collect();
    Ok((list, r.next_batch))
}

fn door(rule: &str) -> &'static str {
    match rule {
        "public" => "open",
        "knock" | "knock_restricted" => "ask",
        _ => "invite",
    }
}

/// What a Matrix address or link stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Person(String),
    Room { address: String, via: Vec<String>, event: Option<String> },
}

/// Reads "#room:server", "@anna:server", "!id:server", a matrix.to link or a
/// matrix: link. Anything else is None.
pub fn link(s: &str) -> Option<Link> {
    let s = s.trim();
    let of = |id: &MatrixId, via: &[OwnedServerName]| {
        let via: Vec<String> = via.iter().map(|v| v.to_string()).collect();
        match id {
            MatrixId::User(u) => Some(Link::Person(u.to_string())),
            MatrixId::Room(r) => Some(Link::Room { address: r.to_string(), via, event: None }),
            MatrixId::RoomAlias(a) => Some(Link::Room { address: a.to_string(), via, event: None }),
            MatrixId::Event(r, e) => Some(Link::Room { address: r.to_string(), via, event: Some(e.to_string()) }),
            _ => None,
        }
    };
    if let Ok(u) = MatrixToUri::parse(s) {
        return of(u.id(), u.via());
    }
    if let Ok(u) = MatrixUri::parse(s) {
        return of(u.id(), u.via());
    }
    if s.starts_with('@') {
        return UserId::parse(s).ok().map(|u| Link::Person(u.to_string()));
    }
    if s.starts_with('#') || s.starts_with('!') {
        return RoomOrAliasId::parse(s).ok().map(|r| Link::Room { address: r.to_string(), via: vec![], event: None });
    }
    None
}

fn vias(via: &[String]) -> Vec<OwnedServerName> {
    via.iter().filter_map(|v| ServerName::parse(v).ok()).take(5).collect()
}

/// A look at a room from outside.
pub async fn preview(account: String, address: String, via: Vec<String>) -> Result<Found, String> {
    let l = engine::need(&account)?;
    let a = RoomOrAliasId::parse(&address).map_err(|_| "That isn’t a room’s address.")?;
    let p = l.client.get_room_preview(&a, vias(&via)).await.map_err(|e| words(&e))?;
    Ok(Found {
        address,
        name: clean(p.name.as_deref().or(p.canonical_alias.as_ref().map(|a| a.as_str())).unwrap_or("A room without a name")),
        topic: clean(&p.topic.unwrap_or_default()),
        avatar: p.avatar_url.map(|a| a.to_string()),
        members: p.num_joined_members,
        inside: p.state == Some(RoomState::Joined),
        door: door(p.join_rule.as_ref().map(|j| j.as_str()).unwrap_or("public")),
        space: p.room_type.is_some_and(|t| t.as_str() == "m.space"),
        id: p.room_id.to_string(),
        via,
    })
}

pub async fn join(account: String, address: String, via: Vec<String>) -> Result<String, String> {
    let l = engine::need(&account)?;
    let a = RoomOrAliasId::parse(&address).map_err(|_| "That isn’t a room’s address.")?;
    let r = l.client.join_room_by_id_or_alias(&a, &vias(&via)).await.map_err(|e| words(&e))?;
    Ok(r.room_id().to_string())
}

/// Knocks: the people inside are asked to let you in.
pub async fn knock(account: String, address: String, via: Vec<String>) -> Result<(), String> {
    let l = engine::need(&account)?;
    let a = RoomOrAliasId::parse(&address).map_err(|_| "That isn’t a room’s address.")?;
    l.client.knock(a, None, vias(&via)).await.map(|_| ()).map_err(|e| words(&e))
}

/// An invitation: in, or no thank you.
pub async fn answer(account: String, room: String, yes: bool) -> Result<(), String> {
    let r = engine::need(&account)?.room(&room)?;
    if yes {
        // who asked decides whether it's a conversation between two
        let direct = r.is_direct().await.unwrap_or(false);
        let who = r.invite_details().await.ok().map(|i| i.inviter_id);
        r.join().await.map_err(|e| words(&e))?;
        if direct && let Some(u) = who {
            let _ = r.client().account().mark_as_dm(r.room_id(), &[u]).await;
        }
        Ok(())
    } else {
        r.leave().await.map_err(|e| words(&e))?;
        let _ = r.forget().await;
        Ok(())
    }
}

/// Your conversation with somebody: the one there is, or a new one, encrypted.
pub async fn write_to(account: String, user: String) -> Result<String, String> {
    let l = engine::need(&account)?;
    let u = UserId::parse(&user).map_err(|_| "That isn’t a Matrix ID.")?;
    if u == l.user {
        return Err("That’s you.".into());
    }
    if let Some(r) = l.client.get_dm_rooms(&u).find(|r| r.state() == RoomState::Joined && r.active_members_count() <= 2) {
        return Ok(r.room_id().to_string());
    }
    let r = l.client.create_dm(&u).await.map_err(|e| words(&e))?;
    Ok(r.room_id().to_string())
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub name: String,
    pub topic: String,
    pub people: Vec<String>,
    /// Anyone can find it and come in. Such a room isn't encrypted: whoever
    /// joins could read it anyway.
    pub open: bool,
    pub space: Option<String>,
}

pub async fn create(account: String, p: Plan) -> Result<String, String> {
    let l = engine::need(&account)?;
    let name = p.name.trim();
    if name.is_empty() {
        return Err("Give it a name.".into());
    }
    let mut q = Create::new();
    q.name = Some(name.to_string());
    q.topic = Some(p.topic.trim().to_string()).filter(|t| !t.is_empty());
    q.invite = p.people.iter().filter_map(|u| UserId::parse(u).ok()).collect();
    if p.open {
        q.preset = Some(RoomPreset::PublicChat);
        q.visibility = matrix_sdk::ruma::api::client::room::Visibility::Public;
        let alias: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let alias = alias.split('-').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
        q.room_alias_name = Some(alias).filter(|a| !a.is_empty());
    } else {
        q.preset = Some(RoomPreset::PrivateChat);
        q.initial_state = vec![InitialStateEvent::with_empty_state_key(RoomEncryptionEventContent::with_recommended_defaults()).to_raw_any()];
    }
    let r = l.client.create_room(q).await.map_err(|e| words(&e))?;
    let id = r.room_id().to_owned();
    if !p.open {
        // the room is there without it too
        let _ = calls::let_in(&l, id.clone()).await;
    }
    if let Some(s) = p.space
        && let Ok(s) = matrix_sdk::ruma::RoomId::parse(s)
        && let Some(sv) = l.spaces.get()
    {
        let _ = sv.add_child_to_space(id.clone(), s).await;
    }
    Ok(id.to_string())
}

fn role(level: i64) -> &'static str {
    match level {
        100.. => "Admin",
        50.. => "Moderator",
        _ => "",
    }
}

pub async fn members(account: String, room: String) -> Result<Vec<Person>, String> {
    let l = engine::need(&account)?;
    let r = l.room(&room)?;
    let mut list = r.members(RoomMemberships::ACTIVE).await.map_err(|e| words(&e))?;
    let level = |m: &matrix_sdk::room::RoomMember| match m.normalized_power_level() {
        matrix_sdk::ruma::events::room::power_levels::UserPowerLevel::Infinite => i64::MAX,
        matrix_sdk::ruma::events::room::power_levels::UserPowerLevel::Int(n) => i64::from(n),
        _ => 0,
    };
    list.sort_by_key(|m| (*m.membership() == MembershipState::Invite, std::cmp::Reverse(level(m).clamp(0, 100)), m.name().to_lowercase()));
    let encrypted = r.encryption_state().is_encrypted();
    let mut out = Vec::with_capacity(list.len());
    for (n, m) in list.iter().enumerate() {
        let id = m.user_id();
        out.push(Person {
            id: id.to_string(),
            name: person(m.display_name(), id.as_str()),
            avatar: m.avatar_url().map(|u| u.to_string()),
            // a few hundred lookups at most: a room of thousands is no secret
            sure: if encrypted && n < 300 { verify::sure_of(&l, id).await } else { "" },
            role: if *m.membership() == MembershipState::Invite { "Invited" } else { role(level(m)) },
            me: id == l.user,
            ignored: m.is_ignored(),
        });
    }
    Ok(out)
}

/// What you're allowed to do in a room.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct May {
    pub name: bool,
    pub invite: bool,
    pub remove: bool,
    pub write: bool,
    pub take_back_others: bool,
    pub encrypt: bool,
}

pub async fn may(account: String, room: String) -> May {
    use matrix_sdk::ruma::events::{MessageLikeEventType as M, StateEventType as S};
    let Ok(l) = engine::need(&account) else { return May::default() };
    let Ok(r) = l.room(&room) else { return May::default() };
    match r.get_member_no_sync(&l.user).await {
        Ok(Some(m)) => May {
            name: m.can_send_state(S::RoomName),
            invite: m.can_invite(),
            remove: m.can_kick(),
            write: m.can_send_message(M::RoomMessage),
            take_back_others: m.can_redact_other(),
            encrypt: m.can_send_state(S::RoomEncryption),
        },
        _ => May { write: true, ..Default::default() },
    }
}

pub async fn invite(account: String, room: String, user: String) -> Result<(), String> {
    let u = UserId::parse(&user).map_err(|_| "That isn’t a Matrix ID.")?;
    engine::need(&account)?.room(&room)?.invite_user_by_id(&u).await.map_err(|e| words(&e))
}

pub async fn remove(account: String, room: String, user: String) -> Result<(), String> {
    let u = UserId::parse(&user).map_err(|_| "That isn’t a Matrix ID.")?;
    engine::need(&account)?.room(&room)?.kick_user(&u, None).await.map_err(|e| words(&e))
}

pub async fn ignore(account: String, user: String, on: bool) -> Result<(), String> {
    let u = UserId::parse(&user).map_err(|_| "That isn’t a Matrix ID.")?;
    let a = engine::need(&account)?.client.account();
    if on { a.ignore_user(&u).await } else { a.unignore_user(&u).await }.map_err(|e| words(&e))
}

pub async fn rename(account: String, room: String, name: String, topic: String) -> Result<(), String> {
    let r = engine::need(&account)?.room(&room)?;
    let name = name.trim().to_string();
    if name != r.name().unwrap_or_default() {
        r.set_name(name).await.map_err(|e| words(&e))?;
    }
    if topic.trim() != r.topic().unwrap_or_default() {
        r.set_room_topic(topic.trim()).await.map_err(|e| words(&e))?;
    }
    Ok(())
}

/// There's no way back from this one.
pub async fn encrypt(account: String, room: String) -> Result<(), String> {
    engine::need(&account)?.room(&room)?.enable_encryption().await.map_err(|e| words(&e))
}

pub async fn leave(account: String, room: String) -> Result<(), String> {
    let r = engine::need(&account)?.room(&room)?;
    r.leave().await.map_err(|e| words(&e))?;
    let _ = r.forget().await;
    Ok(())
}

pub async fn favourite(account: String, room: String, on: bool) -> Result<(), String> {
    engine::need(&account)?.room(&room)?.set_is_favourite(on, None).await.map_err(|e| words(&e))
}

pub async fn mark_unread(account: String, room: String, on: bool) -> Result<(), String> {
    engine::need(&account)?.room(&room)?.set_unread_flag(on).await.map_err(|e| words(&e))
}

pub async fn ring(account: String, room: String, how: Ring) -> Result<(), String> {
    let l = engine::need(&account)?;
    let r = l.room(&room)?;
    let mode = match how {
        Ring::All => RoomNotificationMode::AllMessages,
        Ring::Mentions => RoomNotificationMode::MentionsAndKeywordsOnly,
        Ring::Never => RoomNotificationMode::Mute,
    };
    let s = l.client.notification_settings().await;
    s.set_room_notification_mode(r.room_id(), mode).await.map_err(|e| engine::short(&e.to_string()))?;
    r.update_cached_user_defined_notification_mode(mode);
    Ok(())
}

/// A device that's signed in to your account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub seen: i64,
    pub this: bool,
    /// Its owner confirmed it, as far as this device can tell.
    pub sure: bool,
}

pub async fn devices(account: String) -> Result<Vec<Device>, String> {
    let l = engine::need(&account)?;
    let r = l.client.devices().await.map_err(|e| http_words(&e))?;
    let known = l.client.encryption().get_user_devices(&l.user).await.ok();
    let mine = l.client.device_id().map(|d| d.to_owned());
    let mut out: Vec<Device> = r
        .devices
        .into_iter()
        .map(|d| Device {
            name: clean(d.display_name.as_deref().unwrap_or("A device without a name")),
            seen: d.last_seen_ts.map(|t| i64::from(t.as_secs())).unwrap_or(0),
            this: mine.as_ref() == Some(&d.device_id),
            sure: known.as_ref().and_then(|k| k.get(&d.device_id)).is_some_and(|d| d.is_cross_signed_by_owner()),
            id: d.device_id.to_string(),
        })
        .collect();
    out.sort_by_key(|d| (!d.this, std::cmp::Reverse(d.seen)));
    Ok(out)
}

pub async fn set_name(account: String, name: String) -> Result<(), String> {
    let l = engine::need(&account)?;
    let n = name.trim();
    l.client.account().set_display_name(Some(n).filter(|n| !n.is_empty())).await.map_err(|e| words(&e))?;
    let n = n.to_string();
    super::vault::change(&account, |a| a.name = n)
}

/// The rooms of a space, the ones you're not in too.
pub async fn inside(account: String, space: String) -> Result<Vec<Found>, String> {
    let l = engine::need(&account)?;
    let id = matrix_sdk::ruma::RoomId::parse(&space).map_err(|_| "That isn’t a space.")?;
    let s = l.spaces.get().ok_or("Its spaces haven’t loaded yet. Try again in a moment.")?;
    let list = s.space_room_list(id).await;
    for _ in 0..4 {
        list.paginate().await.map_err(|e| engine::short(&e.to_string()))?;
        if matches!(list.pagination_state(), matrix_sdk_ui::spaces::room_list::SpaceRoomListPaginationState::Idle { end_reached: true }) {
            break;
        }
    }
    Ok(list
        .rooms()
        .await
        .into_iter()
        .map(|r| Found {
            address: r.room_id.to_string(),
            name: clean(&r.display_name),
            topic: clean(&r.topic.unwrap_or_default()),
            avatar: r.avatar_url.map(|a| a.to_string()),
            members: r.num_joined_members,
            inside: r.state == Some(RoomState::Joined),
            door: "open",
            space: r.room_type.is_some_and(|t| t.as_str() == "m.space"),
            id: r.room_id.to_string(),
            via: r.via.iter().map(|v| v.to_string()).collect(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_however_it_is_written() {
        let room = |a: &str| Some(Link::Room { address: a.into(), via: vec![], event: None });
        assert_eq!(link(" #tea:example.org "), room("#tea:example.org"));
        assert_eq!(link("https://matrix.to/#/%23tea:example.org"), room("#tea:example.org"));
        assert_eq!(link("matrix:r/tea:example.org"), room("#tea:example.org"));
        assert_eq!(link("https://matrix.to/#/@anna:example.org"), Some(Link::Person("@anna:example.org".into())));
        assert_eq!(link("@anna:example.org"), Some(Link::Person("@anna:example.org".into())));
        assert_eq!(
            link("https://matrix.to/#/!abc:example.org/$ev:example.org?via=example.org"),
            Some(Link::Room { address: "!abc:example.org".into(), via: vec!["example.org".into()], event: Some("$ev:example.org".into()) })
        );
        for no in ["https://example.org", "anna", "", "https://matrix.to.evil.org/#/@anna:example.org"] {
            assert_eq!(link(no), None, "{no}");
        }
    }
}

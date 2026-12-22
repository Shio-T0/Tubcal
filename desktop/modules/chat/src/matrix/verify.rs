//! Making sure of a device, or of a person: comparing seven emoji, the recovery
//! key, and starting an identity over.

use super::engine::{self, Event, Live, tell, words};
use super::rooms::person;
use super::vault;
use futures_util::StreamExt;
use matrix_sdk::encryption::VerificationState;
use matrix_sdk::encryption::recovery::RecoveryState;
use matrix_sdk::encryption::verification::{SasState, SasVerification, Verification, VerificationRequest, VerificationRequestState};
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, UserId};
use matrix_sdk::ruma::events::key::verification::VerificationMethod;
use matrix_sdk::ruma::events::key::verification::cancel::CancelCode;
use matrix_sdk::ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent;
use matrix_sdk::ruma::events::room::message::{MessageType, OriginalSyncRoomMessageEvent};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Somebody asks. Yes or no is yours to say.
    Asked,
    /// It's the other side's turn.
    Waiting,
    Compare,
    /// You said they match; the other side hasn't yet.
    Confirmed,
    Done,
    Ended,
}

/// A check that's going on.
#[derive(Clone, PartialEq, Debug)]
pub struct Check {
    pub account: String,
    pub user: String,
    pub name: String,
    /// It's about another of your own devices.
    pub own: bool,
    pub stage: Stage,
    pub emoji: Vec<(String, String)>,
    pub why: String,
}

struct Flow {
    request: VerificationRequest,
    sas: Option<SasVerification>,
    check: Check,
    task: Option<tokio::task::JoinHandle<()>>,
}

static FLOW: Mutex<Option<Flow>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Flow) -> T) -> Option<T> {
    FLOW.lock().ok()?.as_mut().map(f)
}

fn show(id: &str, f: impl FnOnce(&mut Check)) {
    let c = with(|x| {
        (x.request.flow_id() == id).then(|| {
            f(&mut x.check);
            x.check.clone()
        })
    })
    .flatten();
    if let Some(c) = c {
        tell(Event::Verify(Some(c)));
    }
}

/// Watches for whether this device is confirmed, for the account's recovery,
/// and for others who want to check.
pub async fn watch(live: &Arc<Live>) {
    let e = live.client.encryption();
    // a shield has to go the moment it isn't true any more
    if let Ok(s) = e.user_identities_stream().await {
        let l = live.clone();
        live.keep(engine::go(async move {
            let mut s = Box::pin(s);
            while let Some(u) = s.next().await {
                if !u.new.is_empty() || !u.changed.is_empty() {
                    tell(Event::Identities(l.id.clone()));
                }
            }
        }));
    }
    let l = live.clone();
    let mut state = e.verification_state();
    live.keep(engine::go(async move {
        let mut now = state.get();
        loop {
            let word = match now {
                VerificationState::Verified => "yes",
                VerificationState::Unverified => "no",
                VerificationState::Unknown => "",
            };
            if let Ok(mut v) = l.verified.lock() {
                *v = word;
            }
            tell(Event::Accounts);
            match state.next().await {
                Some(n) => now = n,
                None => return,
            }
        }
    }));
    let l = live.clone();
    let recovery = e.recovery();
    live.keep(engine::go(async move {
        let mut s = Box::pin(recovery.state_stream());
        while let Some(r) = s.next().await {
            let word = match r {
                RecoveryState::Enabled => "on",
                RecoveryState::Disabled => "off",
                RecoveryState::Incomplete => "part",
                RecoveryState::Unknown => "",
            };
            if let Ok(mut v) = l.recovery.lock() {
                *v = word;
            }
            tell(Event::Accounts);
        }
    }));
    let l = Arc::downgrade(live);
    live.client.add_event_handler(move |ev: ToDeviceKeyVerificationRequestEvent| {
        let l = l.clone();
        async move {
            let Some(l) = l.upgrade() else { return };
            if let Some(r) = l.client.encryption().get_verification_request(&ev.sender, ev.content.transaction_id.as_str()).await {
                asked(&l, r).await;
            }
        }
    });
    let l = Arc::downgrade(live);
    live.client.add_event_handler(move |ev: OriginalSyncRoomMessageEvent| {
        let l = l.clone();
        async move {
            let MessageType::VerificationRequest(_) = &ev.content.msgtype else { return };
            let Some(l) = l.upgrade() else { return };
            // an old one comes again with the history a new device unlocks
            let age = MilliSecondsSinceUnixEpoch::now().as_secs().saturating_sub(ev.origin_server_ts.as_secs());
            if ev.sender == l.user || u64::from(age) > 180 {
                return;
            }
            if let Some(r) = l.client.encryption().get_verification_request(&ev.sender, ev.event_id.as_str()).await {
                asked(&l, r).await;
            }
        }
    });
}

async fn name_for(l: &Live, u: &UserId) -> String {
    if let Some(r) = l.client.get_dm_room(u)
        && let Ok(Some(m)) = r.get_member_no_sync(u).await
    {
        return person(m.display_name(), u.as_str());
    }
    person(None, u.as_str())
}

async fn asked(l: &Arc<Live>, r: VerificationRequest) {
    // ours, one that's over, or one while another is going on
    if r.we_started() || r.is_cancelled() || r.is_done() || matches!(r.state(), VerificationRequestState::Created { .. }) {
        return;
    }
    if with(|x| !matches!(x.check.stage, Stage::Done | Stage::Ended)).unwrap_or(false) {
        return;
    }
    begin(l, r, Stage::Asked).await;
}

async fn begin(l: &Arc<Live>, r: VerificationRequest, stage: Stage) {
    let user = r.other_user_id().to_owned();
    let check = Check {
        account: l.id.clone(),
        name: name_for(l, &user).await,
        own: r.is_self_verification(),
        user: user.to_string(),
        stage,
        emoji: vec![],
        why: String::new(),
    };
    let task = engine::go({
        let (l, r) = (l.clone(), r.clone());
        async move {
            // the conversation it goes on in may not be the open one, and every
            // step in it counts
            let room = r.room_id().map(|r| r.to_owned());
            if room.is_some() {
                l.look_also(room.clone()).await;
            }
            follow(&l, r).await;
            if room.is_some() {
                l.look_also(None).await;
            }
        }
    });
    let old = FLOW.lock().ok().and_then(|mut f| f.replace(Flow { request: r, sas: None, check: check.clone(), task: Some(task) }));
    if let Some(t) = old.and_then(|o| o.task) {
        t.abort();
    }
    tell(Event::Verify(Some(check)));
}

fn ended(id: &str, reason: &str, by_us: bool) {
    let why = if by_us {
        "You stopped the check."
    } else if reason.contains("mismatch") {
        "The pictures weren’t the same. Somebody may be listening in: don’t write anything secret until you’ve found out why."
    } else if reason.contains("accepted") {
        "Another of the devices answered."
    } else if reason.contains("timeout") || reason.contains("timed") {
        "Nobody answered in time."
    } else {
        "The other side stopped the check."
    };
    show(id, |c| {
        c.stage = Stage::Ended;
        c.why = why.into();
    });
}

/// The answers to a check in a conversation wait with the SDK until its sync for
/// encryption comes round, up to half a minute. A message from this device to
/// itself brings it round now; it says nothing, and nothing is made of it.
async fn nudge(l: &Live) {
    use matrix_sdk::ruma::api::client::to_device::send_event_to_device::v3::Request;
    use matrix_sdk::ruma::events::dummy::ToDeviceDummyEventContent;
    use matrix_sdk::ruma::events::{AnyToDeviceEventContent, ToDeviceEventContent};
    let Some(device) = l.client.device_id() else { return };
    let dummy = AnyToDeviceEventContent::Dummy(ToDeviceDummyEventContent::new());
    let kind = dummy.event_type();
    let Ok(raw) = matrix_sdk::ruma::serde::Raw::new(&dummy) else { return };
    let to = [(l.user.clone(), [(device.to_owned().into(), raw)].into())].into();
    let _ = l.client.send(Request::new_raw(kind, matrix_sdk::ruma::TransactionId::new(), to)).await;
}

async fn follow(l: &Live, r: VerificationRequest) {
    let id = r.flow_id().to_string();
    let mut changes = Box::pin(r.changes());
    let mut now = r.state();
    loop {
        // both sides may wait for the other to start: after a while we do
        let mut wait = Duration::from_secs(3600);
        match now {
            VerificationRequestState::Ready { .. } => {
                show(&id, |c| c.stage = Stage::Waiting);
                if r.we_started() {
                    if let Ok(Some(s)) = r.start_sas().await {
                        return compare(l, &id, s).await;
                    }
                } else {
                    wait = Duration::from_secs(7);
                }
            }
            VerificationRequestState::Transitioned { verification } => {
                if let Verification::SasV1(s) = verification {
                    return compare(l, &id, s).await;
                }
                return;
            }
            VerificationRequestState::Done => {
                show(&id, |c| c.stage = Stage::Done);
                return;
            }
            // another device of yours took it before you answered here
            VerificationRequestState::Cancelled(i) if *i.cancel_code() == CancelCode::Accepted && with(|x| x.check.stage) == Some(Stage::Asked) => {
                if let Ok(mut f) = FLOW.lock() {
                    *f = None;
                }
                tell(Event::Verify(None));
                return;
            }
            VerificationRequestState::Cancelled(i) => {
                ended(&id, &format!("{:?} {}", i.cancel_code(), i.reason()), i.cancelled_by_us());
                return;
            }
            _ => {}
        }
        match tokio::time::timeout(wait, changes.next()).await {
            Ok(Some(n)) => now = n,
            Ok(None) => return,
            Err(_) => {
                if let Ok(Some(s)) = r.start_sas().await {
                    return compare(l, &id, s).await;
                }
                now = r.state();
                if matches!(now, VerificationRequestState::Ready { .. }) {
                    return;
                }
            }
        }
    }
}

async fn compare(l: &Live, id: &str, s: SasVerification) {
    let in_room = s.room_id().is_some();
    with(|x| x.sas = Some(s.clone()));
    if !s.we_started() {
        let _ = s.accept().await;
    }
    let mut changes = Box::pin(s.changes());
    let mut now = s.state();
    loop {
        match now {
            SasState::KeysExchanged { emojis, decimals } => {
                let emoji: Vec<(String, String)> = match emojis {
                    Some(e) => e.emojis.iter().map(|e| (e.symbol.to_string(), e.description.to_string())).collect(),
                    None => [decimals.0, decimals.1, decimals.2].iter().map(|n| (n.to_string(), String::new())).collect(),
                };
                show(id, |c| {
                    c.stage = Stage::Compare;
                    c.emoji = emoji;
                });
            }
            SasState::Confirmed => show(id, |c| c.stage = Stage::Confirmed),
            SasState::Done { .. } => {
                show(id, |c| c.stage = Stage::Done);
                if in_room {
                    nudge(l).await;
                }
                return;
            }
            SasState::Cancelled(i) => {
                ended(id, &format!("{:?} {}", i.cancel_code(), i.reason()), i.cancelled_by_us());
                return;
            }
            _ => show(id, |c| {
                if c.stage != Stage::Compare {
                    c.stage = Stage::Waiting;
                }
            }),
        }
        if in_room {
            nudge(l).await;
        }
        match changes.next().await {
            Some(n) => now = n,
            None => return,
        }
    }
}

const HOW: [VerificationMethod; 1] = [VerificationMethod::SasV1];

fn ask_words(e: &matrix_sdk::encryption::identities::RequestVerificationError) -> String {
    use matrix_sdk::encryption::identities::RequestVerificationError as R;
    match e {
        R::Sdk(e) => words(e),
        R::RoomCreation(_) => "A conversation with them is needed for this, and it couldn’t be started.".into(),
    }
}

/// Asks your other devices to check this one.
pub async fn ask_own(account: String) -> Result<(), String> {
    let l = engine::need(&account)?;
    let me = l.client.encryption().request_user_identity(&l.user).await.map_err(|e| words(&e))?;
    let me = me.ok_or("Your account has no identity yet. Set up a recovery key first.")?;
    let r = me.request_verification_with_methods(HOW.to_vec()).await.map_err(|e| ask_words(&e))?;
    begin(&l, r, Stage::Waiting).await;
    Ok(())
}

/// The check's own messages are held back too until the old answer is withdrawn.
/// The doubt is kept here, so the warning stays and nothing else goes out before
/// the check is done.
async fn make_way(account: &str, them: &matrix_sdk::encryption::identities::UserIdentity) -> Result<(), String> {
    if them.has_verification_violation() {
        vault::doubt(account, them.user_id().as_str(), true)?;
        them.withdraw_verification().await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Asks a person to check with you. It goes in your conversation with them.
pub async fn ask_person(account: String, user: String) -> Result<(), String> {
    let l = engine::need(&account)?;
    let u = UserId::parse(&user).map_err(|_| "That isn’t a Matrix ID.")?;
    let them = l.client.encryption().request_user_identity(&u).await.map_err(|e| words(&e))?;
    let them = them.ok_or("They have no identity to check yet: their app hasn’t made one.")?;
    make_way(&account, &them).await?;
    let r = them.request_verification_with_methods(HOW.to_vec()).await.map_err(|e| ask_words(&e))?;
    begin(&l, r, Stage::Waiting).await;
    Ok(())
}

/// Yes, let's check.
pub async fn accept() -> Result<(), String> {
    let (r, c) = with(|x| (x.request.clone(), x.check.clone())).ok_or("That check is over.")?;
    show(r.flow_id(), |c| c.stage = Stage::Waiting);
    if !c.own
        && let Ok(l) = engine::need(&c.account)
        && let Ok(Some(them)) = l.client.encryption().get_user_identity(r.other_user_id()).await
    {
        make_way(&c.account, &them).await?;
    }
    r.accept_with_methods(HOW.to_vec()).await.map_err(|e| words(&e))
}

/// They're the same.
pub async fn same() -> Result<(), String> {
    let s = with(|x| x.sas.clone()).flatten().ok_or("That check is over.")?;
    s.confirm().await.map_err(|e| words(&e))
}

/// They're not.
pub async fn different() -> Result<(), String> {
    let s = with(|x| x.sas.clone()).flatten().ok_or("That check is over.")?;
    s.mismatch().await.map_err(|e| words(&e))?;
    let id = with(|x| x.request.flow_id().to_string()).unwrap_or_default();
    ended(&id, "mismatch", false);
    Ok(())
}

/// Closes it, whatever it's doing.
pub async fn close() {
    let Some(f) = FLOW.lock().ok().and_then(|mut f| f.take()) else { return };
    if let Some(t) = f.task {
        t.abort();
    }
    if !matches!(f.check.stage, Stage::Done | Stage::Ended) {
        if let Some(s) = f.sas {
            let _ = s.cancel().await;
        }
        let _ = f.request.cancel().await;
    }
    tell(Event::Verify(None));
}

/// The recovery key opens the account's own keys: this device is confirmed,
/// and what was said before can be read.
pub async fn recover(account: String, key: String) -> Result<(), String> {
    let l = engine::need(&account)?;
    l.client.encryption().recovery().recover(key.trim()).await.map_err(|e| {
        let s = e.to_string();
        if s.contains("MAC") || s.contains("ecod") || s.contains("invalid") || s.contains("Invalid") || s.contains("length") {
            "That isn’t this account’s recovery key.".to_string()
        } else {
            engine::short(&s)
        }
    })
}

/// A recovery key, new. The old one stops working.
pub async fn new_key(account: String) -> Result<String, String> {
    let l = engine::need(&account)?;
    let r = l.client.encryption().recovery();
    l.client.encryption().wait_for_e2ee_initialization_tasks().await;
    let made = match r.state() {
        RecoveryState::Enabled => r.reset_key().await,
        RecoveryState::Incomplete => return Err("Confirm this device first: only then does it know the keys that go in the backup.".into()),
        _ => r.enable().await,
    };
    made.map_err(|e| engine::short(&e.to_string()))
}

/// Nobody can confirm this device, and the key is lost: a new identity. People
/// who had verified you see that it changed.
pub async fn start_over(account: String, password: String) -> Result<(), String> {
    use matrix_sdk::encryption::CrossSigningResetAuthType as A;
    use matrix_sdk::ruma::api::client::uiaa::{MatrixUserIdentifier, UserIdentifier};
    let l = engine::need(&account)?;
    let r = l.client.encryption().recovery();
    let Some(h) = r.reset_identity().await.map_err(|e| engine::short(&e.to_string()))? else { return Ok(()) };
    let auth = match h.auth_type() {
        A::Uiaa(i) => {
            if password.is_empty() {
                h.cancel().await;
                return Err("Write your account’s password too.".into());
            }
            i.as_password_auth_data(UserIdentifier::Matrix(MatrixUserIdentifier::new(l.user.to_string())), password)
        }
        A::OAuth(i) => {
            let url = i.approval_url.clone();
            if url.scheme() == "https" || url.host_str() == Some("localhost") || url.host_str() == Some("127.0.0.1") {
                let _ = open::that_detached(url.as_str());
            }
            i.as_auth_data()
        }
    };
    let e = l.client.encryption();
    let mut checked = vec![];
    for u in e.tracked_users().await.unwrap_or_default() {
        if u != l.user && let Ok(Some(i)) = e.get_user_identity(&u).await && i.is_verified() {
            checked.push(u);
        }
    }
    match tokio::time::timeout(Duration::from_secs(300), h.reset(auth)).await {
        Ok(Ok(())) => {
            // it was the old identity that vouched for them. They're not checked
            // yet, which isn't the same as having changed.
            for u in checked {
                if let Ok(Some(i)) = e.get_user_identity(&u).await {
                    let _ = i.withdraw_verification().await;
                }
            }
            tell(Event::Identities(account));
            Ok(())
        }
        Ok(Err(e)) => Err(match &e {
            matrix_sdk::encryption::recovery::RecoveryError::Sdk(e) => words(e),
            e => engine::short(&e.to_string()),
        }),
        Err(_) => {
            h.cancel().await;
            Err("Your server’s page wasn’t answered in time.".into())
        }
    }
}

/// How sure this account is of a person: "yes", "changed" (they had been
/// verified, and aren't the same any more), or "".
pub async fn sure_of(l: &Live, u: &UserId) -> &'static str {
    match l.client.encryption().get_user_identity(u).await {
        Ok(Some(i)) if i.has_verification_violation() => "changed",
        Ok(Some(i)) if i.is_verified() => {
            let _ = vault::doubt(&l.id, u.as_str(), false);
            "yes"
        }
        _ if vault::doubted(&l.id).iter().any(|d| u == d.as_str()) => "changed",
        _ => "",
    }
}

/// Whether messages to a room wait because somebody in it is in doubt. The SDK
/// says it of the others as they're sent.
pub async fn held(l: &Live, room: &matrix_sdk::Room) -> bool {
    use matrix_sdk::ruma::events::room::member::MembershipState as M;
    if !engine::rules().strict || !room.encryption_state().is_encrypted() {
        return false;
    }
    for d in vault::doubted(&l.id) {
        let Ok(u) = UserId::parse(&d) else { continue };
        if let Ok(Some(m)) = room.get_member_no_sync(&u).await
            && matches!(m.membership(), M::Join | M::Invite)
            && sure_of(l, &u).await == "changed"
        {
            return true;
        }
    }
    false
}

/// What to say of it.
pub const HELD: &str = "Not sent: somebody here isn’t confirmed any more. Look at their card first.";

/// You know their identity changed, and go on without having checked it.
pub async fn go_on(account: String, user: String) -> Result<(), String> {
    let l = engine::need(&account)?;
    let u = UserId::parse(&user).map_err(|_| "That isn’t a Matrix ID.")?;
    if let Some(i) = l.client.encryption().get_user_identity(&u).await.map_err(|e| e.to_string())? {
        i.withdraw_verification().await.map_err(|e| e.to_string())?;
        i.pin().await.map_err(|e| e.to_string())?;
    }
    vault::doubt(&account, &user, false)?;
    tell(Event::Identities(account));
    Ok(())
}

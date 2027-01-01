//! The open conversation: its lines as plain values, kept up to date.

use super::engine::{self, Event, Live, tell};
use super::media;
use super::rooms::{clean, person};
use futures_util::StreamExt;
use matrix_sdk::Room;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::room::message::{FormattedBody, MessageFormat, MessageType};
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId, UserId};
use matrix_sdk_base::crypto::types::events::UtdCause;
use matrix_sdk_ui::eyeball_im::{Vector, VectorDiff};
use matrix_sdk_ui::timeline::{
    DateDividerMode, EventSendState, EventTimelineItem, MembershipChange, MsgLikeKind, Timeline, TimelineBuilder, TimelineDetails, TimelineEventItemId,
    TimelineEventShieldState, TimelineEventShieldStateCode, TimelineFocus, TimelineItem, TimelineItemContent, TimelineItemKind, TimelineReadReceiptTracking,
    VirtualTimelineItem,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One line of a conversation.
#[derive(Clone, Debug)]
pub enum Line {
    /// A new day; seconds.
    Day(i64),
    /// Nothing comes before this.
    Start,
    /// What follows is new to you.
    Unread,
    /// Something that happened: somebody came, the name changed.
    Note { who: String, mine: bool, words: String },
    Message(Box<Message>),
}

#[derive(Clone, Debug)]
pub struct Message {
    /// What the timeline calls it, for whatever is done to it.
    pub item: TimelineEventItemId,
    pub event: Option<String>,
    pub sender: String,
    pub name: String,
    pub avatar: Option<String>,
    pub mine: bool,
    pub at: i64,
    pub body: Body,
    pub reply: Option<Quote>,
    pub reactions: Vec<Reaction>,
    pub edited: bool,
    pub state: Sending,
    pub shield: Option<Shield>,
    /// Who has read as far as this, by name.
    pub readers: Vec<Reader>,
    pub can_edit: bool,
    pub can_reply: bool,
    /// It names you.
    pub loud: bool,
    /// Something another module can open comes with it.
    pub letter: Option<serde_json::Value>,
}

#[derive(Clone, Debug)]
pub struct Reader {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Quote {
    pub event: String,
    pub name: String,
    pub words: String,
    pub mine: bool,
}

#[derive(Clone, Debug)]
pub struct Reaction {
    pub key: String,
    pub count: usize,
    pub mine: bool,
    pub names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sending {
    Sent,
    /// How far, 0..1, when it's a file.
    Going(Option<f32>),
    Failed(String),
}

/// A reason to doubt a message, in words. `red`: a strong one.
#[derive(Clone, Debug, PartialEq)]
pub struct Shield {
    pub red: bool,
    pub words: String,
}

#[derive(Clone, Debug)]
pub struct Words {
    pub text: String,
    pub html: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Body {
    Text { words: Words, emote: bool, notice: bool, emoji: bool },
    Picture { url: String, full: String, w: u32, h: u32, name: String, sticker: bool, caption: Option<Words> },
    Video { still: String, full: String, w: u32, h: u32, name: String, size: u64, secs: f64, caption: Option<Words> },
    Voice { full: String, secs: f64, wave: Vec<f32> },
    Sound { full: String, name: String, secs: f64, size: u64, mime: String, caption: Option<Words> },
    File { full: String, name: String, size: u64, mime: String, caption: Option<Words> },
    Place { words: String, geo: String },
    Poll { question: String, answers: Vec<Answer>, ended: bool, many: bool, votes: usize },
    /// Taken back.
    Gone,
    /// It can't be read here, and why.
    Shut { words: String },
    Other(String),
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub id: String,
    pub text: String,
    pub votes: usize,
    pub mine: bool,
}

/// A conversation that's open.
pub struct Talk {
    pub id: u64,
    pub live: Arc<Live>,
    pub room: Room,
    pub timeline: Timeline,
    loading: AtomicBool,
    more: AtomicBool,
    people: Mutex<HashMap<OwnedUserId, (String, Option<String>)>>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static OPEN: Mutex<Option<Arc<Talk>>> = Mutex::new(None);
/// A second one, beside what you're watching.
#[cfg(not(phone))]
static BESIDE: Mutex<Option<Arc<Talk>>> = Mutex::new(None);

pub fn current() -> Option<Arc<Talk>> {
    OPEN.lock().ok()?.clone()
}

pub fn need(id: u64) -> Result<Arc<Talk>, String> {
    #[cfg(not(phone))]
    if let Some(t) = BESIDE.lock().ok().and_then(|b| b.clone()).filter(|t| t.id == id) {
        return Ok(t);
    }
    current().filter(|t| t.id == id).ok_or_else(|| "That conversation was closed.".into())
}

impl Drop for Talk {
    fn drop(&mut self) {
        if let Ok(mut t) = self.tasks.lock() {
            for t in t.drain(..) {
                t.abort();
            }
        }
    }
}

pub fn close() {
    shut(&OPEN);
}

fn shut(place: &Mutex<Option<Arc<Talk>>>) {
    if let Ok(mut o) = place.lock()
        && let Some(t) = o.take()
        && let Ok(mut tasks) = t.tasks.lock()
    {
        for t in tasks.drain(..) {
            t.abort();
        }
    }
}

/// Closes this one, if it's still the one that's open.
pub fn close_one(id: u64) {
    let gone = OPEN.lock().ok().and_then(|mut o| if o.as_ref().is_some_and(|t| t.id == id) { o.take() } else { None });
    drop(gone);
}

/// Opens a conversation. Its lines come as `Event::Lines`. One at a time: going
/// through the list quickly leaves the last one open, not the slowest.
pub async fn open(account: String, room: String) -> Result<u64, String> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = TURN.lock().await;
    close();
    let live = engine::need(&account)?;
    let room = live.room(&room)?;
    live.look_at(&room.room_id().to_owned()).await;
    begin(live, room, &OPEN).await
}

/// Opens one beside the other, in place of the one that was there.
#[cfg(not(phone))]
pub async fn beside(account: String, room: String) -> Result<u64, String> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = TURN.lock().await;
    close_beside().await;
    let live = engine::need(&account)?;
    let room = live.room(&room)?;
    live.look_beside(Some(room.room_id().to_owned())).await;
    begin(live, room, &BESIDE).await
}

#[cfg(not(phone))]
pub async fn close_beside() {
    let live = BESIDE.lock().ok().and_then(|b| b.as_ref().map(|t| t.live.clone()));
    shut(&BESIDE);
    if let Some(l) = live {
        l.look_beside(None).await;
    }
}

async fn begin(live: Arc<Live>, room: Room, place: &Mutex<Option<Arc<Talk>>>) -> Result<u64, String> {
    let timeline = TimelineBuilder::new(&room)
        .with_focus(TimelineFocus::Live { hide_threaded_events: false })
        .with_date_divider_mode(DateDividerMode::Daily)
        .track_read_marker_and_receipts(TimelineReadReceiptTracking::MessageLikeEvents)
        .build()
        .await
        .map_err(|e| engine::short(&e.to_string()))?;
    let t = Arc::new(Talk {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        live,
        room,
        timeline,
        loading: AtomicBool::new(false),
        more: AtomicBool::new(true),
        people: Default::default(),
        tasks: Default::default(),
    });
    if let Ok(mut o) = place.lock() {
        *o = Some(t.clone());
    }
    t.know_people().await;
    let mut tasks = vec![];
    // the tasks hold the talk weakly: closing it is what ends it
    let w = Arc::downgrade(&t);
    let (items, stream) = t.timeline.subscribe().await;
    tasks.push(engine::go(follow(w, items, stream)));
    let w = Arc::downgrade(&t);
    tasks.push(engine::go(async move {
        if let Some(t) = w.upgrade() {
            // who's here, from the server: names and faces for the lines
            t.timeline.fetch_members().await;
            t.know_people().await;
        }
    }));
    let w = Arc::downgrade(&t);
    let (guard, mut typing) = t.room.subscribe_to_typing_notifications();
    let me = t.live.user.clone();
    tasks.push(engine::go(async move {
        let _guard = guard;
        while let Ok(ids) = typing.recv().await {
            let Some(t) = w.upgrade() else { return };
            let mut names = vec![];
            for u in ids.into_iter().filter(|u| *u != me) {
                names.push(t.person(&u).0);
            }
            tell(Event::Typing { talk: t.id, names });
        }
    }));
    if let Ok(mut x) = t.tasks.lock() {
        *x = tasks;
    }
    Ok(t.id)
}

impl Talk {
    async fn know_people(&self) {
        let Ok(list) = self.room.members_no_sync(matrix_sdk::RoomMemberships::empty()).await else { return };
        if let Ok(mut p) = self.people.lock() {
            for m in list {
                let name = shown_name(m.display_name(), m.name_ambiguous(), m.user_id());
                p.insert(m.user_id().to_owned(), (name, m.avatar_url().map(|u| u.to_string())));
            }
        }
    }

    fn person(&self, u: &UserId) -> (String, Option<String>) {
        self.people.lock().ok().and_then(|p| p.get(u).cloned()).unwrap_or_else(|| (person(None, u.as_str()), None))
    }

    /// More of what was said before. Says whether there's still more.
    pub async fn earlier(&self) -> Result<bool, String> {
        if self.loading.swap(true, Ordering::AcqRel) {
            return Ok(true);
        }
        let r = self.timeline.paginate_backwards(40).await;
        self.loading.store(false, Ordering::Release);
        match r {
            Ok(end) => {
                self.more.store(!end, Ordering::Release);
                Ok(!end)
            }
            Err(e) => Err(engine::short(&e.to_string())),
        }
    }

    /// You've read this far. The others only hear of it if you said so.
    pub async fn read(&self) -> Result<bool, String> {
        let public = engine::rules().receipts;
        let kind = if public { ReceiptType::Read } else { ReceiptType::ReadPrivate };
        let sent = self.timeline.mark_as_read(kind).await.map_err(|e| engine::short(&e.to_string()))?;
        if let Some(e) = self.timeline.latest_event_id().await
            && self.timeline.fully_read_event_id().as_ref() != Some(&e)
        {
            let _ = self.timeline.send_single_receipt(ReceiptType::FullyRead, e).await;
        }
        if self.room.is_marked_unread() {
            let _ = self.room.set_unread_flag(false).await;
        }
        Ok(sent)
    }
}

/// Two people with the same name are told apart by their IDs.
fn shown_name(name: Option<&str>, twice: bool, id: &UserId) -> String {
    let n = person(name, id.as_str());
    if twice { format!("{n} ({id})") } else { n }
}

/// Follows the timeline: only what changed is worked out again.
async fn follow(w: std::sync::Weak<Talk>, mut items: Vector<Arc<TimelineItem>>, stream: impl futures_util::Stream<Item = Vec<VectorDiff<Arc<TimelineItem>>>>) {
    let mut stream = Box::pin(stream);
    let mut known: HashMap<String, (Arc<TimelineItem>, Arc<Line>)> = HashMap::new();
    let mut asked: HashSet<OwnedEventId> = HashSet::new();
    let mut newest: Option<String> = None;
    let mut first = true;
    loop {
        {
            let Some(t) = w.upgrade() else { return };
            let mut lines = Vec::with_capacity(items.len());
            let mut next = HashMap::with_capacity(items.len());
            for i in items.iter() {
                let key = i.unique_id().0.clone();
                let line = match known.remove(&key) {
                    Some((old, line)) if Arc::ptr_eq(&old, i) => Some(line),
                    _ => t.line(i, &mut asked).map(Arc::new),
                };
                if let Some(line) = line {
                    next.insert(key.clone(), (i.clone(), line.clone()));
                    lines.push((key, line));
                }
            }
            known = next;
            // the kit lets go of everything when somebody's ignored, or no longer:
            // what's there now is asked for as at the beginning
            if !first && !lines.iter().any(|l| !matches!(*l.1, Line::Day(_) | Line::Unread | Line::Start)) {
                first = true;
                newest = None;
                t.more.store(true, Ordering::Release);
            }
            // a ring on the water for a message that wasn't there before
            let last = lines.iter().rev().find_map(|(k, l)| match &**l {
                Line::Message(m) => Some((k.clone(), m.mine)),
                _ => None,
            });
            if let Some((k, mine)) = last
                && newest.as_ref() != Some(&k)
            {
                if !first && lines.iter().rev().take(6).any(|l| l.0 == k) {
                    tell(Event::Ripple { talk: t.id, mine });
                }
                newest = Some(k);
            }
            let enough = lines.iter().filter(|l| matches!(*l.1, Line::Message(_))).count() >= 30;
            let more = t.more.load(Ordering::Acquire) && !lines.iter().any(|l| matches!(*l.1, Line::Start));
            tell(Event::Lines { talk: t.id, lines, more, loading: first && !enough && more });
            if first {
                first = false;
                if !enough && more {
                    // the first screenful, which may take a few steps through
                    // comings and goings
                    let w = w.clone();
                    engine::go(async move {
                        for _ in 0..4 {
                            let Some(t) = w.upgrade() else { return };
                            let again = t.earlier().await.unwrap_or(false);
                            let n = t.timeline.items().await.iter().filter(|i| i.as_event().is_some_and(|e| e.content().is_message())).count();
                            if !again || n >= 30 {
                                break;
                            }
                        }
                        if let Some(t) = w.upgrade() {
                            tell(Event::Typing { talk: t.id, names: vec![] });
                        }
                    });
                }
            }
        }
        // several at once, if they come close together
        let Some(diffs) = stream.next().await else { return };
        for d in diffs {
            d.apply(&mut items);
        }
        let until = tokio::time::Instant::now() + Duration::from_millis(24);
        while let Ok(Some(diffs)) = tokio::time::timeout_at(until, stream.next()).await {
            for d in diffs {
                d.apply(&mut items);
            }
        }
    }
}

impl Talk {
    fn line(&self, i: &Arc<TimelineItem>, asked: &mut HashSet<OwnedEventId>) -> Option<Line> {
        match i.kind() {
            TimelineItemKind::Virtual(v) => Some(match v {
                VirtualTimelineItem::DateDivider(t) => Line::Day(i64::from(t.as_secs())),
                VirtualTimelineItem::ReadMarker => Line::Unread,
                VirtualTimelineItem::TimelineStart => Line::Start,
            }),
            TimelineItemKind::Event(e) => self.event(e, asked),
        }
    }

    fn event(&self, e: &EventTimelineItem, asked: &mut HashSet<OwnedEventId>) -> Option<Line> {
        let sender = e.sender();
        let (name, avatar) = match e.sender_profile() {
            TimelineDetails::Ready(p) => {
                let n = shown_name(p.display_name.as_deref(), p.display_name_ambiguous, sender);
                (n, p.avatar_url.as_ref().map(|u| u.to_string()))
            }
            _ => self.person(sender),
        };
        let at = i64::from(e.timestamp().as_secs());
        let m = match e.content() {
            // a letter of your own, on its way: nobody sees those
            TimelineItemContent::MsgLike(m) if matches!(&m.kind, MsgLikeKind::Other(o) if o.event_type().to_string() == super::letters::KIND) => return None,
            TimelineItemContent::MsgLike(m) => m,
            other => return note(other, &name, sender.as_str(), &|u| self.person(u).0).map(|words| Line::Note { mine: e.is_own(), who: name, words }),
        };
        let reply = m.in_reply_to.as_ref().map(|r| {
            let mut q = Quote { event: r.event_id.to_string(), name: String::new(), words: String::new(), mine: false };
            match &r.event {
                TimelineDetails::Ready(x) => {
                    q.name = match &x.sender_profile {
                        TimelineDetails::Ready(p) => shown_name(p.display_name.as_deref(), p.display_name_ambiguous, &x.sender),
                        _ => self.person(&x.sender).0,
                    };
                    q.mine = x.sender == self.live.user;
                    q.words = sum_up(&x.content, &q.name, x.sender.as_str());
                }
                TimelineDetails::Unavailable => {
                    if let Some(id) = e.event_id()
                        && asked.insert(id.to_owned())
                    {
                        let (id, talk) = (id.to_owned(), self.id);
                        engine::go(async move {
                            if let Ok(t) = need(talk) {
                                let _ = t.timeline.fetch_details_for_event(&id).await;
                            }
                        });
                    }
                }
                TimelineDetails::Error(_) => q.words = "A message that can’t be shown".into(),
                TimelineDetails::Pending => {}
            }
            q
        });
        let me = &self.live.user;
        let reactions = e
            .reactions()
            .iter()
            .map(|(k, by)| Reaction {
                key: clean(k),
                count: by.len(),
                mine: by.contains_key(me),
                names: by.keys().map(|u| if u == me { "You".into() } else { self.person(u).0 }).collect(),
            })
            .collect();
        let readers = e
            .read_receipts()
            .keys()
            .filter(|u| *u != me)
            .map(|u| {
                let (name, avatar) = self.person(u);
                Reader { id: u.to_string(), name, avatar }
            })
            .collect();
        let account = &self.live.id;
        let mut edited = false;
        let body = match &m.kind {
            MsgLikeKind::Message(x) => {
                edited = x.is_edited();
                message_body(account, x.msgtype(), e.contains_only_emojis())
            }
            MsgLikeKind::Sticker(s) => {
                let c = s.content();
                let source = MediaSource::from(c.source.clone());
                let (w, h) = (int(c.info.width), int(c.info.height));
                let url = media::picture(account, &source, c.info.thumbnail_source.as_ref(), w, h, int(c.info.size) as u64);
                Body::Picture { full: media::whole(account, &source), url, w, h, name: clean(&c.body), sticker: true, caption: None }
            }
            MsgLikeKind::Poll(p) => {
                let r = p.results();
                let answers = r
                    .answers
                    .iter()
                    .map(|a| {
                        let v = r.votes.get(&a.id);
                        Answer { id: a.id.clone(), text: clean(&a.text), votes: v.map_or(0, Vec::len), mine: v.is_some_and(|v| v.contains(me)) }
                    })
                    .collect();
                let people: HashSet<&OwnedUserId> = r.votes.values().flatten().collect();
                Body::Poll { question: r.question.clone(), answers, ended: r.end_time.is_some(), many: r.max_selections > 1, votes: people.len() }
            }
            MsgLikeKind::Redacted => Body::Gone,
            MsgLikeKind::UnableToDecrypt(x) => Body::Shut { words: shut_words(x.utd_cause()).into() },
            MsgLikeKind::LiveLocation(_) => Body::Other("Shares where they are. Tubcal doesn’t show live places.".into()),
            MsgLikeKind::Other(_) => Body::Other("Something Tubcal can’t show yet".into()),
        };
        let state = match e.send_state() {
            None | Some(EventSendState::Sent { .. }) => Sending::Sent,
            Some(EventSendState::NotSentYet { progress }) => Sending::Going(progress.as_ref().map(|p| p.progress.current as f32 / p.progress.total.max(1) as f32)),
            Some(EventSendState::SendingFailed { error, is_recoverable }) => {
                if *is_recoverable { Sending::Failed("Not sent: the server can’t be reached. It goes out when it can.".into()) } else { Sending::Failed(engine::words(error)) }
            }
        };
        Some(Line::Message(Box::new(Message {
            item: e.identifier(),
            event: e.event_id().map(|i| i.to_string()),
            sender: sender.to_string(),
            name,
            avatar,
            mine: e.is_own(),
            at,
            reply,
            reactions,
            edited,
            state,
            shield: if self.room.encryption_state().is_encrypted() && !matches!(body, Body::Gone | Body::Shut { .. }) { shield(e.get_shield(true)) } else { None },
            readers,
            can_edit: e.is_editable(),
            can_reply: e.can_be_replied_to(),
            loud: e.is_highlighted(),
            letter: e.original_json().filter(|_| matches!(m.kind, MsgLikeKind::Message(_))).and_then(|r| super::letters::beside(r, e.encryption_info(), self.room.encryption_state().is_encrypted())),
            body,
        })))
    }
}

fn int(n: Option<matrix_sdk::ruma::UInt>) -> u32 {
    n.map(|n| u64::from(n).min(u64::from(u32::MAX)) as u32).unwrap_or(0)
}

fn words_of(text: &str, f: Option<&FormattedBody>) -> Words {
    let html = f.filter(|f| f.format == MessageFormat::Html && f.body.len() < 200_000).map(|f| f.body.clone());
    Words { text: text.to_string(), html }
}

fn message_body(account: &str, t: &MessageType, emoji: bool) -> Body {
    let caption = |c: Option<&str>, f: Option<&FormattedBody>| c.filter(|c| !c.trim().is_empty()).map(|c| words_of(c, f));
    match t {
        MessageType::Text(x) => Body::Text { words: words_of(&x.body, x.formatted.as_ref()), emote: false, notice: false, emoji },
        MessageType::Emote(x) => Body::Text { words: words_of(&x.body, x.formatted.as_ref()), emote: true, notice: false, emoji: false },
        MessageType::Notice(x) => Body::Text { words: words_of(&x.body, x.formatted.as_ref()), emote: false, notice: true, emoji: false },
        MessageType::ServerNotice(x) => Body::Text { words: words_of(&x.body, None), emote: false, notice: true, emoji: false },
        MessageType::Image(x) => {
            let i = x.info.as_deref();
            let (w, h, size) = (int(i.and_then(|i| i.width)), int(i.and_then(|i| i.height)), int(i.and_then(|i| i.size)) as u64);
            Body::Picture {
                url: media::picture(account, &x.source, i.and_then(|i| i.thumbnail_source.as_ref()), w, h, size),
                full: media::whole(account, &x.source),
                w,
                h,
                name: clean(x.filename()),
                sticker: false,
                caption: caption(x.caption(), x.formatted_caption()),
            }
        }
        MessageType::Video(x) => {
            let i = x.info.as_deref();
            Body::Video {
                still: i.and_then(|i| i.thumbnail_source.as_ref()).map(|s| media::whole(account, s)).unwrap_or_default(),
                full: media::whole(account, &x.source),
                w: int(i.and_then(|i| i.width)),
                h: int(i.and_then(|i| i.height)),
                name: clean(x.filename()),
                size: int(i.and_then(|i| i.size)) as u64,
                secs: i.and_then(|i| i.duration).map_or(0.0, |d| d.as_secs_f64()),
                caption: caption(x.caption(), x.formatted_caption()),
            }
        }
        MessageType::Audio(x) => {
            let i = x.info.as_deref();
            let secs = x.audio.as_ref().map(|a| a.duration).or(i.and_then(|i| i.duration)).map_or(0.0, |d| d.as_secs_f64());
            let size = int(i.and_then(|i| i.size)) as u64;
            let full = media::whole(account, &x.source);
            if x.voice.is_some() {
                let wave = x.audio.as_ref().map(|a| a.waveform.iter().map(|v| u64::from(v.get()) as f32 / 1024.0).collect()).unwrap_or_default();
                return Body::Voice { full, secs, wave };
            }
            Body::Sound { full, name: clean(x.filename()), secs, size, mime: i.and_then(|i| i.mimetype.clone()).unwrap_or_default(), caption: caption(x.caption(), x.formatted_caption()) }
        }
        MessageType::File(x) => {
            let i = x.info.as_deref();
            Body::File {
                full: media::whole(account, &x.source),
                name: clean(x.filename()),
                size: int(i.and_then(|i| i.size)) as u64,
                mime: i.and_then(|i| i.mimetype.clone()).unwrap_or_default(),
                caption: caption(x.caption(), x.formatted_caption()),
            }
        }
        MessageType::Location(x) => Body::Place { words: clean(&x.body), geo: x.geo_uri.clone() },
        MessageType::VerificationRequest(_) => Body::Other("Asked to verify each other".into()),
        other => Body::Text { words: words_of(other.body(), None), emote: false, notice: false, emoji: false },
    }
}

/// A message in one line, for the list, a quote or a notice.
pub fn message_words(t: &MessageType) -> String {
    let with = |what: &str, c: Option<&str>| match c.map(clean).filter(|c| !c.is_empty()) {
        Some(c) => format!("{what}: {c}"),
        None => what.to_string(),
    };
    match t {
        MessageType::Text(x) => spoken(&x.body, x.formatted.as_ref()),
        MessageType::Notice(x) => spoken(&x.body, x.formatted.as_ref()),
        MessageType::Emote(x) => spoken(&x.body, x.formatted.as_ref()),
        MessageType::Image(x) => with("Picture", x.caption()),
        MessageType::Video(x) => with("Video", x.caption()),
        MessageType::Audio(x) if x.voice.is_some() => "Voice message".into(),
        MessageType::Audio(x) => with("Sound", Some(x.filename())),
        MessageType::File(x) => with("File", Some(x.filename())),
        MessageType::Location(_) => "A place".into(),
        MessageType::VerificationRequest(_) => "Asked to verify each other".into(),
        other => clean(other.body()),
    }
}

/// Text without its quoted beginning (old replies carry one), on one line,
/// with what was hidden still hidden.
fn spoken(body: &str, f: Option<&FormattedBody>) -> String {
    if f.is_some_and(|f| f.body.contains("data-mx-spoiler")) {
        return "Hidden words".into();
    }
    let mut lines = body.lines().peekable();
    if f.is_some_and(|f| f.body.contains("<mx-reply>")) {
        while lines.peek().is_some_and(|l| l.starts_with('>')) {
            lines.next();
        }
    }
    let s = lines.map(clean).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    s.chars().take(240).collect()
}

/// `who` and `sender`: whose it is, by name and by address.
pub fn sum_up(c: &TimelineItemContent, who: &str, sender: &str) -> String {
    match c {
        TimelineItemContent::MsgLike(m) => match &m.kind {
            MsgLikeKind::Message(x) => message_words(x.msgtype()),
            MsgLikeKind::Sticker(s) => format!("Sticker: {}", clean(&s.content().body)),
            MsgLikeKind::Poll(p) => format!("Poll: {}", clean(&p.results().question)),
            MsgLikeKind::Redacted => "Message deleted".into(),
            MsgLikeKind::UnableToDecrypt(_) => "A message this device can’t read".into(),
            _ => "Something Tubcal can’t show yet".into(),
        },
        other => note(other, who, sender, &|u| person(None, u.as_str())).unwrap_or_default(),
    }
}

/// What happened, after a name: "joined". None: not worth a line.
fn note(c: &TimelineItemContent, who: &str, sender: &str, name: &dyn Fn(&UserId) -> String) -> Option<String> {
    use matrix_sdk_ui::timeline::AnyOtherStateEventContentChange as S;
    Some(match c {
        TimelineItemContent::MembershipChange(m) => {
            let them = m.display_name().map(|n| person(Some(&n), m.user_id().as_str())).unwrap_or_else(|| name(m.user_id()));
            let own = m.user_id().as_str() == sender || them == who;
            match m.change()? {
                MembershipChange::Joined | MembershipChange::InvitationAccepted | MembershipChange::KnockAccepted if own => "joined".into(),
                MembershipChange::KnockAccepted => format!("let {them} in"),
                MembershipChange::Left => "left".into(),
                MembershipChange::Invited => format!("invited {them}"),
                MembershipChange::Kicked => format!("removed {them}"),
                MembershipChange::Banned | MembershipChange::KickedAndBanned => format!("banned {them}"),
                MembershipChange::Unbanned => format!("lifted the ban on {them}"),
                MembershipChange::InvitationRejected => "declined the invitation".into(),
                MembershipChange::InvitationRevoked => format!("took back the invitation to {them}"),
                MembershipChange::Knocked => "asks to join".into(),
                MembershipChange::KnockRetracted => "no longer asks to join".into(),
                MembershipChange::KnockDenied => format!("declined {them}"),
                _ => return None,
            }
        }
        TimelineItemContent::ProfileChange(p) => {
            let new = p.displayname_change().map(|c| c.new.as_deref().map(clean));
            match new {
                Some(Some(n)) if !n.is_empty() => format!("is now called {n}"),
                Some(_) => "took their name off".into(),
                None if p.avatar_url_change().is_some() => "changed their picture".into(),
                None => return None,
            }
        }
        TimelineItemContent::OtherState(s) => match s.content() {
            S::RoomCreate(_) => "started this conversation".into(),
            S::RoomEncryption(_) => "turned on encryption".into(),
            S::RoomName(n) => match content_str(n, |c| c.name.clone()) {
                Some(n) if !n.is_empty() => format!("named it “{}”", clean(&n)),
                _ => "took the name off".into(),
            },
            S::RoomTopic(_) => "changed what it’s about".into(),
            S::RoomAvatar(_) => "changed its picture".into(),
            S::RoomPinnedEvents(_) => "changed what’s pinned".into(),
            S::RoomTombstone(_) => "moved this conversation to a new room".into(),
            S::RoomJoinRules(_) => "changed who can join".into(),
            S::RoomHistoryVisibility(_) => "changed who can read earlier messages".into(),
            _ => return None,
        },
        TimelineItemContent::CallInvite => "called from an app whose calls Tubcal can’t take.".into(),
        TimelineItemContent::RtcNotification { .. } => "started a call".into(),
        _ => return None,
    })
}

/// What happened, as said to the one who did it.
pub fn yours(words: &str) -> String {
    for (a, b) in [("is ", "are "), ("asks ", "ask "), ("no longer asks ", "no longer ask "), ("took their ", "took your "), ("changed their ", "changed your ")] {
        if let Some(rest) = words.strip_prefix(a) {
            return format!("{b}{rest}");
        }
    }
    words.to_string()
}

fn content_str<C, F>(c: &matrix_sdk::ruma::events::StateEventContentChange<C>, f: F) -> Option<String>
where
    C: matrix_sdk::ruma::events::StaticStateEventContent + matrix_sdk::ruma::events::RedactContent,
    C::Redacted: matrix_sdk::ruma::events::RedactedStateEventContent,
    F: Fn(&C) -> String,
{
    match c {
        matrix_sdk::ruma::events::StateEventContentChange::Original { content, .. } => Some(f(content)),
        _ => None,
    }
}

/// Why a message can't be read, and what would help.
fn shut_words(c: Option<UtdCause>) -> &'static str {
    match c {
        Some(UtdCause::SentBeforeWeJoined) => "Sent before you joined. Only those who were here can read it.",
        Some(UtdCause::HistoricalMessageAndDeviceIsUnverified) => "Sent before this device was yours. Confirm the device to read it.",
        Some(UtdCause::HistoricalMessageAndBackupIsDisabled) => "Sent before you signed in here, and your account has no backup of its keys.",
        Some(UtdCause::VerificationViolation) => "The sender’s identity changed after you had verified them.",
        Some(UtdCause::UnsignedDevice | UtdCause::UnknownDevice) => "Sent from a device its owner hasn’t confirmed.",
        Some(UtdCause::WithheldForUnverifiedOrInsecureDevice) => "The sender only writes to confirmed devices. Confirm this one to read what comes next.",
        Some(UtdCause::WithheldBySender) => "The sender’s app didn’t give this device the key.",
        Some(UtdCause::Malformed) => "This message is damaged.",
        _ => "Waiting for the key to this message.",
    }
}

fn shield(s: TimelineEventShieldState) -> Option<Shield> {
    let (red, code) = match s {
        TimelineEventShieldState::Red { code } => (true, code),
        TimelineEventShieldState::Grey { code } => (false, code),
        TimelineEventShieldState::None => return None,
    };
    let words = match code {
        TimelineEventShieldStateCode::AuthenticityNotGuaranteed => {
            // every message read from a backup says so: it isn't a warning
            return None;
        }
        TimelineEventShieldStateCode::UnknownDevice => "Sent from a device that’s unknown or was removed.",
        TimelineEventShieldStateCode::UnsignedDevice => "Sent from a device its owner hasn’t confirmed.",
        TimelineEventShieldStateCode::UnverifiedIdentity => return None,
        TimelineEventShieldStateCode::VerificationViolation => "You had verified this person, and their identity has changed since.",
        TimelineEventShieldStateCode::MismatchedSender => "The sender’s name doesn’t match the key it was sent with.",
        TimelineEventShieldStateCode::SentInClear => "Sent without encryption.",
    };
    Some(Shield { red, words: words.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::message::TextMessageEventContent;

    #[test]
    fn a_line_leaves_out_the_old_kind_of_quote() {
        let t = TextMessageEventContent::html("> <@a:b.c> before\n> more\n\nYes,\nagreed", "<mx-reply>x</mx-reply>Yes,<br>agreed");
        assert_eq!(message_words(&MessageType::Text(t)), "Yes, agreed");
        // and a quote somebody wrote themselves stays
        assert_eq!(message_words(&MessageType::Text(TextMessageEventContent::plain("> so it is"))), "> so it is");
    }

    #[test]
    fn hidden_words_stay_hidden_in_the_list() {
        let t = TextMessageEventContent::html("the butler did it", "<span data-mx-spoiler>the butler did it</span>");
        assert_eq!(message_words(&MessageType::Text(t)), "Hidden words");
    }
}

//! What you write, on its way out.

use super::engine::{self, words};
use super::media::Parcel;
use super::talk::{self, Talk};
use super::verify;
use matrix_sdk::attachment::{AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo, Thumbnail};
use matrix_sdk::room::edit::EditedContent;
use matrix_sdk::ruma::events::room::message::{FormattedBody, RoomMessageEventContentWithoutRelation, TextMessageEventContent};
use matrix_sdk::ruma::events::{AnyMessageLikeEventContent, Mentions};
use matrix_sdk::ruma::{EventId, OwnedUserId, UInt, UserId};
use matrix_sdk_ui::timeline::{AttachmentConfig, AttachmentSource, SendTarget, TimelineEventItemId};
use std::collections::BTreeSet;
use std::time::Duration;

/// A message as it's written: the text, and who "@Anna" is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub text: String,
    /// What's in the text ("@Anna"), and whose ID it stands for.
    pub names: Vec<(String, String)>,
}

/// `<` is a character here, not the start of a tag: what you type is what they
/// see. Inside code it's left to Markdown.
fn no_tags(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut fence = false;
    for (n, line) in md.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            out.push_str(line);
            continue;
        }
        let mut code = false;
        for c in line.chars() {
            match c {
                '`' => {
                    code = !code;
                    out.push(c);
                }
                '<' if !fence && !code => out.push_str("&lt;"),
                '&' if !fence && !code => out.push_str("&amp;"),
                c => out.push(c),
            }
        }
    }
    out
}

fn md_escape(s: &str) -> String {
    s.chars().flat_map(|c| if c.is_ascii_punctuation() { vec!['\\', c] } else { vec![c] }).collect()
}

/// The message to send. Markdown is understood, and a person who's named gets a
/// link, and hears of it.
pub fn compose(d: &Draft) -> RoomMessageEventContentWithoutRelation {
    let (emote, text) = match d.text.strip_prefix("/me ") {
        Some(t) => (true, t.trim()),
        None => (false, d.text.trim()),
    };
    let mut md = no_tags(text);
    let mut ids = BTreeSet::<OwnedUserId>::new();
    // the longest first: "@Anna Berg" before "@Anna"
    let mut names = d.names.clone();
    names.sort_by_key(|n| std::cmp::Reverse(n.0.len()));
    let mut marks: Vec<String> = vec![];
    for (shown, id) in &names {
        let Ok(u) = UserId::parse(id) else { continue };
        let typed = no_tags(shown);
        if !md.contains(&typed) {
            continue;
        }
        let link = format!("[{}]({})", md_escape(shown.trim_start_matches('@')), u.matrix_to_uri());
        let mark = format!("\u{e000}{}\u{e001}", marks.len());
        md = md.replace(&typed, &mark);
        marks.push(link);
        ids.insert(u);
    }
    let room = md.split_whitespace().any(|w| w.trim_matches(|c: char| c.is_ascii_punctuation() && c != '@') == "@room");
    for (n, link) in marks.iter().enumerate() {
        md = md.replace(&format!("\u{e000}{n}\u{e001}"), link);
    }
    let html = FormattedBody::markdown(&md);
    let mut c = match (html, emote) {
        (Some(h), false) => RoomMessageEventContentWithoutRelation::text_html(text, h.body),
        (Some(h), true) => RoomMessageEventContentWithoutRelation::emote_html(text, h.body),
        (None, false) => RoomMessageEventContentWithoutRelation::text_plain(text),
        (None, true) => RoomMessageEventContentWithoutRelation::emote_plain(text),
    };
    // always there, even empty: then the other side doesn't guess from the words
    let mut m = Mentions::with_user_ids(ids);
    m.room = room;
    c.mentions = Some(m);
    c
}

/// The open conversation, to say something in.
async fn open(talk: u64) -> Result<std::sync::Arc<Talk>, String> {
    let t = talk::need(talk)?;
    if verify::held(&t.live, &t.room).await { Err(verify::HELD.into()) } else { Ok(t) }
}

pub async fn text(talk: u64, d: Draft, reply: Option<String>) -> Result<(), String> {
    let t = open(talk).await?;
    let c = compose(&d);
    let said = match reply {
        Some(r) => t.timeline.send_reply(c, EventId::parse(r).map_err(|e| e.to_string())?).await,
        None => t.timeline.send(AnyMessageLikeEventContent::RoomMessage(c.with_relation(None))).await,
    };
    said.map_err(|e| engine::short(&e.to_string()))?;
    let _ = t.room.clear_composer_draft(None).await;
    quiet(&t).await;
    Ok(())
}

pub async fn edit(talk: u64, item: TimelineEventItemId, d: Draft) -> Result<(), String> {
    let t = open(talk).await?;
    t.timeline.edit(&item, EditedContent::RoomMessage(compose(&d))).await.map_err(|e| engine::short(&e.to_string()))
}

pub async fn react(talk: u64, item: TimelineEventItemId, key: String) -> Result<(), String> {
    open(talk).await?.timeline.toggle_reaction(&item, &key).await.map(|_| ()).map_err(|e| engine::short(&e.to_string()))
}

pub async fn take_back(talk: u64, item: TimelineEventItemId) -> Result<(), String> {
    talk::need(talk)?.timeline.redact(&item, None).await.map_err(|e| engine::short(&e.to_string()))
}

/// A message that didn't go out: once more, or not at all.
pub async fn again(talk: u64, item: TimelineEventItemId) -> Result<(), String> {
    let t = open(talk).await?;
    t.room.send_queue().set_enabled(true);
    t.timeline.retry_send(&item, SendTarget::Event).await.map(|_| ()).map_err(|e| engine::short(&e.to_string()))
}

pub async fn drop_it(talk: u64, item: TimelineEventItemId) -> Result<(), String> {
    talk::need(talk)?.timeline.abort_send(&item, SendTarget::Event).await.map(|_| ()).map_err(|e| engine::short(&e.to_string()))
}

pub async fn vote(talk: u64, poll: String, answers: Vec<String>) -> Result<(), String> {
    use matrix_sdk::ruma::events::poll::unstable_response::UnstablePollResponseEventContent;
    let t = open(talk).await?;
    let id = EventId::parse(poll).map_err(|e| e.to_string())?;
    let c = UnstablePollResponseEventContent::new(answers, id);
    t.timeline.send(AnyMessageLikeEventContent::UnstablePollResponse(c)).await.map(|_| ()).map_err(|e| engine::short(&e.to_string()))
}

pub async fn file(talk: u64, p: Parcel, caption: Draft, reply: Option<String>) -> Result<(), String> {
    let t = open(talk).await?;
    let size = Some(UInt::new_saturating(p.bytes.len() as u64));
    let side = |n: u32| (n > 0).then(|| UInt::from(n));
    let long = (p.secs > 0.0).then(|| Duration::from_secs_f64(p.secs));
    let info = if p.is_picture() {
        AttachmentInfo::Image(BaseImageInfo { height: side(p.h), width: side(p.w), size, ..Default::default() })
    } else if p.is_video() {
        AttachmentInfo::Video(BaseVideoInfo { height: side(p.h), width: side(p.w), duration: long, size, ..Default::default() })
    } else if p.mime.starts_with("audio/") {
        AttachmentInfo::Audio(BaseAudioInfo { duration: long, size, ..Default::default() })
    } else {
        AttachmentInfo::File(BaseFileInfo { size })
    };
    let thumbnail = p.small.as_ref().map(|(b, w, h)| Thumbnail {
        size: UInt::new_saturating(b.len() as u64),
        data: b.clone(),
        content_type: "image/jpeg".parse().expect("a kind"),
        width: UInt::from(*w),
        height: UInt::from(*h),
    });
    let mut c = AttachmentConfig { info: Some(info), thumbnail, ..Default::default() };
    if !caption.text.trim().is_empty() {
        let made = compose(&caption);
        c.mentions = made.mentions;
        if let matrix_sdk::ruma::events::room::message::MessageType::Text(x) = made.msgtype {
            c.caption = Some(TextMessageEventContent::from(x));
        }
    }
    c.in_reply_to = reply.and_then(|r| EventId::parse(r).ok());
    put(&t, p.bytes.as_ref().clone(), p.name.clone(), &p.mime, c).await
}

async fn put(t: &Talk, bytes: Vec<u8>, filename: String, mime: &str, c: AttachmentConfig) -> Result<(), String> {
    if let Ok(max) = t.live.client.load_or_fetch_max_upload_size().await
        && bytes.len() as u64 > u64::from(max)
    {
        return Err(format!("This server takes files of up to {}.", size_words(u64::from(max))));
    }
    let mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
    t.timeline.send_attachment(AttachmentSource::Data { bytes, filename }, mime, c).use_send_queue().await.map_err(|e| engine::short(&e.to_string()))
}

pub async fn voice(talk: u64, ogg: Vec<u8>, secs: f64, wave: Vec<f32>, reply: Option<String>) -> Result<(), String> {
    let t = open(talk).await?;
    let info = BaseAudioInfo { duration: Some(Duration::from_secs_f64(secs)), size: Some(UInt::new_saturating(ogg.len() as u64)), waveform: Some(wave) };
    let c = AttachmentConfig { info: Some(AttachmentInfo::Voice(info)), in_reply_to: reply.and_then(|r| EventId::parse(r).ok()), ..Default::default() };
    put(&t, ogg, "voice.ogg".into(), "audio/ogg; codecs=opus", c).await
}

/// You're writing. Nobody hears of it unless you said they may.
pub async fn writing(talk: u64, on: bool) {
    if !engine::rules().typing {
        return;
    }
    if let Ok(t) = talk::need(talk) {
        let _ = t.room.typing_notice(on).await;
    }
}

async fn quiet(t: &Talk) {
    if engine::rules().typing {
        let _ = t.room.typing_notice(false).await;
    }
}

/// What was being written, kept in the account's encrypted store.
pub async fn keep_draft(account: String, room: String, text: String, reply: Option<String>) -> Result<(), String> {
    use matrix_sdk::{ComposerDraft, ComposerDraftType};
    let r = engine::need(&account)?.room(&room)?;
    if text.trim().is_empty() {
        return r.clear_composer_draft(None).await.map_err(|e| words(&e));
    }
    let draft_type = match reply.and_then(|r| EventId::parse(r).ok()) {
        Some(event_id) => ComposerDraftType::Reply { event_id },
        None => ComposerDraftType::NewMessage,
    };
    r.save_composer_draft(ComposerDraft { plain_text: text, html_text: None, draft_type, attachments: vec![] }, None).await.map_err(|e| words(&e))
}

pub async fn draft(account: String, room: String) -> Option<(String, Option<String>)> {
    use matrix_sdk::ComposerDraftType;
    let d = engine::need(&account).ok()?.room(&room).ok()?.load_composer_draft(None).await.ok()??;
    let reply = match d.draft_type {
        ComposerDraftType::Reply { event_id } => Some(event_id.to_string()),
        _ => None,
    };
    Some((d.plain_text, reply))
}

pub fn size_words(n: u64) -> String {
    match n {
        0..1024 => format!("{n} bytes"),
        1024..1_048_576 => format!("{} KB", n / 1024),
        1_048_576..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", n as f64 / 1_073_741_824.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::message::MessageType;

    fn html(c: &RoomMessageEventContentWithoutRelation) -> Option<String> {
        match &c.msgtype {
            MessageType::Text(t) => t.formatted.as_ref().map(|f| f.body.clone()),
            MessageType::Emote(t) => t.formatted.as_ref().map(|f| f.body.clone()),
            _ => None,
        }
    }

    fn draft(s: &str) -> Draft {
        Draft { text: s.into(), names: vec![] }
    }

    #[test]
    fn plain_words_go_out_plain() {
        let c = compose(&draft("See you at six"));
        assert_eq!((c.msgtype.body(), html(&c)), ("See you at six", None));
        let c = compose(&draft("**Six**, not seven"));
        assert_eq!(html(&c).unwrap(), "<strong>Six</strong>, not seven");
    }

    #[test]
    fn a_tag_you_type_is_words_to_them() {
        for t in ["use <b> here", "a <script>alert(1)</script> **b**", "x &lt; y **b**"] {
            let h = html(&compose(&draft(t))).unwrap_or_default();
            assert!(!h.contains("<b>") && !h.contains("<script>"), "{h}");
            assert!(!h.contains("&amp;amp;"), "{h}");
        }
        assert_eq!(html(&compose(&draft("`a < b && c`"))).unwrap(), "<code>a &lt; b &amp;&amp; c</code>");
    }

    #[test]
    fn a_person_who_is_named_hears_of_it_and_nobody_else() {
        let d = Draft {
            text: "@Anna Berg and @Anna, look".into(),
            names: vec![("@Anna".into(), "@a:x.org".into()), ("@Anna Berg".into(), "@ab:x.org".into()), ("@Bo".into(), "@bo:x.org".into())],
        };
        let c = compose(&d);
        assert_eq!(c.msgtype.body(), "@Anna Berg and @Anna, look");
        assert_eq!(html(&c).unwrap(), "<a href=\"https://matrix.to/#/@ab:x.org\">Anna Berg</a> and <a href=\"https://matrix.to/#/@a:x.org\">Anna</a>, look");
        let m = c.mentions.unwrap();
        assert_eq!(m.user_ids.iter().map(|u| u.as_str()).collect::<Vec<_>>(), ["@a:x.org", "@ab:x.org"]);
        assert!(!m.room);
        assert!(compose(&draft("hello @room!")).mentions.unwrap().room);
        assert!(!compose(&draft("mail me@room.org")).mentions.unwrap().room);
    }

    #[test]
    fn a_name_with_markup_in_it_is_only_a_name() {
        let d = Draft { text: "hi @*x*](http://e.vil)".into(), names: vec![("@*x*](http://e.vil)".into(), "@a:x.org".into())] };
        let h = html(&compose(&d)).unwrap();
        assert!(h.starts_with("hi <a href=\"https://matrix.to/#/@a:x.org\">*x*](http://e.vil)</a>"), "{h}");
    }

    #[test]
    fn an_action_is_one() {
        assert!(matches!(compose(&draft("/me waves")).msgtype, MessageType::Emote(e) if e.body == "waves"));
    }
}

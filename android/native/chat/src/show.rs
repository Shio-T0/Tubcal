//! Lines, as Kotlin draws them.

use crate::blocks::{self, Block};
use crate::chat::gather::{self, GROUPS, Plan, USUAL, day, emoji_fits, kind_words, names, note};
use crate::chat::text;
use crate::fmt;
use crate::matrix::find::May;
use crate::matrix::rooms::Card;
use crate::matrix::send::size_words;
use crate::matrix::talk::{Body, Line, Message, Sending, Words};
use serde_json::{Value, json};

pub fn face(account: &str, mxc: Option<&str>) -> String {
    crate::room::picture_of(account, mxc)
}

/// Whose drawn sign stands where there's no picture.
pub fn crest_of(c: &Card) -> &str {
    c.other.as_deref().filter(|_| c.direct).unwrap_or(&c.id)
}

fn paras(b: &[Block]) -> Value {
    serde_json::to_value(b).unwrap_or_default()
}

fn caption(c: &Option<Words>, open: bool) -> Value {
    c.as_ref().map(|w| paras(&text::read(w, open, None).blocks)).unwrap_or_else(|| json!([]))
}

/// What a line looks like depends on this besides its plan.
#[derive(Clone, PartialEq)]
pub struct Where {
    pub account: String,
    pub direct: bool,
    pub may: May,
}

pub fn line(p: &Plan, w: &Where) -> Value {
    let mut v = match &*p.line {
        Line::Day(at) => json!({ "kind": "day", "words": day(*at).0 }),
        Line::Start => json!({ "kind": "start" }),
        Line::Unread => json!({ "kind": "new" }),
        Line::Note { .. } => json!({ "kind": "note", "words": note(p), "more": p.folded.len() }),
        Line::Message(m) => message(p, m, w),
    };
    v["key"] = p.key.clone().into();
    if p.lit {
        v["lit"] = true.into();
    }
    v
}

fn message(p: &Plan, m: &Message, w: &Where) -> Value {
    let (state, progress, stuck) = match &m.state {
        Sending::Sent => (0, None, ""),
        Sending::Going(at) => (1, *at, ""),
        Sending::Failed(why) => (2, None, why.as_str()),
    };
    let shut = matches!(m.body, Body::Gone);
    let mut v = json!({
        "kind": "said", "who": m.name, "user": m.sender, "face": face(&w.account, m.avatar.as_deref()), "mine": m.mine,
        "event": m.event, "at": m.at, "first": p.first, "last": p.last, "waits": p.waits, "time": fmt::clock_at(m.at),
        "when": format!("{}, {}", day(m.at).0, fmt::clock_at(m.at)), "edited": m.edited,
        "can_edit": m.can_edit && !shut && !matches!(m.body, Body::Shut { .. }), "can_reply": m.can_reply && m.event.is_some() && !shut,
        "can_remove": m.event.is_some() && (m.mine || w.may.take_back_others) && !shut,
        // between two people every message is for you
        "loud": m.loud && !m.mine && !w.direct,
        "state": state, "progress": progress, "stuck": crate::here(stuck),
        "body": body(p, m),
    });
    if let Some(x) = &m.shield {
        v["shield"] = x.words.clone().into();
        v["red"] = x.red.into();
    }
    if let Some(q) = &m.reply {
        v["reply"] = json!({ "who": if q.mine { "You" } else { &q.name }, "words": q.words, "event": q.event });
    }
    if !m.reactions.is_empty() {
        v["marks"] = m.reactions.iter().map(|r| json!({ "sign": blocks::cut(&r.key, 24), "key": r.key, "count": r.count, "mine": r.mine, "who": names(&r.names) })).collect::<Vec<_>>().into();
    }
    if let Some(l) = m.letter.as_ref().filter(|_| w.direct) {
        v["letter"] = l.clone();
    }
    if !m.readers.is_empty() {
        if p.column {
            v["readers"] = m.readers.iter().take(6).map(|r| json!({ "name": r.name, "id": r.id, "face": face(&w.account, r.avatar.as_deref()) })).collect::<Vec<_>>().into();
            if m.readers.len() > 6 {
                v["readers_text"] = format!("and {} more", m.readers.len() - 6).into();
            }
        } else if m.mine {
            v["readers_text"] = if w.direct { "Read".into() } else { format!("Read by {}", m.readers.len()).into() };
        }
    }
    v
}

fn body(p: &Plan, m: &Message) -> Value {
    let file = |name: &str, mime: &str, size: u64| json!({ "name": name, "note": kind_words(name, mime, size) });
    let mut v = match &m.body {
        Body::Text { words, emote, notice, emoji } => {
            let t = text::read(words, p.open, emote.then_some(m.name.as_str()));
            json!({ "kind": "text", "paras": paras(&t.blocks), "emote": emote, "faint": notice, "big": emoji })
        }
        Body::Picture { url, full, w, h, sticker, caption: c, name } => {
            json!({ "kind": "picture", "url": url, "full": full, "w": w, "h": h, "sticker": sticker, "name": name, "caption": caption(c, p.open) })
        }
        Body::Video { still, w, h, secs, size, caption: c, name, .. } => {
            // opening it fetches all of it, so it says how much that is
            let long = (*secs > 0.0).then(|| fmt::length(*secs));
            let size = (*size > 0).then(|| size_words(*size));
            json!({ "kind": "video", "url": still, "w": w, "h": h, "name": name, "note": long.into_iter().chain(size).collect::<Vec<_>>().join(" · "), "caption": caption(c, p.open) })
        }
        Body::Voice { secs, wave, .. } => {
            let n = ((*secs * 5.0) as usize).clamp(24, 44);
            json!({ "kind": "voice", "secs": secs, "note": fmt::length(*secs), "wave": gather::shape(wave, n) })
        }
        Body::Sound { name, secs, size, mime, caption: c, .. } => {
            let mut v = file(name, mime, *size);
            // a long recording plays like a voice; without a length it's a file
            v["kind"] = if *secs > 0.0 { "sound" } else { "file" }.into();
            v["secs"] = (*secs).into();
            v["length"] = fmt::length(*secs).into();
            v["caption"] = caption(c, p.open);
            v
        }
        Body::File { name, size, mime, caption: c, .. } => {
            let mut v = file(name, mime, *size);
            v["kind"] = "file".into();
            v["mime"] = mime.clone().into();
            v["caption"] = caption(c, p.open);
            v
        }
        Body::Place { words, geo } => json!({ "kind": "place", "name": if words.is_empty() { "A place" } else { words }, "note": geo.trim_start_matches("geo:").split(';').next().unwrap_or("") }),
        Body::Poll { question, answers, ended, many, votes } => {
            let top = answers.iter().map(|a| a.votes).sum::<usize>().max(1);
            let n = fmt::plural_of(*votes, "vote", "votes");
            json!({
                "kind": "poll", "name": question, "over": ended, "many": many,
                "note": if *ended { format!("Closed · {n}") } else if *many { format!("{n} · you can pick more than one") } else { n },
                "answers": answers.iter().map(|a| json!({ "id": a.id, "text": a.text, "votes": a.votes, "share": a.votes as f32 / top as f32, "mine": a.mine })).collect::<Vec<_>>(),
            })
        }
        Body::Gone => json!({ "kind": "gone", "note": if m.mine { "You deleted this message" } else { "This message was deleted" } }),
        Body::Shut { words } => json!({ "kind": "shut", "note": crate::here(words) }),
        Body::Other(words) => json!({ "kind": "other", "note": words }),
    };
    if p.busy {
        v["busy"] = true.into();
    }
    v
}

pub fn emoji(find: &str) -> Value {
    let one = |e: &emojis::Emoji| json!([e.as_str(), e.name()]);
    let want = find.trim().to_lowercase();
    if want.is_empty() {
        let groups = GROUPS.iter().map(|(id, name, sign, of)| json!({ "id": id, "name": name, "sign": sign, "all": of.iter().flat_map(|g| g.emojis()).map(one).collect::<Vec<_>>() }));
        return json!({ "usual": USUAL, "groups": groups.collect::<Vec<_>>() });
    }
    let mut hits: Vec<(u8, usize, &emojis::Emoji)> = emojis::iter().enumerate().filter_map(|(i, e)| Some((emoji_fits(e, &want)?, i, e))).collect();
    hits.sort_by_key(|h| (h.0, h.1));
    json!({ "found": hits.into_iter().take(80).map(|h| one(h.2)).collect::<Vec<_>>() })
}

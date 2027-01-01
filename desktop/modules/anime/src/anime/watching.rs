//! The anime side of the player: the show around the episode on screen, its
//! other episodes, Sub or Dub, stepping over the opening, and the next episode
//! after a short countdown. The player calls in at the moments that matter
//! (`started`, `stream`, `tick`, `ended`, `stopped`); everything else here
//! answers the buttons.

use super::shape;
use crate::api::{Get, api};
use crate::images::{self, Size};
use crate::{Choice, Episode, Player, Watching, fmt, nav, player, pool, store, ui};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Seconds between one episode's end and the next one's start.
const COUNTDOWN: i32 = 8;
/// Played this far, AniList counts the episode (the backend marks it at the same point).
const COUNTED_AT: f64 = 0.8;

#[derive(Default)]
struct W {
    item: Value,
    show: i64,
    episode: i64,
    intro: Option<(f64, f64)>,
    outro: Option<(f64, f64)>,
    skipped: bool,
    counted: bool,
    timer: Option<slint::Timer>,
}

thread_local! {
    static S: RefCell<W> = RefCell::new(W::default());
}

fn w() -> Watching<'static> {
    tubcal_core::ui().global::<Watching>()
}

/// What the player tells the room about its episodes.
pub struct Watch;

impl player::Watcher for Watch {
    fn is_mine(&self, item: &Value) -> bool {
        !item.at("extra").s("stream_key").is_empty() || item.s("platform") == "anime"
    }
    fn started(&self, item: &Value) {
        started(item);
    }
    fn stopped(&self) {
        stopped();
    }
    fn stream(&self, data: &Value) {
        stream(data);
    }
    fn tick(&self, pos: f64, dur: f64) {
        tick(pos, dur);
    }
    fn ended(&self) -> bool {
        ended()
    }
    fn upscaling_too_slow(&self) {
        crate::upscale::too_slow();
    }
    fn playing_changed(&self) {
        super::playing_changed();
    }
}

pub fn init() {
    answer();
}

/// The buttons beside an episode are this room's from here on. Films & Series has
/// the same column, so they're taken again each time an episode starts.
fn answer() {
    let g = w();
    g.on_set_audio(|a| set_audio(&a));
    g.on_skip_now(skip_now);
    g.on_play(|n| {
        let show = S.with(|s| s.borrow().show);
        super::play_episode(show, n as i64);
    });
    g.on_open_show(|| {
        let show = S.with(|s| s.borrow().show);
        if show > 0 {
            player::minimize();
            nav::go(&format!("title:{show}"));
        }
    });
    g.on_next_now(|| {
        stop_countdown();
        player::next();
    });
    g.on_stay(|| {
        stop_countdown();
        super::party::stays();
    });
}

/// An episode starts playing (also another one of the same show).
pub fn started(item: &Value) {
    stop_countdown();
    player::take_column(answer);
    w().set_seasons(ModelRc::default());
    let x = item.at("extra");
    let show = x.i("anilist_id").unwrap_or(0);
    let episode = x.i("episode").unwrap_or(0);
    let same_show = S.with(|s| s.borrow().show == show);
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.item = item.clone();
        s.show = show;
        s.episode = episode;
        s.intro = None;
        s.outro = None;
        s.skipped = false;
        s.counted = false;
    });
    let g = w();
    g.set_show(show as i32);
    g.set_show_title(x.s("show").into());
    g.set_skip("".into());
    g.set_audios(ModelRc::default());
    g.set_audio(super::audio_of(show).into());
    if !same_show {
        g.set_cover(Image::default());
        g.set_episodes(ModelRc::default());
        g.set_playing_index(0);
        g.set_watched(0);
    }
    let cover = x.s("cover").to_string();
    images::when(&cover, Size::Thumb, move |img| {
        if S.with(|s| s.borrow().show) == show {
            w().set_cover(img);
        }
    });

    // under the picture: the episode, and the show as the channel
    let pl = ui().global::<Player>();
    let ep_title = x.s("episode_title");
    pl.set_title(if ep_title.is_empty() { format!("Episode {episode}") } else { format!("Episode {episode} · {ep_title}") }.into());
    pl.set_channel(x.s("show").into());
    g.set_line(format!("Episode {episode}").into());
    if let Some(m) = super::media(show) {
        show_details(&m, episode);
    }
    // History and Saved can open an episode before its title page has loaded.
    if show > 0 && pl.get_description().row_count() == 0 && super::detail_of(show).is_none() {
        pl.set_meta_loading(true);
        pool::bg(
            move || api().get(&format!("/anime/media/{show}")),
            move |result| {
                let Some(episode) = S.with(|s| {
                    let s = s.borrow();
                    (s.show == show).then_some(s.episode)
                }) else { return };
                ui().global::<Player>().set_meta_loading(false);
                if let Ok(m) = result {
                    super::remember_media(&m);
                    show_details(&m, episode);
                    episodes_changed();
                }
            },
        );
    }
    episodes_changed();
    super::ask_episodes(show);
}

fn show_details(m: &Value, episode: i64) {
    let total = m.i("episodes").unwrap_or(0);
    let mut bits = vec![if total > 0 { format!("Episode {episode} of {total}") } else { format!("Episode {episode}") }];
    bits.push(shape::format_word(m.s("format")));
    if let Some(st) = m.list("studios").first().and_then(Value::as_str) {
        bits.push(st.to_string());
    }
    w().set_line(bits.into_iter().filter(|b| !b.is_empty()).collect::<Vec<_>>().join(" · ").into());
    let desc = shape::plain(m.s("description"));
    if !desc.is_empty() {
        player::set_description(&desc);
    }
    let genres: Vec<slint::SharedString> = m.list("genres").iter().filter_map(Value::as_str).map(Into::into).collect();
    ui().global::<Player>().set_tags(ModelRc::new(VecModel::from(genres)));
}

/// What the source said about the stream: the languages it has, and where the
/// opening and ending are.
pub fn stream(data: &Value) {
    let span = |k: &str| {
        let t = data.at("skip").at(k);
        match (t.f("start"), t.f("end")) {
            (Some(a), Some(b)) if b > a + 5.0 => Some((a, b)),
            _ => None,
        }
    };
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.intro = span("intro");
        s.outro = span("outro");
    });
    let keys = data.at("audio_keys");
    let mut audios = Vec::new();
    for (k, label) in [("sub", "Subtitled"), ("dub", "Dubbed")] {
        if !keys.s(k).is_empty() || data.list("audio_options").iter().any(|o| o.as_str() == Some(k)) {
            audios.push(Choice { key: k.into(), label: label.into(), ..Default::default() });
        }
    }
    let g = w();
    g.set_audios(ModelRc::new(VecModel::from(audios)));
    if !data.s("audio").is_empty() {
        g.set_audio(data.s("audio").into());
    }
    // chapters from the timings, so the bar shows where the opening is
    let (intro, outro) = S.with(|s| (s.borrow().intro, s.borrow().outro));
    let mut chapters = Vec::new();
    if let Some((a, b)) = intro {
        if a > 1.0 {
            chapters.push((0.0, "Cold open".to_string()));
        }
        chapters.push((a, "Opening".to_string()));
        chapters.push((b, "Episode".to_string()));
    }
    if let Some((a, b)) = outro {
        if intro.is_none() {
            chapters.push((0.0, "Episode".to_string()));
        }
        chapters.push((a, "Ending".to_string()));
        chapters.push((b, "After the ending".to_string()));
    }
    if !chapters.is_empty() {
        player::set_chapters(chapters);
    }
}

/// Ten times a second while an episode plays.
pub fn tick(pos: f64, dur: f64) {
    let (intro, outro, skipped, counted, item) = S.with(|s| {
        let s = s.borrow();
        (s.intro, s.outro, s.skipped, s.counted, s.item.clone())
    });
    let inside = |span: Option<(f64, f64)>| span.is_some_and(|(a, b)| pos >= a && pos < b - 1.0);
    let (label, span, part) = if inside(intro) {
        // together, somebody presses it, and it's skipped for everyone
        if store::setting_b("anime_auto_skip") && !skipped && !super::party::together() {
            S.with(|s| s.borrow_mut().skipped = true);
            if let Some((_, b)) = intro {
                player::seek_to(b);
            }
            ("", None, "")
        } else {
            ("Skip the opening", intro, "Opening")
        }
    } else if inside(outro) {
        (if player::has_next() { "Next episode" } else { "Skip the ending" }, outro, "Ending")
    } else {
        ("", None, "")
    };
    let g = w();
    if g.get_skip() != label {
        g.set_skip(label.into());
    }
    // how far through the opening or ending, and what's left of it
    if let Some((a, b)) = span {
        let through = ((pos - a) / (b - a)).clamp(0.0, 1.0) as f32;
        if (g.get_skip_progress() - through).abs() > 0.002 {
            g.set_skip_progress(through);
        }
        let note = format!("{part} · {} left", crate::fmt::length((b - pos).max(1.0)));
        if g.get_skip_note() != note.as_str() {
            g.set_skip_note(note.into());
        }
    }
    // seen enough for AniList: your place moves on here too
    if !counted && dur > 0.0 && pos / dur >= COUNTED_AT {
        S.with(|s| s.borrow_mut().counted = true);
        if !crate::local::private() {
            super::seen_enough(&item);
        }
    }
}

fn skip_now() {
    let (intro, outro) = S.with(|s| (s.borrow().intro, s.borrow().outro));
    let pos = f64::from(ui().global::<Player>().get_position());
    if let Some((a, b)) = intro {
        if pos >= a && pos < b {
            player::seek_to(b);
            return;
        }
    }
    if let Some((a, b)) = outro {
        if pos >= a && pos < b {
            if player::has_next() {
                player::next();
            } else {
                player::seek_to(b);
            }
        }
    }
}

/// The episode ended. True when the next one is counting down (the player
/// waits), false to let the player go on as usual.
pub fn ended() -> bool {
    let Some(next) = player::queued_first() else { return false };
    let show = S.with(|s| s.borrow().show);
    if next.at("extra").i("anilist_id") != Some(show) {
        return false;
    }
    let x = next.at("extra");
    let g = w();
    g.set_next_label(format!("Episode {}", x.i("episode").unwrap_or(0)).into());
    g.set_next_title(x.s("episode_title").into());
    g.set_next_still(Image::default());
    images::when(next.s("thumbnail"), Size::Large, |img| w().set_next_still(img));
    g.set_next_in(COUNTDOWN);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
        let g = w();
        let left = g.get_next_in() - 1;
        if left <= 0 {
            stop_countdown();
            player::next();
        } else {
            g.set_next_in(left);
        }
    });
    S.with(|s| s.borrow_mut().timer = Some(t));
    true
}

pub fn stop_countdown() {
    S.with(|s| s.borrow_mut().timer = None);
    w().set_next_in(0);
}

/// Something that isn't an episode plays, or the player closed.
pub fn stopped() {
    stop_countdown();
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.show = 0;
        s.item = Value::Null;
    });
    let g = w();
    g.set_skip("".into());
}

/// Which stream is on: the source's key, with its language.
pub fn stream_key() -> String {
    S.with(|s| s.borrow().item.at("extra").s("stream_key").to_string())
}

/// The same episode in the other language, from where you are.
fn set_audio(audio: &str) {
    let (item, show) = S.with(|s| (s.borrow().item.clone(), s.borrow().show));
    if item.is_null() || w().get_audio() == audio {
        return;
    }
    super::set_audio(show, audio);
    w().set_audio(audio.into());
    let mut again = item.clone();
    let key = shape::key_with_audio(item.at("extra").s("stream_key"), audio);
    again["extra"]["stream_key"] = json!(key);
    let pos = f64::from(ui().global::<Player>().get_position());
    // the next one in line follows the choice
    player::requeue(|it| {
        if it.at("extra").i("anilist_id") == Some(show) {
            let key = shape::key_with_audio(it.at("extra").s("stream_key"), audio);
            it["extra"]["stream_key"] = json!(key);
        }
    });
    player::play(again, Some(super::party::opens_at().unwrap_or((pos - 2.0).max(0.0))));
}

/// The show's episodes, as the notes list them.
pub fn episodes_changed() {
    let (show, episode) = S.with(|s| (s.borrow().show, s.borrow().episode));
    if show == 0 {
        return;
    }
    let g = w();
    let Some(eps) = super::episodes_of(show) else {
        g.set_episodes_loading(true);
        return;
    };
    g.set_episodes_loading(false);
    let media = super::media(show).unwrap_or_else(|| json!({ "id": show }));
    let (_, wst, _) = super::watch_for(&media);
    let rows: Vec<Episode> = eps
        .iter()
        .map(|e| {
            let key = format!("anime:{show}:{}", e.number);
            let (pos, dur) = store::progress(&key).unwrap_or_default();
            let fraction = if dur > 0.0 { pos / dur } else { 0.0 };
            let watched = e.number <= wst.watched || fraction >= shape::COMPLETE;
            let progress = if !watched && fraction > 0.02 { fraction as f32 } else { 0.0 };
            let when = if progress > 0.0 {
                fmt::left(dur - pos)
            } else if e.number == wst.airing_ep && wst.airing_at > 0 {
                format!("Airs {}", super::short_when(wst.airing_at))
            } else {
                String::new()
            };
            let veiled = e.number > wst.next_n.max(episode) && !e.title.is_empty();
            Episode {
                n: e.number as i32,
                title: if veiled { "".into() } else { e.title.clone().into() },
                when: when.into(),
                watched,
                next: e.number == wst.next_n,
                progress,
                aired: !e.key.is_empty() || e.number <= wst.aired,
                playable: !e.key.is_empty(),
                veiled,
                playing: e.number == episode,
                ..Default::default()
            }
        })
        .collect();
    g.set_playing_index(rows.iter().position(|e| e.playing).unwrap_or(0) as i32);
    g.set_watched(rows.iter().filter(|e| e.watched).count() as i32);
    g.set_episodes(ModelRc::from(Rc::new(VecModel::from(rows))));
    // the next one lines up behind this one
    if let Some(item) = S.with(|s| (!s.borrow().item.is_null()).then(|| s.borrow().item.clone())) {
        if !player::has_next() {
            if let Some(next) = super::following(&item) {
                player::line_up(next);
            }
        }
    }
}

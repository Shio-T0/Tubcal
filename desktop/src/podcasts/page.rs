//! A show's page and an episode's: what they're about, a show's episodes and
//! how it plays, an episode's notes, chapters, transcript and marks.

use super::{Choice, apply, art, g, lists, sound, speed_step, speed_text, ss, sync};
use crate::api::api;
use crate::images::{self, Size};
use crate::news::{block_row, blocks};
use crate::{NewsBlock, PodChapter, PodEpisode, PodLine, PodMark, Sound, actions, fmt, nav, pool, toast, ui};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use tubcal_backend::podcasts::{Chapter, Episode, Line, Mark, Show, Wanted};

pub const PANELS: [&str; 5] = ["about", "chapters", "transcript", "marks", "sound"];
/// A show's episodes are listed this many at a time.
const PAGE: usize = 60;
/// A mark is put a little before the moment you pressed it: by then what you
/// wanted to keep has been said.
const BEFORE: f64 = 5.0;

/// What comes with an episode, once it has been asked for.
#[derive(Default)]
struct Extras {
    chapters: Option<Vec<Chapter>>,
    asked_chapters: bool,
    lines: Option<Result<Vec<Line>, String>>,
    asked_lines: bool,
}

#[derive(Default)]
struct Data {
    show: Option<Show>,
    wanted: Wanted,
    total: usize,
    more: bool,
    token: u64,
    open: Option<Episode>,
    open_id: i64,
    marks: Vec<Mark>,
    extras: HashMap<i64, Extras>,
    hits: Vec<usize>,
    hit: usize,
    about: Option<Rc<VecModel<NewsBlock>>>,
}

thread_local! {
    static D: RefCell<Data> = RefCell::new(Data::default());
    static CHAPTERS: Rc<VecModel<PodChapter>> = Rc::new(VecModel::default());
    static LINES: Rc<VecModel<PodLine>> = Rc::new(VecModel::default());
    static MARKS: Rc<VecModel<PodMark>> = lists::watched(|r: &mut PodMark, url, img| lists::fill(&r.picture_url, &mut r.picture, url, img));
    static TYPING: slint::Timer = slint::Timer::default();
}

fn with<T>(f: impl FnOnce(&mut Data) -> T) -> T {
    D.with(|d| f(&mut d.borrow_mut()))
}

fn next_token() -> u64 {
    with(|d| {
        d.token += 1;
        d.token
    })
}

/// Notes as the reader's blocks, with their pictures filled in as they come,
/// and times that can be pressed.
fn written(html: &str, base: &str) -> Rc<VecModel<NewsBlock>> {
    let mut parts = blocks::from_html(html, base);
    for b in &mut parts {
        if let blocks::Block::Text { md, .. } | blocks::Block::Quote { md, .. } = b {
            *md = crate::rich::times(md);
        }
    }
    let model = Rc::new(VecModel::from(parts.iter().map(block_row).collect::<Vec<_>>()));
    images::watch_model(&model, |r: &mut NewsBlock, url, img| lists::fill(&r.picture_url, &mut r.picture, url, img));
    model
}

// ── a show ──────────────────────────────────────────────────────────────────

pub fn show_podcast(id: i64, again: bool) {
    let pods = g();
    let token = next_token();
    let fresh = with(|d| d.show.as_ref().map(|s| s.id) != Some(id));
    if fresh {
        lists::models(|m| m.episodes.set_vec(Vec::new()));
        pods.set_show(Default::default());
        pods.set_show_about(Default::default());
        pods.set_show_line(ss(""));
        pods.set_show_error(ss(""));
        pods.set_episodes_find(ss(""));
        pods.set_episodes_total(0);
        with(|d| {
            d.show = None;
            d.wanted = Wanted::default();
        });
    }
    pods.set_show_busy(fresh);
    pool::interactive(
        move || api().podcast(id),
        move |r| {
            if with(|d| d.token) != token {
                return;
            }
            match r {
                Ok(show) => {
                    let stale = fmt::now() - show.checked_at > 600;
                    with(|d| {
                        if fresh {
                            d.wanted.oldest_first = show.oldest_first;
                        }
                        d.show = Some(show);
                    });
                    show_shown(fresh);
                    load_episodes(token);
                    if stale || again {
                        look_at(id, token);
                    }
                }
                Err(e) => {
                    g().set_show_busy(false);
                    g().set_show_error(ss(e));
                }
            }
        },
    );
}

/// Look at its feed now, since you're here.
fn look_at(id: i64, token: u64) {
    pool::bg(
        move || api().podcast_look(id).and_then(|new| Ok((new, api().podcast(id)?))),
        move |r| {
            let Ok((new, show)) = r else { return };
            let here = with(|d| d.token == token);
            if here {
                with(|d| d.show = Some(show));
                show_shown(false);
            }
            if !new.is_empty() {
                if here {
                    load_episodes(token);
                }
                lists::reload();
                lists::keep_newest();
            }
        },
    );
}

fn show_shown(words: bool) {
    let Some(show) = with(|d| d.show.clone()) else { return };
    let pods = g();
    let mut row = lists::show_row(&show);
    let picture = art(&show.image);
    if let Some(img) = images::cached(&picture) {
        row.picture = img;
    }
    pods.set_show(row);
    let id = show.id as i32;
    images::when(&picture, Size::Large, move |img| {
        let mut r = g().get_show();
        if r.id == id {
            r.picture = img;
            g().set_show(r);
        }
    });
    pods.set_show_followed(show.followed);
    pods.set_show_error(ss(&show.error));
    pods.set_show_site(ss(if show.site.starts_with("http") { show.site.as_str() } else { "" }));
    pods.set_show_feed(ss(&show.feed_url));
    let count = fmt::plural_of(show.episodes as usize, "episode", "episodes");
    pods.set_show_line(ss(if show.latest_at > 0 { format!("{count}, the newest {}", fmt::ago(show.latest_at)) } else { count }));
    if words || with(|d| d.about.is_none()) {
        let about = written(&show.about, &show.site);
        with(|d| d.about = Some(about.clone()));
        pods.set_show_about(ModelRc::from(about));
    }
    pods.set_only_unheard(with(|d| d.wanted.unheard));
    pods.set_oldest_first(with(|d| d.wanted.oldest_first));
    ways_shown();
}

/// How this show plays.
pub fn ways_shown() {
    let Some(show) = with(|d| d.show.clone()) else { return };
    let pods = g();
    let (speed, trim, even) = sound::ways(&show);
    pods.set_show_speed(speed as f32);
    pods.set_show_speed_text(ss(speed_text(speed)));
    pods.set_show_trim(trim);
    pods.set_show_even(even);
    pods.set_show_own(show.speed.is_some() || show.trim_silence.is_some() || show.even_voice.is_some());
    pods.set_skip_start(show.skip_start as i32);
    pods.set_skip_end(show.skip_end as i32);
    pods.set_keep_newest(ss(show.keep_newest.to_string()));
    pods.set_keep_newest_text(ss(match show.keep_newest {
        0 => "None".into(),
        1 => "The newest".into(),
        n => format!("The newest {n}"),
    }));
}

fn load_episodes(token: u64) {
    let Some((id, wanted)) = with(|d| d.show.as_ref().map(|s| (s.id, d.wanted.clone()))) else { return };
    let have = lists::models(|m| m.episodes.row_count()).max(PAGE);
    pool::interactive(
        move || api().podcast_episodes(id, &wanted, 0, have),
        move |r| {
            if with(|d| d.token) != token {
                return;
            }
            g().set_show_busy(false);
            match r {
                Ok((list, total)) => {
                    with(|d| d.total = total);
                    g().set_episodes_total(total as i32);
                    lists::models(|m| sync(&m.episodes, list.iter().map(lists::row).collect()));
                }
                Err(e) => g().set_show_error(ss(e)),
            }
        },
    );
}

fn more_episodes() {
    let have = lists::models(|m| m.episodes.row_count());
    let Some((id, wanted, token)) = with(|d| {
        if d.more || have >= d.total || have == 0 {
            return None;
        }
        let s = d.show.as_ref()?;
        d.more = true;
        Some((s.id, d.wanted.clone(), d.token))
    }) else {
        return;
    };
    pool::interactive(
        move || api().podcast_episodes(id, &wanted, have, PAGE),
        move |r| {
            with(|d| d.more = false);
            if with(|d| d.token) != token {
                return;
            }
            if let Ok((list, _)) = r {
                lists::models(|m| m.episodes.extend(list.iter().map(lists::row)));
            }
        },
    );
}

/// The list again, from its top: what's wanted of it changed.
fn rewanted(f: impl FnOnce(&mut Wanted)) {
    with(|d| f(&mut d.wanted));
    let pods = g();
    pods.set_only_unheard(with(|d| d.wanted.unheard));
    pods.set_oldest_first(with(|d| d.wanted.oldest_first));
    lists::models(|m| {
        while m.episodes.row_count() > PAGE {
            m.episodes.remove(m.episodes.row_count() - 1);
        }
    });
    load_episodes(next_token());
}

/// The player changed how a show plays.
pub fn show_changed(id: i64) {
    if with(|d| d.show.as_ref().map(|s| s.id)) != Some(id) {
        return;
    }
    pool::interactive(
        move || api().podcast(id),
        move |r| {
            if let Ok(show) = r {
                let here = with(|d| d.show.as_ref().map(|s| s.id) == Some(id));
                if here {
                    with(|d| d.show = Some(show));
                    ways_shown();
                }
            }
        },
    );
}

fn choose(choices: Vec<Choice>) {
    let Some(show) = with(|d| {
        d.show.as_mut().map(|s| {
            choices.iter().for_each(|c| apply(s, c));
            s.clone()
        })
    }) else {
        return;
    };
    ways_shown();
    sound::ways_changed(Some(&show));
    let keeps = choices.iter().any(|c| matches!(c, Choice::KeepNewest(_)));
    pool::bg(
        move || choices.iter().try_for_each(|c| api().podcast_choose(show.id, c)),
        move |r| match r {
            Ok(()) if keeps => lists::keep_newest(),
            Ok(()) => {}
            Err(e) => toast::bad(&e),
        },
    );
}

fn follow() {
    let Some((id, on, title)) = with(|d| d.show.as_ref().map(|s| (s.id, !s.followed, s.title.clone()))) else { return };
    set_follow(id, on, title);
}

fn set_follow(id: i64, on: bool, title: String) {
    pool::interactive(
        move || api().podcast_follow(id, on),
        move |r| match r {
            Ok(()) => {
                let here = with(|d| {
                    d.show.as_mut().filter(|s| s.id == id).map(|s| s.followed = on).is_some()
                });
                if here {
                    g().set_show_followed(on);
                }
                lists::reload();
                if on {
                    toast::say(&format!("You follow {title}"));
                } else {
                    let name = title.clone();
                    toast::offer(&format!("You no longer follow {title}"), "Undo", move || set_follow(id, true, name));
                }
            }
            Err(e) => toast::bad(&e),
        },
    );
}

fn all_heard() {
    let Some(id) = with(|d| d.show.as_ref().map(|s| s.id)) else { return };
    pool::interactive(
        move || api().podcast_episodes(id, &Wanted { unheard: true, ..Default::default() }, 0, 100_000),
        move |r| {
            let Ok((list, _)) = r else { return };
            let ids: Vec<i64> = list.iter().map(|e| e.id).collect();
            if ids.is_empty() {
                toast::say("You've heard them all.");
                return;
            }
            let (n, back) = (ids.len(), ids.clone());
            lists::set_heard(ids, true, move || {
                toast::offer(&format!("{} marked as heard", fmt::plural_of(n, "episode", "episodes")), "Undo", move || lists::set_heard(back, false, || {}))
            });
        },
    );
}

fn play_newest() {
    let Some((id, serial)) = with(|d| d.show.as_ref().map(|s| (s.id, d.wanted.oldest_first))) else { return };
    // a story told in order starts at its beginning, else where you are in it
    pool::interactive(
        move || {
            let wanted = Wanted { unheard: true, oldest_first: serial, ..Default::default() };
            let (list, _) = api().podcast_episodes(id, &wanted, 0, 1)?;
            match list.first() {
                Some(e) => Ok(Some(e.id)),
                None => Ok::<_, String>(api().podcast_episodes(id, &Wanted::default(), 0, 1)?.0.first().map(|e| e.id)),
            }
        },
        |r| match r {
            Ok(Some(id)) => sound::play(id, None),
            Ok(None) => toast::say("This show has no episodes yet."),
            Err(e) => toast::bad(&e),
        },
    );
}

// ── an episode ──────────────────────────────────────────────────────────────

pub fn show_episode(id: i64) {
    let pods = g();
    let same = with(|d| d.open_id == id);
    let token = next_token();
    let playing = sound::current() == Some(id);
    if !same {
        with(|d| {
            d.open = None;
            d.open_id = id;
            d.marks.clear();
            d.hits.clear();
        });
        pods.set_open(if playing { ui().global::<Sound>().get_episode() } else { PodEpisode::default() });
        pods.set_notes(Default::default());
        pods.set_date_line(ss(""));
        pods.set_lines_find(ss(""));
        MARKS.with(|m| m.set_vec(Vec::new()));
        CHAPTERS.with(|m| m.set_vec(Vec::new()));
        LINES.with(|m| m.set_vec(Vec::new()));
        pods.set_lines_state(ss(""));
        pods.set_lines_hits(0);
        // one that's playing has its own scenery; another is here to be read about
        if !playing {
            pods.set_panel(ss("about"));
        }
    }
    pods.set_open_busy(!same);
    pods.set_open_error(ss(""));
    if same {
        // the page is new even if the episode isn't: its transcript starts at the top
        follow_line_soon();
    }
    pool::interactive(
        move || {
            let e = api().episode(id)?;
            let notes = if same { None } else { Some(api().episode_notes(id)?) };
            Ok::<_, String>((e, notes, api().podcast_marks(Some(id))?))
        },
        move |r| {
            if with(|d| d.token) != token {
                return;
            }
            let pods = g();
            pods.set_open_busy(false);
            match r {
                Ok((e, notes, marks)) => {
                    pods.set_open(lists::row(&e));
                    let mut about = Vec::new();
                    if e.published_at > 0 {
                        about.push(format!("{} {}", weekday(e.published_at), fmt::long_date(e.published_at)));
                    }
                    if e.duration > 0.0 {
                        about.push(fmt::span(e.duration));
                    }
                    pods.set_date_line(ss(about.join(", ")));
                    if let Some((html, base)) = notes {
                        pods.set_notes(ModelRc::from(written(&html, &base)));
                    }
                    let picture = art(&e.image);
                    let row = id as i32;
                    images::when(&picture, Size::Large, move |img| {
                        let mut r = g().get_open();
                        if r.id == row {
                            r.picture = img;
                            g().set_open(r);
                        }
                    });
                    with(|d| {
                        d.open = Some(e);
                        d.marks = marks;
                    });
                    marks_shown();
                    ask_chapters(id);
                    chapters_shown(id);
                    if pods.get_panel() == "transcript" {
                        ask_lines(id);
                    }
                    lines_shown(id);
                    follow_line_soon();
                }
                Err(e) => pods.set_open_error(ss(e)),
            }
        },
    );
}

fn weekday(t: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(t, 0).single().map(|d| d.format("%A").to_string()).unwrap_or_default()
}

/// Space on an episode's page: play it, or pause it.
pub fn toggle_open() {
    let id = g().get_open().id as i64;
    if id == 0 {
        return;
    }
    if sound::current() == Some(id) { sound::toggle() } else { sound::play(id, None) }
}

pub fn open_panel(k: &str) {
    g().set_panel(ss(k));
    let id = with(|d| d.open_id);
    if k == "transcript" && id > 0 {
        ask_lines(id);
        lines_shown(id);
        follow_line_soon();
    }
}

/// The lines have to be on the page before one can be brought into view.
fn follow_line_soon() {
    slint::Timer::single_shot(Duration::from_millis(80), || {
        if g().get_panel() == "transcript" && g().get_lines_find().is_empty() {
            follow_line();
        }
    });
}

/// Bring the line being said into view.
fn follow_line() {
    let at = ui().global::<Sound>().get_line_index();
    if sound::current() == Some(with(|d| d.open_id)) && at >= 0 {
        goto_line(at);
    }
}

fn goto_line(i: i32) {
    let pods = g();
    pods.set_line_goto(i);
    pods.set_line_goto_tick(pods.get_line_goto_tick().wrapping_add(1));
}

// ── chapters and transcripts ────────────────────────────────────────────────

pub fn now_playing(id: Option<i64>) {
    if let Some(id) = id {
        ask_chapters(id);
    }
}

pub fn chapters_of(id: i64) -> Vec<Chapter> {
    with(|d| d.extras.get(&id).and_then(|x| x.chapters.clone()).unwrap_or_default())
}

/// The chapter and the line of the transcript at `pos`; -1 for none.
pub fn where_in(id: i64, pos: f64) -> (i32, i32) {
    with(|d| {
        let Some(x) = d.extras.get(&id) else { return (-1, -1) };
        let last = |n: usize| n as i32 - 1;
        let chapter = x.chapters.as_ref().map(|c| last(c.partition_point(|c| c.start <= pos + 0.25))).unwrap_or(-1);
        let line = match &x.lines {
            Some(Ok(l)) if l.first().is_some_and(|l| l.start >= 0.0) => last(l.partition_point(|l| l.start <= pos + 0.35)),
            _ => -1,
        };
        (chapter, line)
    })
}

fn ask_chapters(id: i64) {
    if with(|d| std::mem::replace(&mut d.extras.entry(id).or_default().asked_chapters, true)) {
        return;
    }
    pool::bg(
        move || api().episode_chapters(id),
        move |r| {
            with(|d| {
                let x = d.extras.entry(id).or_default();
                match r {
                    Ok(c) => x.chapters = Some(c),
                    // asked again next time
                    Err(_) => x.asked_chapters = false,
                }
            });
            chapters_shown(id);
            sound::words_arrived(id);
        },
    );
}

fn chapters_shown(id: i64) {
    if with(|d| d.open_id) != id {
        return;
    }
    let length = with(|d| d.open.as_ref().map(|e| e.duration).unwrap_or(0.0)).max(ui().global::<Sound>().get_duration() as f64 * (sound::current() == Some(id)) as i32 as f64);
    let rows = chapters_of(id)
        .iter()
        .map(|c| PodChapter {
            start: c.start as f32,
            x: if length > 0.0 { (c.start / length).clamp(0.0, 1.0) as f32 } else { 0.0 },
            at: ss(super::clock(c.start)),
            title: ss(&c.title),
            link: ss(&c.link),
        })
        .collect();
    CHAPTERS.with(|m| sync(m, rows));
}

fn ask_lines(id: i64) {
    let (has, asked) = with(|d| {
        let has = d.open.as_ref().filter(|e| e.id == id).is_none_or(|e| e.transcript);
        let x = d.extras.entry(id).or_default();
        // an answer that failed is asked for again
        let asked = x.asked_lines && !matches!(x.lines, Some(Err(_)));
        if has && !asked {
            x.asked_lines = true;
            x.lines = None;
        }
        (has, asked)
    });
    if !has || asked {
        return;
    }
    pool::bg(
        move || api().episode_transcript(id),
        move |r| {
            with(|d| d.extras.entry(id).or_default().lines = Some(r));
            lines_shown(id);
            sound::words_arrived(id);
            follow_line_soon();
        },
    );
}

fn lines_shown(id: i64) {
    if with(|d| d.open_id) != id {
        return;
    }
    let pods = g();
    let has = with(|d| d.open.as_ref().is_none_or(|e| e.transcript));
    let find = pods.get_lines_find().to_lowercase();
    let words: Vec<&str> = find.split_whitespace().collect();
    let (state, error, rows, timed) = with(|d| match d.extras.get(&id).and_then(|x| x.lines.as_ref()) {
        _ if !has => ("none", String::new(), Vec::new(), false),
        None => ("loading", String::new(), Vec::new(), false),
        Some(Err(e)) => ("error", e.clone(), Vec::new(), false),
        Some(Ok(l)) if l.is_empty() => ("none", String::new(), Vec::new(), false),
        Some(Ok(l)) => {
            let timed = l[0].start >= 0.0;
            let rows = l
                .iter()
                .map(|l| {
                    let text = l.text.to_lowercase();
                    PodLine {
                        start: l.start as f32,
                        at: ss(if timed { super::clock(l.start) } else { String::new() }),
                        who: ss(&l.who),
                        text: ss(&l.text),
                        hit: !words.is_empty() && words.iter().all(|w| text.contains(w)),
                    }
                })
                .collect::<Vec<_>>();
            ("", String::new(), rows, timed)
        }
    });
    let hits: Vec<usize> = rows.iter().enumerate().filter(|(_, l)| l.hit).map(|(i, _)| i).collect();
    pods.set_lines_hits(hits.len() as i32);
    with(|d| {
        d.hits = hits;
        d.hit = 0;
    });
    pods.set_lines_timed(timed);
    pods.set_lines_error(ss(error));
    LINES.with(|m| sync(m, rows));
    pods.set_lines_state(ss(state));
}

fn next_hit(by: i32) {
    let at = with(|d| {
        let n = d.hits.len() as i32;
        if n == 0 {
            return None;
        }
        d.hit = (d.hit as i32 + by).rem_euclid(n) as usize;
        Some(d.hits[d.hit])
    });
    if let Some(i) = at {
        goto_line(i as i32);
    }
}

fn find_line() {
    let id = with(|d| d.open_id);
    lines_shown(id);
    if let Some(i) = with(|d| d.hits.first().copied()) {
        goto_line(i as i32);
    }
}

// ── marks ───────────────────────────────────────────────────────────────────

pub fn mark(id: i64) -> Option<Mark> {
    with(|d| d.marks.iter().find(|m| m.id == id).cloned())
}

pub fn load_marks(episode: i64) {
    if with(|d| d.open_id) != episode {
        return;
    }
    pool::interactive(
        move || api().podcast_marks(Some(episode)),
        move |r| {
            if with(|d| d.open_id) == episode
                && let Ok(marks) = r
            {
                with(|d| d.marks = marks);
                marks_shown();
            }
        },
    );
}

pub fn marks_shown() {
    let (mut marks, length) = with(|d| (d.marks.clone(), d.open.as_ref().map(|e| e.duration).unwrap_or(0.0)));
    marks.sort_by(|a, b| a.at.total_cmp(&b.at));
    MARKS.with(|m| sync(m, marks.iter().map(|x| lists::mark_row(x, false, length)).collect()));
}

/// What's being said at `at`, if the transcript is here.
fn said(lines: &[Line], at: f64) -> String {
    if lines.first().is_none_or(|l| l.start < 0.0) {
        return String::new();
    }
    let i = lines.partition_point(|l| l.start <= at + 0.5);
    lines.get(i.saturating_sub(1)).map(|l| l.text.clone()).unwrap_or_default()
}

/// Mark this moment of what's playing.
pub fn mark_here() {
    let Some(id) = sound::current() else { return };
    let at = (sound::position() - BEFORE).max(0.0);
    let transcript = ui().global::<Sound>().get_episode().transcript;
    let known = with(|d| match d.extras.get(&id).and_then(|x| x.lines.as_ref()) {
        Some(Ok(l)) => Some(said(l, at)),
        _ => None,
    });
    let text = known.clone().unwrap_or_default();
    pool::interactive(
        move || api().podcast_mark(id, at, &text),
        move |r| match r {
            Ok(mark) => {
                lists::marked(id);
                lists::marks_changed(id);
                toast::offer(&format!("Marked at {}", super::clock(at)), "Write a note", move || {
                    if g().get_open().id as i64 != id || ui().global::<crate::Nav>().get_page() != "listening" {
                        nav::go(&format!("listening:{id}"));
                    }
                    open_panel("marks");
                    lists::edit_mark(mark);
                });
                if transcript && known.is_none() {
                    // its words come after, once the transcript is here
                    pool::bg(
                        move || {
                            let lines = api().episode_transcript(id)?;
                            api().podcast_mark_said(mark, &said(&lines, at))
                        },
                        move |_| lists::marks_changed(id),
                    );
                }
            }
            Err(e) => toast::bad(&e),
        },
    );
}

// ── links in the notes ──────────────────────────────────────────────────────

fn link(to: &str) {
    if let Some(t) = to.strip_prefix("t:").and_then(|t| t.parse::<f64>().ok()) {
        let id = with(|d| d.open_id);
        if ui().global::<crate::Nav>().get_page() == "listening" && id > 0 {
            sound::play(id, Some(t));
        }
        return;
    }
    if let Some(v) = blocks::youtube_id(to) {
        crate::player::open_video(&v, None);
        return;
    }
    actions::open_web(to);
}

fn web_page() {
    let Some((link, show)) = with(|d| d.open.as_ref().map(|e| (e.link.clone(), e.podcast_id))) else { return };
    if link.starts_with("http") {
        actions::open_web(&link);
        return;
    }
    pool::interactive(
        move || api().podcast(show),
        |r| match r {
            Ok(s) if s.site.starts_with("http") => actions::open_web(&s.site),
            _ => toast::say("This episode has no page on the web."),
        },
    );
}

pub fn init() {
    let pods = g();
    pods.set_chapters(ModelRc::from(CHAPTERS.with(Rc::clone)));
    pods.set_lines(ModelRc::from(LINES.with(Rc::clone)));
    pods.set_open_marks(ModelRc::from(MARKS.with(Rc::clone)));
    pods.set_panel(ss(""));
    pods.on_follow(follow);
    pods.on_set_only_unheard(|on| rewanted(|w| w.unheard = on));
    pods.on_set_oldest_first(|on| {
        rewanted(|w| w.oldest_first = on);
        choose(vec![Choice::OldestFirst(on)]);
    });
    pods.on_find_episodes(|t| {
        let t = t.to_string();
        TYPING.with(|x| {
            x.start(slint::TimerMode::SingleShot, Duration::from_millis(180), move || {
                let t = t.clone();
                rewanted(|w| w.words = t);
            })
        });
    });
    pods.on_more_episodes(more_episodes);
    pods.on_set_show_speed(|v| choose(vec![Choice::Speed(Some(speed_step(v as f64)))]));
    pods.on_set_show_trim(|on| choose(vec![Choice::TrimSilence(Some(on))]));
    pods.on_set_show_even(|on| choose(vec![Choice::EvenVoice(Some(on))]));
    pods.on_set_skip_start(|s| choose(vec![Choice::SkipStart(s.clamp(0, 600) as f64)]));
    pods.on_set_skip_end(|s| choose(vec![Choice::SkipEnd(s.clamp(0, 600) as f64)]));
    pods.on_set_keep_newest(|k| choose(vec![Choice::KeepNewest(k.parse().unwrap_or(0))]));
    pods.on_as_usual(|| choose(vec![Choice::Speed(None), Choice::TrimSilence(None), Choice::EvenVoice(None)]));
    pods.on_all_heard(all_heard);
    pods.on_copy_feed(|| {
        actions::copy(&g().get_show_feed());
        toast::say("The feed's address is copied");
    });
    pods.on_play_newest(play_newest);
    pods.on_open_panel(|k| open_panel(&k));
    pods.on_find_line(|t| {
        g().set_lines_find(t);
        TYPING.with(|x| x.start(slint::TimerMode::SingleShot, Duration::from_millis(180), find_line));
    });
    pods.on_next_hit(next_hit);
    pods.on_web_page(web_page);
    pods.on_link(|l| link(&l));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_takes_the_words_said_there() {
        let line = |start: f64, text: &str| Line { start, text: text.into(), ..Default::default() };
        let l = [line(0.0, "Hello."), line(10.0, "The tide goes out."), line(20.0, "And in.")];
        assert_eq!(said(&l, 12.0), "The tide goes out.");
        assert_eq!(said(&l, 9.7), "The tide goes out.");
        assert_eq!(said(&l, 0.0), "Hello.");
        assert_eq!(said(&l, 500.0), "And in.");
        assert_eq!(said(&[line(-1.0, "No times.")], 5.0), "");
        assert_eq!(said(&[], 5.0), "");
    }
}

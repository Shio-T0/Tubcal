//! Where you write: the words, who they name, what they answer, and the files
//! that go with them.

use super::*;
use crate::matrix::find::Person;
use crate::matrix::media::{self, Parcel};
use crate::matrix::send::{self, Draft};
use crate::matrix::verify;
use crate::{ChatFace, ChatParcel, Pen};
use matrix_sdk_ui::timeline::TimelineEventItemId;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
enum About {
    #[default]
    Nothing,
    Reply(String),
    Edit {
        item: TimelineEventItemId,
        /// What was in the field before.
        before: String,
    },
}

#[derive(Default)]
struct Writing {
    about: About,
    /// The names put in from the list, and whose they are.
    names: Vec<(String, String)>,
    people: Vec<Person>,
    /// Where the "@" of the name being written is.
    at: Option<usize>,
    parcels: Vec<Parcel>,
    told: Option<Instant>,
    recording: bool,
}

thread_local! {
    static W: RefCell<Writing> = RefCell::default();
    /// What you began to write elsewhere, by conversation.
    static KEPT: RefCell<HashMap<String, String>> = RefCell::default();
    static NAMES: Rc<VecModel<ChatFace>> = Rc::new(VecModel::default());
    static TIMER: slint::Timer = slint::Timer::default();
    static HOLD: Cell<bool> = const { Cell::new(false) };
}

/// The most that's read into memory for one message.
const MOST: u64 = 200 * 1024 * 1024;

fn p() -> Pen<'static> {
    ui().global::<Pen>()
}

pub fn focus() {
    let g = p();
    g.set_waits(true);
    g.set_focus_tick(g.get_focus_tick() + 1);
}

/// The next conversation opens without the cursor going to its field.
pub fn hold_focus() {
    HOLD.with(|h| h.set(true));
}

pub fn kept(key: &str) -> Option<String> {
    KEPT.with(|k| k.borrow().get(key).cloned())
}

pub fn forget() {
    KEPT.with(|k| k.borrow_mut().clear());
    clear();
}

fn clear() {
    W.with(|w| *w.borrow_mut() = Writing::default());
    let g = p();
    g.set_text("".into());
    g.set_about("".into());
    g.set_packing(false);
    g.set_emoji_for("".into());
    NAMES.with(|n| n.set_vec(vec![]));
    parcels();
    able();
}

/// A conversation opens: what you'd begun to write there comes back.
pub fn opened(key: &str) {
    clear();
    if let Some(d) = kept(key) {
        put(&d);
    }
    if !HOLD.with(|h| h.replace(false)) {
        // once the page has the field
        slint::Timer::single_shot(Duration::from_millis(30), focus);
    } else {
        p().set_waits(false);
        tubcal_core::take_keys();
    }
    let Some((account, room)) = list::split(key) else { return };
    let want = key.to_string();
    if kept(key).is_none() {
        engine::ask(send::draft(account.clone(), room.clone()), {
            let want = want.clone();
            move |d| {
                if let Some((text, _)) = d.filter(|_| open_key().as_deref() == Some(want.as_str()) && p().get_text().is_empty()) {
                    put(&text);
                }
            }
        });
    }
    people_again(want, account, room);
}

/// Who can be named here.
fn people_again(want: String, account: String, room: String) {
    engine::ask(crate::matrix::find::members(account, room), move |r| {
        if open_key().as_deref() == Some(want.as_str())
            && let Ok(l) = r
        {
            about::people_came(&l);
            W.with(|w| w.borrow_mut().people = l);
        }
    });
}

pub fn closed() {
    if W.with(|w| w.borrow().recording) {
        stop_recording(false);
    }
    clear();
}

fn put(text: &str) {
    let g = p();
    g.set_text(ss(text));
    g.set_cursor_to(text.len() as i32);
    able();
}

/// Leaves words in a conversation's field, to finish and send there.
pub fn put_by(key: &str, text: &str) {
    KEPT.with(|k| k.borrow_mut().insert(key.to_string(), text.to_string()));
    if open_key().as_deref() == Some(key) {
        put(text);
        focus();
    }
}

/// Keeps what's in the field for when you come back.
pub fn keep(key: &str, account: String, room: String) {
    let text = W.with(|w| match &w.borrow().about {
        About::Edit { before, .. } => before.clone(),
        _ => p().get_text().to_string(),
    });
    let was = KEPT.with(|k| {
        let mut k = k.borrow_mut();
        if text.trim().is_empty() { k.remove(key).is_some() } else { k.insert(key.to_string(), text.clone()).as_ref() != Some(&text) }
    });
    if was && !local::private() {
        engine::go(async move {
            let _ = send::keep_draft(account, room, text, None).await;
        });
    }
}

fn able() {
    let g = p();
    let has = W.with(|w| !w.borrow().parcels.is_empty());
    g.set_can_send(has || !g.get_text().trim().is_empty());
}

// ── names ────────────────────────────────────────────────────────────────────

/// The name that's being written at the cursor: where its "@" is, and what
/// comes after it.
fn naming(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before = text.get(..cursor)?;
    let at = before.rfind('@')?;
    let name = &before[at + 1..];
    let fresh = before[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '“' | '「'));
    let may = name.chars().count() <= 30 && !name.contains('\n') && name.matches(' ').count() <= 1 && !name.starts_with(' ');
    (fresh && may).then(|| (at, name.to_lowercase()))
}

fn fits(p: &Person, want: &str) -> Option<u8> {
    let n = p.name.to_lowercase();
    let id = p.id.trim_start_matches('@').to_lowercase();
    if n.starts_with(want) {
        Some(0)
    } else if n.split_whitespace().any(|w| w.starts_with(want)) {
        Some(1)
    } else if id.starts_with(want) {
        Some(2)
    } else {
        None
    }
}

fn suggest(text: &str, cursor: usize) {
    let g = p();
    let rows = W.with(|w| {
        let mut w = w.borrow_mut();
        let Some((at, want)) = naming(text, cursor) else {
            w.at = None;
            return vec![];
        };
        let mut l: Vec<(u8, &Person)> = w.people.iter().filter(|p| !p.me && p.role != "Invited").filter_map(|p| fits(p, &want).map(|f| (f, p))).collect();
        l.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name.cmp(&b.1.name)));
        let account = talk::place().map(|p| p.0).unwrap_or_default();
        let rows: Vec<ChatFace> = l.into_iter().take(6).map(|(_, p)| about::face_of(&account, p)).collect();
        w.at = (!rows.is_empty()).then_some(at);
        rows
    });
    g.set_name_at(0);
    NAMES.with(|n| sync(n, rows, |a, b| a.id == b.id));
}

fn pick_name(i: usize) {
    let g = p();
    let Some(f) = NAMES.with(|n| n.row_data(i)) else { return };
    let text = g.get_text().to_string();
    let Some(at) = W.with(|w| w.borrow_mut().at.take()) else { return };
    // the name ends where the cursor is; what follows stays
    let end = text[at..].char_indices().find(|(i, c)| *i > 0 && (c.is_whitespace() || *c == ',')).map_or(text.len(), |(i, _)| at + i);
    let shown = format!("@{}", f.name);
    let mut out = format!("{}{shown}", &text[..at]);
    let rest = &text[end..];
    if !rest.starts_with(' ') {
        out.push(' ');
    }
    let cursor = out.len();
    out.push_str(rest);
    W.with(|w| {
        let mut w = w.borrow_mut();
        w.names.retain(|n| n.0 != shown);
        w.names.push((shown, f.id.to_string()));
    });
    NAMES.with(|n| n.set_vec(vec![]));
    g.set_text(ss(out));
    g.set_cursor_to(cursor as i32);
    g.set_cursor_tick(g.get_cursor_tick() + 1);
    able();
}

// ── sending ──────────────────────────────────────────────────────────────────

fn draft() -> Draft {
    let text = p().get_text().to_string();
    let names = W.with(|w| w.borrow().names.iter().filter(|(n, _)| text.contains(n.as_str())).cloned().collect());
    Draft { text, names }
}

fn send_it() {
    let g = p();
    let Some(id) = talk::id() else { return };
    if !g.get_can_send() || g.get_packing() {
        return;
    }
    if !ui().global::<Talk>().get_closed().is_empty() {
        return;
    }
    if talk::held() {
        toast::bad(verify::HELD);
        return;
    }
    let d = draft();
    let (about, parcels) = W.with(|w| {
        let mut w = w.borrow_mut();
        (std::mem::take(&mut w.about), std::mem::take(&mut w.parcels))
    });
    let failed = {
        let d = d.text.clone();
        move |r: Result<(), String>| {
            if let Err(e) = r {
                toast::bad(&e);
                // nothing you wrote is lost
                if p().get_text().is_empty() {
                    put(&d);
                }
            }
        }
    };
    match about {
        About::Edit { item, before } => {
            clear();
            put(&before);
            if !d.text.trim().is_empty() {
                engine::ask(send::edit(id, item, d), failed);
            }
        }
        about => {
            let reply = match about {
                About::Reply(event) => Some(event),
                _ => None,
            };
            clear();
            talk::to_bottom();
            engine::ask(
                async move {
                    if parcels.is_empty() {
                        return send::text(id, d, reply).await;
                    }
                    // the words go with the first; the rest follow it
                    let (mut d, mut reply) = (Some(d), reply);
                    for x in parcels {
                        send::file(id, x, d.take().unwrap_or_default(), reply.take()).await?;
                    }
                    Ok(())
                },
                failed,
            );
        }
    }
    if let Some(k) = open_key() {
        KEPT.with(|x| x.borrow_mut().remove(&k));
        if let Some((a, r)) = list::split(&k) {
            engine::go(async move {
                let _ = send::keep_draft(a, r, String::new(), None).await;
            });
        }
    }
    W.with(|w| w.borrow_mut().told = None);
    let place = talk::place();
    if let (Some(k), Some((a, r))) = (open_key(), place) {
        people_again(k, a, r);
    }
    focus();
}

pub fn reply(event: String, who: String, words: String) {
    let g = p();
    if matches!(W.with(|w| w.borrow().about.clone()), About::Edit { .. }) {
        leave();
    }
    g.set_about("reply".into());
    g.set_about_who(ss(who));
    g.set_about_words(ss(words));
    W.with(|w| w.borrow_mut().about = About::Reply(event));
    focus();
}

pub fn edit(item: TimelineEventItemId, text: String, short: String) {
    let g = p();
    let before = match W.with(|w| w.borrow().about.clone()) {
        About::Edit { before, .. } => before,
        _ => g.get_text().to_string(),
    };
    W.with(|w| w.borrow_mut().about = About::Edit { item, before });
    g.set_about("edit".into());
    g.set_about_words(ss(short));
    put(&text);
    g.set_cursor_tick(g.get_cursor_tick() + 1);
}

/// Esc: out of the names, then of the reply or the change, then of the field.
fn leave() {
    let g = p();
    if NAMES.with(|n| n.row_count() > 0) {
        NAMES.with(|n| n.set_vec(vec![]));
        W.with(|w| w.borrow_mut().at = None);
        return;
    }
    match W.with(|w| std::mem::take(&mut w.borrow_mut().about)) {
        About::Edit { before, .. } => {
            g.set_about("".into());
            put(&before);
            focus();
        }
        About::Reply(_) => {
            g.set_about("".into());
            focus();
        }
        About::Nothing => tubcal_core::take_keys(),
    }
}

/// You're writing: said at most every few seconds, and only if you allow it.
fn typing(text: &str) {
    let Some(id) = talk::id() else { return };
    let empty = text.trim().is_empty();
    let say = W.with(|w| {
        let mut w = w.borrow_mut();
        if empty {
            w.told.take().is_some()
        } else if w.told.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            w.told = Some(Instant::now());
            true
        } else {
            false
        }
    });
    if say {
        engine::go(send::writing(id, !empty));
    }
}

// ── files ────────────────────────────────────────────────────────────────────

fn parcels() {
    let rows = W.with(|w| {
        w.borrow()
            .parcels
            .iter()
            .map(|x| {
                let picture = if x.is_picture() {
                    let b = x.small.as_ref().map(|s| s.0.as_slice()).unwrap_or(&x.bytes);
                    look::decode(b, 220).unwrap_or_default()
                } else {
                    Image::default()
                };
                let size = send::size_words(x.bytes.len() as u64);
                ChatParcel {
                    name: ss(&x.name),
                    note: ss(if x.stripped { format!("{size} · details removed") } else { size }),
                    picture,
                    w: 0.0,
                    warn: if x.telling { "May say where or when it was made".into() } else { "".into() },
                }
            })
            .collect::<Vec<_>>()
    });
    p().set_parcels(model_rc(rows));
}

fn add(files: Vec<(Vec<u8>, String)>) {
    if files.is_empty() {
        return;
    }
    let want = open_key();
    let keep = !prefs::prefs().strip;
    p().set_packing(true);
    pool::interactive(
        move || files.into_iter().map(|(b, n)| media::prepare(b, &n, keep)).collect::<Vec<_>>(),
        move |l| {
            p().set_packing(false);
            if open_key() != want {
                return;
            }
            W.with(|w| w.borrow_mut().parcels.extend(l));
            parcels();
            able();
            focus();
        },
    );
}

pub fn attach_paths(paths: Vec<std::path::PathBuf>) {
    pool::interactive(
        move || {
            let mut out = vec![];
            let mut wrong = None;
            for f in paths {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                match std::fs::metadata(&f) {
                    Ok(m) if m.len() > MOST => wrong = Some(format!("{name} is over {}: too big to send from here.", send::size_words(MOST))),
                    Ok(m) if !m.is_file() => wrong = Some(format!("{name} isn't a file.")),
                    _ => match std::fs::read(&f) {
                        Ok(b) => out.push((b, name)),
                        Err(e) => wrong = Some(format!("Couldn't read {name} ({e}).")),
                    },
                }
            }
            (out, wrong)
        },
        |(files, wrong)| {
            if let Some(w) = wrong {
                toast::bad(&w);
            }
            add(files);
        },
    );
}

fn attach() {
    std::thread::spawn(|| {
        let Some(l) = rfd::FileDialog::new().set_title("Files to send").pick_files() else { return };
        let _ = slint::invoke_from_event_loop(move || attach_paths(l));
    });
}

/// A picture on the clipboard goes in as one. Words paste as they always do.
fn paste() -> bool {
    let Some((w, h, px)) = tubcal_core::actions::clipboard_picture() else { return false };
    let want = open_key();
    p().set_packing(true);
    pool::interactive(
        move || {
            let img = image::RgbaImage::from_raw(w, h, px)?;
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).ok()?;
            Some(out.into_inner())
        },
        move |b| {
            p().set_packing(false);
            if let Some(b) = b.filter(|_| open_key() == want) {
                add(vec![(b, "picture.png".into())]);
            }
        },
    );
    true
}

// ── voice ────────────────────────────────────────────────────────────────────

fn start_recording() {
    if talk::id().is_none() || W.with(|w| w.borrow().recording) {
        return;
    }
    if talk::held() {
        toast::bad(verify::HELD);
        return;
    }
    voice::pause(true);
    talk::voice_tick();
    if let Err(e) = voice::record() {
        toast::bad(&e);
        return;
    }
    tubcal_core::shell::sounds("chat");
    W.with(|w| w.borrow_mut().recording = true);
    let g = p();
    g.set_record_time("0:00".into());
    g.set_record_wave(ModelRc::default());
    g.set_recording(true);
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_millis(100), || {
            let Some((secs, wave)) = voice::so_far() else { return };
            let g = p();
            g.set_record_time(ss(fmt::length(secs)));
            // the newest stay in sight
            let from = wave.len().saturating_sub(160);
            g.set_record_wave(model_rc(wave[from..].to_vec()));
            if secs >= voice::MOST - 0.2 {
                // the microphone is off; whether it goes out is still yours to say
                TIMER.with(|t| t.stop());
                toast::say(&format!("A voice message can be {} long. Send this one, or throw it away.", fmt::plural_of((voice::MOST / 60.0) as usize, "minute", "minutes")));
            }
        })
    });
}

fn stop_recording(send_it: bool) {
    TIMER.with(|t| t.stop());
    let was = W.with(|w| std::mem::replace(&mut w.borrow_mut().recording, false));
    p().set_recording(false);
    if !was {
        return;
    }
    if !send_it {
        voice::scrap();
        focus();
        return;
    }
    let Some(id) = talk::id() else { return voice::scrap() };
    let reply = W.with(|w| {
        let mut w = w.borrow_mut();
        match std::mem::take(&mut w.about) {
            About::Reply(event) => Some(event),
            x => {
                w.about = x;
                None
            }
        }
    });
    if reply.is_some() {
        p().set_about("".into());
    }
    talk::to_bottom();
    pool::interactive(voice::finish, move |r| match r {
        Ok((ogg, secs, wave)) if secs >= 0.6 => {
            engine::ask(send::voice(id, ogg, secs, wave, reply), |r| {
                if let Err(e) = r {
                    toast::bad(&e);
                }
            });
        }
        Ok(_) => toast::say("That was too short to send."),
        Err(e) => toast::bad(&e),
    });
    focus();
}

// ── the page's presses ───────────────────────────────────────────────────────

fn emoji_picked(sign: &str) {
    let g = p();
    let to = g.get_emoji_for().to_string();
    g.set_emoji_for("".into());
    if to == "text" {
        let mut t = g.get_text().to_string();
        let at = CURSOR.with(|c| c.get()).min(t.len());
        let at = (0..=at).rev().find(|i| t.is_char_boundary(*i)).unwrap_or(0);
        t.insert_str(at, sign);
        g.set_text(ss(&t));
        g.set_cursor_to((at + sign.len()) as i32);
        g.set_cursor_tick(g.get_cursor_tick() + 1);
        able();
    } else if !to.is_empty() {
        talk::react(&to, sign);
        focus();
    }
}

thread_local! {
    static CURSOR: Cell<usize> = const { Cell::new(0) };
}

pub fn init() {
    let g = p();
    NAMES.with(|n| {
        images::watch_model(n, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g.set_names(n.clone().into());
    });
    g.on_typed(|t, c| {
        let c = usize::try_from(c).unwrap_or(0);
        CURSOR.with(|x| x.set(c));
        able();
        suggest(&t, c);
        typing(&t);
    });
    g.on_send(send_it);
    g.on_leave(leave);
    g.on_up(|| {
        if let Some(k) = talk::last_mine() {
            talk::edit(&k);
        }
    });
    g.on_name_step(|by| {
        let g = p();
        let n = NAMES.with(|n| n.row_count()) as i32;
        if n > 0 {
            g.set_name_at((g.get_name_at() + by).rem_euclid(n));
        }
    });
    g.on_name_pick(|i| pick_name(usize::try_from(i).unwrap_or(0)));
    g.on_attach(attach);
    g.on_drop_parcel(|i| {
        W.with(|w| {
            let mut w = w.borrow_mut();
            let i = usize::try_from(i).unwrap_or(usize::MAX);
            if i < w.parcels.len() {
                w.parcels.remove(i);
            }
        });
        parcels();
        able();
    });
    g.on_record(start_recording);
    g.on_record_stop(stop_recording);
    g.on_foot(|h| tubcal_core::ui().global::<tubcal_core::AppState>().set_foot(h));
    g.on_paste(paste);
    g.on_open_emoji(|to| {
        let g = p();
        let same = g.get_emoji_for() == to;
        g.set_emoji_find("".into());
        emoji::group("recent");
        g.set_emoji_for(if same { "".into() } else { to });
    });
    g.on_pick_group(|k| {
        p().set_emoji_find("".into());
        emoji::group(&k);
    });
    g.on_find_emoji(|t| emoji::find(&t));
    g.on_pick_emoji(|s| {
        emoji::used(&s);
        emoji_picked(&s);
    });
    emoji::init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_being_written() {
        assert_eq!(naming("hi @an", 6), Some((3, "an".into())));
        assert_eq!(naming("@", 1), Some((0, "".into())));
        assert_eq!(naming("@Anna B", 7), Some((0, "anna b".into())));
        assert_eq!(naming("a@b.org", 7), None);
        assert_eq!(naming("@anna is here now", 17), None);
        assert_eq!(naming("@an\nna", 6), None);
        // the cursor, not the end
        assert_eq!(naming("hi @an and more", 5), Some((3, "a".into())));
    }

    #[test]
    fn who_a_name_could_be() {
        let p = Person { id: "@ab12:x.org".into(), name: "Anna Bell".into(), ..Default::default() };
        assert_eq!([fits(&p, "ann"), fits(&p, "bell"), fits(&p, "ab1"), fits(&p, "zoe")], [Some(0), Some(1), Some(2), None]);
    }
}

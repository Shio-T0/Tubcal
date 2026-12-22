//! Settings in SQLite are applied optimistically and restored on failure.
//! Appearance, privacy and update preferences live in desktop.json.
//! The player manages volume and playback speed.

use crate::api::{Get, api};
use crate::{Choice, Nav, Prefs, Theme, ThemeChoice, actions, local, pool, store, toast, ui};
use serde_json::{Value, json};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const SECTIONS: [&str; 12] =
    ["appearance", "playback", "subtitles", "videos", "anime", "news", "films", "read", "podcasts", "mail", "keys", "about"];

/// The languages a subtitle track can be asked for (the web's SUBTITLE_LANGS).
const LANGS: [(&str, &str); 13] = [
    ("", "Whatever the source picks"),
    ("en", "English"),
    ("es", "Spanish"),
    ("pt", "Portuguese"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("ar", "Arabic"),
    ("ru", "Russian"),
    ("id", "Indonesian"),
    ("ja", "Japanese"),
    ("th", "Thai"),
    ("vi", "Vietnamese"),
];

/// The six subtitle colours the pickers offer.
const COLOURS: [&str; 6] = ["#ffffff", "#fbf1d8", "#ffe45c", "#8ee6ff", "#b7f5a2", "#ffb8d9"];

const ANILIST_DEVELOPER: &str = "https://anilist.co/settings/developer";
const LINK_POLLS: u32 = 150; // two seconds apart: five minutes

thread_local! {
    static SUB_TIMER: slint::Timer = slint::Timer::default();
    static POLL: slint::Timer = slint::Timer::default();
    static POLLS: Cell<u32> = const { Cell::new(0) };
    /// "Another client" was pressed: show the three steps even though the backend
    /// has a client.
    static NEW_CLIENT: Cell<bool> = const { Cell::new(false) };
    static DATA_FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

fn p() -> Prefs<'static> {
    ui().global::<Prefs>()
}

// ── starting ────────────────────────────────────────────────────────────────

/// The computer's monospace font, by name: Slint takes "monospace" as a
/// family called that, finds none and draws the sans, so fontconfig is asked.
fn mono_family() -> String {
    if cfg!(windows) {
        return "Consolas".into();
    }
    if cfg!(target_os = "macos") {
        return "Menlo".into();
    }
    std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", "monospace"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| "DejaVu Sans Mono".into())
}

pub fn init() {
    let pr = p();
    pr.set_version(env!("CARGO_PKG_VERSION").into());
    pr.set_can_update(crate::update::installed());
    // the backend's live alerts go out through notify-send
    pr.set_alerts_here(cfg!(target_os = "linux"));
    pr.set_mono_font(mono_family().into());
    pr.set_redirect(tubcal_backend::redirect_uri().into());
    pr.set_server("Built into Tubcal".into());
    pr.set_state_dir(shown_path(&local::state_dir()).into());
    pr.set_cache_dir(shown_path(&crate::images::disk_dir()).into());
    pr.set_sub_langs(ModelRc::new(VecModel::from(
        LANGS.iter().map(|(k, l)| Choice { key: (*k).into(), label: (*l).into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    pr.set_quality(local::get("max_height").as_i64().unwrap_or(1080) as i32);
    pr.set_anime_quality(match crate::player::ladder::Want::from_setting(&local::get("anime_quality")) {
        crate::player::ladder::Want::Max(h) => format!("{h}").into(),
        crate::player::ladder::Want::Auto => "auto".into(),
    });
    pr.set_private_forced(std::env::var("TUBCAL_PRIVATE").is_ok_and(|v| v == "1"));
    pr.set_private(local::private());
    pr.set_updates(updates_on());
    if let Some(s) = local::get("settings_section").as_str().filter(|s| SECTIONS.contains(s)) {
        pr.set_section(s.into());
    }
    show_sub(&Value::Null);

    pr.on_open(|s| open(&s));

    pr.on_set_theme(|t| set_theme(&t));
    pr.on_set_still(|on| {
        ui().global::<Theme>().set_still(on);
        p().set_still(on);
        put(json!({ "fast_mode": on }));
    });

    pr.on_set_quality(|h| {
        local::set("max_height", json!(h));
        p().set_quality(h);
    });
    pr.on_set_private(|on| {
        local::set("private", json!(on));
        api().set_private(local::private());
        p().set_private(local::private());
        if on && (api().youtube_connected() || crate::player::using_alternative()) {
            crate::player::close_youtube();
        }
        toast::say(if on { "Private: nothing you play is recorded" } else { "What you play is recorded again" });
    });

    pr.on_set_sub(|k, v| set_sub(&k, &v));
    pr.on_reset_sub(|| {
        let st = subtitle_style(&Value::Null);
        changed_sub(st);
        toast::say("Subtitles are back to the defaults");
    });

    pr.on_sign_in_youtube(|| youtube_account(true));
    pr.on_sign_out_youtube(|| youtube_account(false));
    pr.on_set_video_fallback(|enabled, address| {
        let address = address.trim();
        if let Err(error) = api().set_youtube_fallback(enabled, address) {
            toast::say(&error);
            return;
        }
        local::set("video_fallback", json!({"enabled":enabled, "invidious":address}));
        p().set_video_fallback(enabled);
        p().set_invidious_instance(address.into());
        if crate::player::using_alternative() {
            crate::player::close_youtube();
        }
        toast::say(if enabled { "Backup playback settings saved" } else { "Backup playback off" });
    });
    pr.on_set_alerts(|on| {
        p().set_alerts(on);
        put(json!({ "notify_live": on }));
    });
    pr.on_set_quiet(|on, from, to| {
        let (from, to) = (from.rem_euclid(24), to.rem_euclid(24));
        // the backend wants two different hours
        if on && from == to {
            return;
        }
        let pr = p();
        pr.set_quiet(on);
        pr.set_quiet_from(from);
        pr.set_quiet_to(to);
        put(json!({ "quiet_hours": if on { json!([from, to]) } else { Value::Null } }));
    });

    pr.on_set_audio(|a| {
        let a = if a == "dub" { "dub" } else { "sub" };
        p().set_audio(a.into());
        put(json!({ "anime_sub_pref": a }));
    });
    pr.on_set_anime_quality(|k| {
        crate::player::set_episode_quality(crate::player::ladder::Want::from_setting(&json!(k.as_str())));
    });
    pr.on_set_auto_skip(|on| {
        p().set_auto_skip(on);
        put(json!({ "anime_auto_skip": on }));
    });

    pr.on_link_anilist(link_anilist);
    pr.on_cancel_link(|| {
        api().cancel_login();
        stop_polling();
        p().set_anilist("ready".into());
    });
    pr.on_unlink_anilist(unlink_anilist);
    pr.on_new_client(|| {
        NEW_CLIENT.with(|n| n.set(true));
        let pr = p();
        pr.set_anilist_error("".into());
        pr.set_anilist("setup".into());
    });
    pr.on_open_developer(|| actions::open_web(ANILIST_DEVELOPER));
    pr.on_copy_redirect(|| {
        actions::copy(&p().get_redirect());
        toast::say("Copied the redirect URL");
    });

    pr.on_set_updates(|on| {
        local::set("updates", json!(on));
        p().set_updates(on);
    });
    pr.on_check_updates(crate::update::look_now);
    pr.on_open_folder(|which| open_folder(&which));
    pr.on_read(|which| read(&which));
    pr.on_close_reading(|| {
        p().set_reading("".into());
        ui().global::<Nav>().set_scroll_y(0.0);
    });
}

/// The database opens: what the sections' lines need that /settings hasn't got.
pub fn start() {
    p().set_youtube_connected(api().youtube_connected());
    let sources = local::get("video_fallback");
    let enabled = sources["enabled"].as_bool().unwrap_or(true);
    let instance = sources.s("invidious");
    p().set_invidious_instance(instance.into());
    if api().set_youtube_fallback(enabled, instance).is_ok() {
        p().set_video_fallback(enabled);
    }
    anilist_status();
}

fn youtube_account(connect: bool) {
    let pr = p();
    if pr.get_youtube_busy() || (connect && local::private()) {
        return;
    }
    pr.set_youtube_busy(true);
    pr.set_youtube_error("".into());
    pool::bg(
        move || if connect { api().sign_in_youtube() } else { api().sign_out_youtube() },
        move |result| {
            let pr = p();
            pr.set_youtube_busy(false);
            pr.set_youtube_connected(api().youtube_connected());
            match result {
                Ok(()) if connect => toast::say("YouTube connected. Try your video again."),
                Ok(()) => {
                    if !local::private() {
                        crate::player::close_youtube();
                    }
                    toast::say("Signed out of YouTube in Tubcal");
                }
                Err(error) => pr.set_youtube_error(error.into()),
            }
        },
    );
}

/// The backend's settings arrived (at the start, or after a change it refused).
pub fn loaded(s: &Value) {
    let pr = p();
    pr.set_still(s.b("fast_mode"));
    pr.set_alerts(s.get("notify_live").and_then(Value::as_bool).unwrap_or(true));
    let quiet: Vec<i64> = s.list("quiet_hours").iter().filter_map(Value::as_i64).collect();
    pr.set_quiet(quiet.len() == 2);
    if let [from, to] = quiet[..] {
        pr.set_quiet_from(from as i32);
        pr.set_quiet_to(to as i32);
    }
    pr.set_audio(if s.s("anime_sub_pref") == "dub" { "dub" } else { "sub" }.into());
    pr.set_auto_skip(s.b("anime_auto_skip"));
    show_sub(s.at("subtitle_style"));
}

/// Whether the updater may look by itself.
pub fn updates_on() -> bool {
    local::get("updates").as_bool() != Some(false)
}

// ── where you are ───────────────────────────────────────────────────────────

/// The route `settings` (or `settings:<section>`) came on screen.
pub fn show(route: &str) {
    match route.split_once(':') {
        Some((_, s)) => open(s),
        None => open(&p().get_section()),
    }
}

pub fn open(section: &str) {
    let s = if SECTIONS.contains(&section) { section } else { "appearance" };
    let pr = p();
    pr.set_reading("".into());
    pr.set_section(s.into());
    ui().global::<Nav>().set_scroll_y(0.0);
    local::set("settings_section", json!(s));
    match s {
        "anime" => anilist_status(),
        "news" => crate::news::settings_shown(),
        "films" => crate::films::prefs::settings_shown(),
        "read" => crate::read::settings_shown(),
        "podcasts" => crate::podcasts::settings_shown(),
        "mail" => crate::mail::prefs::shown(),
        "about" => about(),
        _ => {}
    }
}

/// The keys 1 to 9.
pub fn open_nth(n: usize) {
    if let Some(s) = SECTIONS.get(n.wrapping_sub(1)) {
        open(s);
    }
}

// ── saving ──────────────────────────────────────────────────────────────────

/// Settings the backend keeps: kept here at once, so the players read them, then
/// sent. If the backend says no, everything goes back to what it has.
fn put(body: Value) {
    let mut s = store::settings();
    if !s.is_object() {
        s = json!({});
    }
    if let (Some(o), Some(b)) = (s.as_object_mut(), body.as_object()) {
        for (k, v) in b {
            o.insert(k.clone(), v.clone());
        }
    }
    store::set_settings(s);
    pool::bg(
        move || api().put("/settings", &body),
        |res| match res {
            Ok(s) => store::set_settings(s),
            Err(e) => {
                toast::bad(&format!("That wasn't kept: {e}"));
                pool::bg(|| api().get("/settings"), |res| {
                    if let Ok(s) = res {
                        ui().global::<Theme>().set_still(s.b("fast_mode"));
                        loaded(&s);
                        store::set_settings(s);
                        crate::player::restyle_subtitles();
                    }
                });
            }
        },
    );
}

fn set_theme(t: &str) {
    let (choice, name) = match t {
        "light" => (ThemeChoice::Light, "light"),
        "dark" => (ThemeChoice::Dark, "dark"),
        _ => (ThemeChoice::Auto, "auto"),
    };
    ui().global::<Theme>().set_choice(choice);
    local::set("theme", json!(name));
}

// ── subtitles ───────────────────────────────────────────────────────────────

/// Fill in defaults and clamp the saved subtitle style to supported values.
pub fn subtitle_style(raw: &Value) -> Value {
    let num = |k: &str, lo: f64, hi: f64, d: f64| raw.f(k).filter(|v| v.is_finite()).map(|v| v.clamp(lo, hi)).unwrap_or(d);
    let one_of = |k: &str, list: &[&str], d: &str| {
        let v = raw.s(k);
        if list.contains(&v) { v.to_string() } else { d.to_string() }
    };
    let hex = |k: &str, d: &str| {
        let v = raw.s(k);
        if v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()) {
            v.to_ascii_lowercase()
        } else {
            d.to_string()
        }
    };
    let weight = match raw.i("weight") {
        Some(w @ (400 | 600 | 800)) => w,
        _ => 600,
    };
    let lang: String = raw.s("lang").chars().take(8).collect();
    json!({
        "size": num("size", 0.5, 2.5, 1.0),
        "font": one_of("font", &["sans", "serif", "mono", "system"], "sans"),
        "weight": weight,
        "color": hex("color", "#ffffff"),
        "edge": one_of("edge", &["none", "shadow", "outline"], "outline"),
        "bg": num("bg", 0.0, 1.0, 0.0),
        "bg_color": hex("bg_color", "#000000"),
        "position": num("position", 2.0, 30.0, 6.0),
        "lang": lang,
        "show": raw.get("show").and_then(Value::as_bool) != Some(false),
    })
}

fn parse_hex(hex: &str) -> slint::Color {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    slint::Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn show_sub(raw: &Value) {
    let st = subtitle_style(raw);
    let pr = p();
    let color = st.s("color").to_string();
    pr.set_sub_size(st.f("size").unwrap_or(1.0) as f32);
    pr.set_sub_font(st.s("font").into());
    pr.set_sub_weight(st.i("weight").unwrap_or(600) as i32);
    pr.set_sub_color(parse_hex(&color));
    pr.set_sub_color_own(!COLOURS.contains(&color.as_str()));
    pr.set_sub_color_key(color.into());
    pr.set_sub_edge(st.s("edge").into());
    pr.set_sub_bg(st.f("bg").unwrap_or(0.0) as f32);
    pr.set_sub_position(st.f("position").unwrap_or(6.0) as f32);
    let lang = st.s("lang");
    let label = LANGS.iter().find(|(k, _)| *k == lang).map(|(_, l)| l.to_string()).unwrap_or_else(|| lang.to_uppercase());
    pr.set_sub_lang(lang.into());
    pr.set_sub_lang_label(label.into());
    pr.set_sub_show(st.b("show"));
    pr.set_sub_default(st == subtitle_style(&Value::Null));
}

/// One field of the style, from the page: `value` is its text ("1.25", "true",
/// "#ffe45c").
fn set_sub(key: &str, value: &str) {
    let mut st = subtitle_style(store::settings().at("subtitle_style"));
    let v = match key {
        "size" | "bg" | "position" => match value.parse::<f64>() {
            // a slider's steps, without the float's tail
            Ok(n) => json!((n * 100.0).round() / 100.0),
            Err(_) => return,
        },
        "weight" => match value.parse::<i64>() {
            Ok(n) => json!(n),
            Err(_) => return,
        },
        "show" => json!(value == "true"),
        "font" | "color" | "edge" | "lang" => json!(value),
        _ => return,
    };
    st[key] = v;
    changed_sub(subtitle_style(&st));
}

fn changed_sub(st: Value) {
    show_sub(&st);
    let mut s = store::settings();
    if s.is_object() {
        s["subtitle_style"] = st;
        store::set_settings(s);
    }
    crate::player::restyle_subtitles();
    // sliders and quick clicks go out as one
    SUB_TIMER.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(350), || {
            let st = subtitle_style(store::settings().at("subtitle_style"));
            put(json!({ "subtitle_style": st }));
        })
    });
}

// ── AniList ─────────────────────────────────────────────────────────────────

fn anilist_status() {
    pool::bg(
        || api().get("/oauth/status"),
        |res| {
            let pr = p();
            match res {
                Ok(v) => {
                    let a = v.at("anilist");
                    let linked = a.b("connected");
                    if linked {
                        stop_polling();
                        NEW_CLIENT.with(|n| n.set(false));
                    }
                    // a wait in progress, or the steps asked for, stay
                    if !linked && (pr.get_anilist() == "waiting" || NEW_CLIENT.with(Cell::get)) {
                        return;
                    }
                    pr.set_anilist_error("".into());
                    pr.set_anilist(
                        if linked {
                            "linked"
                        } else if a.b("configured") {
                            "ready"
                        } else {
                            "setup"
                        }
                        .into(),
                    );
                }
                Err(e) => pr.set_anilist_error(e.into()),
            }
        },
    );
}

fn link_anilist() {
    let pr = p();
    let id = pr.get_client_id().trim().to_string();
    let secret = pr.get_client_secret().trim().to_string();
    pr.set_anilist_busy(true);
    pr.set_anilist_error("".into());
    pool::bg(
        move || -> Result<bool, String> {
            if !id.is_empty() && !secret.is_empty() {
                api().put("/oauth/anilist/credentials", &json!({ "client_id": id, "client_secret": secret }))?;
            }
            Ok(api().get("/oauth/status")?.at("anilist").b("configured"))
        },
        |res| {
            let pr = p();
            pr.set_anilist_busy(false);
            match res {
                Ok(true) => {
                    NEW_CLIENT.with(|n| n.set(false));
                    pr.set_client_id("".into());
                    pr.set_client_secret("".into());
                    match api().login() {
                        Ok(url) => actions::open_web(&url),
                        Err(e) => {
                            pr.set_anilist_error(e.into());
                            return;
                        }
                    }
                    pr.set_anilist("waiting".into());
                    start_polling();
                }
                Ok(false) => {
                    pr.set_anilist("setup".into());
                    pr.set_anilist_error("Paste the client's ID and secret first.".into());
                }
                Err(e) => pr.set_anilist_error(e.into()),
            }
        },
    );
}

fn start_polling() {
    POLLS.with(|n| n.set(0));
    POLL.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_secs(2), || {
            let n = POLLS.with(|n| {
                n.set(n.get() + 1);
                n.get()
            });
            if n > LINK_POLLS {
                stop_polling();
                let pr = p();
                pr.set_anilist("ready".into());
                pr.set_anilist_error("AniList didn't answer in five minutes. Link AniList tries again.".into());
                return;
            }
            pool::bg(
                || api().get("/oauth/status"),
                |res| {
                    let linked = res.is_ok_and(|v| v.at("anilist").b("connected"));
                    if linked && p().get_anilist() == "waiting" {
                        stop_polling();
                        p().set_anilist("linked".into());
                        toast::say("AniList is linked");
                        crate::anime::account_changed();
                    }
                },
            );
        })
    });
}

fn stop_polling() {
    POLL.with(slint::Timer::stop);
}

fn unlink_anilist() {
    p().set_anilist_busy(true);
    pool::bg(
        || api().delete("/oauth/anilist"),
        |res| {
            p().set_anilist_busy(false);
            match res {
                Ok(_) => {
                    toast::say("AniList isn't linked any more");
                    anilist_status();
                    crate::anime::account_changed();
                }
                Err(e) => p().set_anilist_error(e.into()),
            }
        },
    );
}

// ── about ───────────────────────────────────────────────────────────────────

/// A path as it's shown: the home folder as ~ (not on Windows, which has none).
fn shown_path(path: &Path) -> String {
    let home = local::home();
    match path.strip_prefix(&home) {
        Ok(rest) if !cfg!(windows) && home != Path::new(".") => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 10.0 { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
}

fn folder_size(dir: &Path) -> (u64, usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return (0, 0) };
    entries.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).fold((0, 0), |(b, n), m| (b + m.len(), n + 1))
}

fn about() {
    let pr = p();
    pr.set_server_note("Rust".into());
    pool::bg(
        || api().get("/data"),
        |res| {
            let Ok(d) = res else { return };
            let path = PathBuf::from(d.s("path"));
            let c = d.at("counts");
            let mut parts = vec![megabytes(d.i("size").unwrap_or(0).max(0) as u64)];
            for (key, word) in [("watched", "watched"), ("saved", "saved"), ("subscriptions", "channels followed")] {
                if let Some(n) = c.i(key) {
                    parts.push(format!("{} {word}", crate::fmt::count(n)));
                }
            }
            let pr = p();
            pr.set_data_file(shown_path(&path).into());
            pr.set_data_note(parts.join(" · ").into());
            DATA_FOLDER.with(|f| *f.borrow_mut() = path.parent().map(Path::to_path_buf));
        },
    );
    pool::bg(
        || folder_size(&crate::images::disk_dir()),
        |(bytes, n)| {
            let note = if n == 0 {
                "No pictures kept yet.".to_string()
            } else {
                format!("{} in {} pictures. Each goes after a week.", megabytes(bytes), crate::fmt::count(n as i64))
            };
            p().set_cache_note(note.into());
        },
    );
}

fn open_folder(which: &str) {
    let dir = match which {
        "data" => DATA_FOLDER.with(|f| f.borrow().clone()),
        "state" => Some(local::state_dir()),
        "cache" => Some(crate::images::disk_dir()),
        _ => None,
    };
    let Some(dir) = dir else { return };
    let _ = std::fs::create_dir_all(&dir);
    if open::that_detached(&dir).is_err() {
        toast::bad("Nothing on this computer opens folders.");
    }
}

const LICENCE: &str = include_str!("../../LICENSE");
const NOTICES: &str = include_str!("../../THIRD_PARTY_NOTICES.md");

fn read(which: &str) {
    let (title, text) = match which {
        "licence" => ("GNU General Public License", LICENCE.trim().to_string()),
        _ => ("The work of others", plain_markdown(NOTICES)),
    };
    let pr = p();
    pr.set_reading_title(title.into());
    pr.set_reading(text.into());
    ui().global::<Nav>().set_scroll_y(0.0);
}

/// Markdown made readable as plain text: headings without their #, links as
/// their words with the address after them, no emphasis marks or code ticks.
fn plain_markdown(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    for line in md.lines() {
        let line = line.trim_end();
        let heading = line.trim_start_matches('#');
        if heading.len() < line.len() && heading.starts_with(' ') {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&heading.trim().to_uppercase());
            out.push('\n');
            continue;
        }
        out.push_str(&unlink(line).replace("**", "").replace('`', ""));
        out.push('\n');
    }
    out.trim().to_string()
}

/// `[words](address)` → `words (address)`.
fn unlink(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|i| open + i) else { break };
        let Some(end) = rest[close..].find(')').map(|i| close + i) else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..close]);
        let addr = &rest[close + 2..end];
        if addr.starts_with("http") {
            out.push_str(&format!(" ({addr})"));
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_is_made_whole_and_kept_in_range() {
        let st = subtitle_style(&json!({ "size": 9, "edge": "glow", "color": "#ABCDEF", "weight": 700, "show": false, "lang": "en-GB-long-tag" }));
        assert_eq!(st.f("size"), Some(2.5));
        assert_eq!(st.s("edge"), "outline");
        assert_eq!(st.s("color"), "#abcdef");
        assert_eq!(st.i("weight"), Some(600));
        assert!(!st.b("show"));
        assert_eq!(st.s("lang"), "en-GB-lo");
        assert_eq!(subtitle_style(&Value::Null), subtitle_style(&json!({ "updated_at": 5 })));
    }

    #[test]
    fn markdown_reads_as_text() {
        assert_eq!(plain_markdown("## The app\n\nSee [Slint](https://slint.dev), **GPL**."), "THE APP\n\nSee Slint (https://slint.dev), GPL.");
        assert_eq!(unlink("a [b](#c) d"), "a b d");
    }
}

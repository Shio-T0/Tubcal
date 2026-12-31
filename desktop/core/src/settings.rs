//! Settings: the window's own sections (appearance, modules, keys, about), and
//! the list the modules' sections join. Settings in SQLite are applied
//! optimistically and restored on failure; appearance, privacy and update
//! preferences live in desktop.json.

use crate::api::{Get, api};
use crate::shell::{self, Info};
use crate::{Nav, Prefs, Section, Shell, Theme, ThemeChoice, local, pool, store, toast, ui};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

thread_local! {
    static DATA_FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static SECTIONS: RefCell<Rc<VecModel<Section>>> = RefCell::new(Rc::new(VecModel::default()));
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
    let mono = mono_family();
    pr.set_code_font(crate::fonts::code().unwrap_or(&mono).into());
    pr.set_mono_font(mono.into());
    pr.set_server("Built into Tubcal".into());
    pr.set_state_dir(shown_path(&local::state_dir()).into());
    pr.set_cache_dir(shown_path(&crate::images::disk_dir()).into());
    pr.set_private_forced(std::env::var("TUBCAL_PRIVATE").is_ok_and(|v| v == "1"));
    pr.set_private(local::private());
    pr.set_updates(updates_on());
    if let Some(s) = local::get("settings_section").as_str() {
        pr.set_section(s.into());
    }

    pr.on_open(|s| open(&s));

    pr.on_set_theme(|t| set_theme(&t));
    ui().global::<Theme>().set_clear(local::get("clear_text").as_f64().map_or(0.0, |c| c.clamp(0.0, 1.0) as f32));
    pr.on_set_clear(|c, settled| {
        ui().global::<Theme>().set_clear(c.clamp(0.0, 1.0));
        if settled {
            local::set("clear_text", json!((c.clamp(0.0, 1.0) * 100.0).round() / 100.0));
        }
    });
    pr.on_set_still(|on| {
        ui().global::<Theme>().set_still(on);
        p().set_still(on);
        put(json!({ "fast_mode": on }));
    });

    pr.on_set_private(|on| {
        local::set("private", json!(on));
        if crate::api::ready() {
            api().set_private(local::private());
        }
        p().set_private(local::private());
        for m in shell::all() {
            m.private_changed(on);
        }
        toast::say(if on { "Private: nothing you play is recorded" } else { "What you play is recorded again" });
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

/// The settings in the database arrived (at the start, or after a change it
/// refused).
pub fn loaded(s: Value) {
    let still = s.b("fast_mode");
    ui().global::<Theme>().set_still(still);
    p().set_still(still);
    store::set_settings(s);
    for m in shell::all() {
        m.settings_changed();
    }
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
    let rows = SECTIONS.with(|s| s.borrow().clone());
    let row = rows.iter().find(|r| r.key == section).or_else(|| rows.row_data(0));
    let Some(row) = row else { return };
    let key = row.key.to_string();
    let pr = p();
    pr.set_reading("".into());
    let sh = ui().global::<Shell>();
    sh.set_section_number(row.number);
    let owner = shell::all().into_iter().find(|m| m.info().settings.contains(&key.as_str()));
    sh.set_settings_own(owner.is_none());
    sh.set_settings(owner.map(|m| m.settings(&key)).unwrap_or_default());
    pr.set_section(key.as_str().into());
    ui().global::<Nav>().set_scroll_y(0.0);
    local::set("settings_section", json!(key));
    match owner {
        Some(m) => m.settings_shown(&key),
        None if key == "about" => about(),
        None if key == "modules" => crate::modules::shown(),
        None => {}
    }
}

/// The keys 1 to 9, and the three after them.
pub fn open_nth(n: usize) {
    let row = SECTIONS.with(|s| s.borrow().row_data(n.wrapping_sub(1)));
    if let Some(row) = row {
        open(&row.key);
    }
}

/// The list of sections, from the modules here.
pub(crate) fn arrange() {
    let rows = Rc::new(VecModel::from(shell::sections()));
    ui().global::<Shell>().set_sections(rows.clone().into());
    let open_now = p().get_section();
    if let Some(row) = rows.iter().find(|r| r.key == open_now) {
        ui().global::<Shell>().set_section_number(row.number);
    }
    SECTIONS.with(|s| *s.borrow_mut() = rows);
}

/// How a module's sections are set changed.
pub(crate) fn states(info: &Info, states: &[String]) {
    let rows = SECTIONS.with(|s| s.borrow().clone());
    for i in 0..rows.row_count() {
        let Some(mut row) = rows.row_data(i) else { continue };
        let state = info.settings.iter().position(|k| row.key == *k).and_then(|n| states.get(n));
        if let Some(state) = state.filter(|s| row.state != s.as_str()) {
            row.state = state.as_str().into();
            rows.set_row_data(i, row);
        }
    }
}

// ── saving ──────────────────────────────────────────────────────────────────

/// Settings the backend keeps: kept here at once, so the players read them, then
/// sent. If the backend says no, everything goes back to what it has.
pub fn put(body: Value) {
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
                toast::bad(&format!("Couldn't save that: {e}"));
                pool::bg(|| api().get("/settings"), |res| {
                    if let Ok(s) = res {
                        loaded(s);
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

// ── about ───────────────────────────────────────────────────────────────────

/// A path as it's shown: the home folder as ~ (not on Windows, which has none).
pub fn shown_path(path: &Path) -> String {
    let home = local::home();
    match path.strip_prefix(&home) {
        Ok(rest) if !cfg!(windows) && home != Path::new(".") => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

pub fn megabytes(bytes: u64) -> String {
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
                "No pictures saved yet.".to_string()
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

const LICENCE: &str = include_str!("../../../LICENSE");
const NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");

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

    /// The greys of the letters on the ground they're hardest to read on, from the
    /// strongest, in both palettes and on the player's stage.
    fn greys(t: &Theme) -> Vec<Vec<f32>> {
        let on = |ground: slint::Color, inks: &[slint::Color]| inks.iter().map(|c| t.invoke_contrast(*c, ground)).collect::<Vec<_>>();
        let mut out = Vec::new();
        for (choice, dark) in [(ThemeChoice::Dark, true), (ThemeChoice::Light, false)] {
            t.set_choice(choice);
            let ground = if dark { t.get_raised() } else { t.get_sunken() };
            out.push(on(ground, &[t.get_ink(), t.get_ink_2(), t.get_ink_3(), t.get_ink_4(), t.get_ink_off()]));
            out.push(on(t.get_paper_2(), &[t.get_paper_ink(), t.get_paper_ink_2()]));
        }
        out.push(on(t.get_stage_raised(), &[t.get_stage_ink(), t.get_stage_ink_2(), t.get_stage_ink_3()]));
        out
    }

    /// The window, on no screen.
    fn window() -> crate::AppWindow {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        struct Headless;
        impl slint::platform::Platform for Headless {
            fn create_window_adapter(&self) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
            }
        }
        slint::platform::set_platform(Box::new(Headless)).unwrap();
        crate::AppWindow::new().unwrap()
    }

    #[test]
    fn a_page_follows_its_bar_and_never_goes_back() {
        use slint::platform::{PointerEventButton, WindowEvent};
        let app = window();
        app.global::<crate::AppState>().set_ready(true);
        app.global::<Shell>().set_settings_own(true);
        app.global::<Prefs>().set_section("appearance".into());
        let nav = app.global::<Nav>();
        nav.set_section("settings".into());
        app.show().unwrap();
        app.window().set_size(slint::LogicalSize::new(1440.0, 600.0));
        slint::platform::update_timers_and_animations();
        // the bar is 8px from the page's edge, where the list of sections begins
        let at = |y: f32| slint::LogicalPosition::new(1440.0 - 264.0 - 6.0, y);
        let button = PointerEventButton::Left;
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(40.0) });
        app.window().dispatch_event(WindowEvent::PointerPressed { position: at(40.0), button });
        let mut seen = Vec::new();
        for step in 1..=8 {
            app.window().dispatch_event(WindowEvent::PointerMoved { position: at(40.0 + step as f32 * 5.0) });
            seen.push(-nav.get_scroll_y() / step as f32);
        }
        assert!(seen[0] > 5.0, "the page moves with the bar: {seen:?}");
        assert!(seen.iter().all(|s| (s - seen[0]).abs() < 0.1), "as far at every step: {seen:?}");
        // back where it was taken, the page is where it was
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(40.0) });
        assert!(nav.get_scroll_y().abs() < 0.1);
        app.window().dispatch_event(WindowEvent::PointerReleased { position: at(40.0), button });
    }

    #[test]
    fn grey_letters_reach_the_contrast_they_need_in_order() {
        let app = window();
        let t = app.global::<Theme>();
        assert!((t.invoke_contrast(slint::Color::from_rgb_u8(0, 0, 0), slint::Color::from_rgb_u8(255, 255, 255)) - 21.0).abs() < 0.01);

        // as it comes, nothing is changed
        t.set_choice(ThemeChoice::Dark);
        assert_eq!(t.get_ink_4(), slint::Color::from_rgb_u8(0x57, 0x55, 0x4f));
        let mut before = greys(&t);
        for step in 1..=10 {
            t.set_clear(step as f32 / 10.0);
            let now = greys(&t);
            for (was, is) in before.iter().zip(&now) {
                assert_eq!(was[0], is[0], "the full ink stays");
                assert!(is.windows(2).all(|w| w[0] > w[1]), "in order at {step}: {is:?}");
                assert!(was.iter().zip(is).skip(1).all(|(a, b)| b >= a), "never fainter at {step}: {was:?} {is:?}");
            }
            before = now;
        }
        // all the way: even the faintest is at 7 : 1, but what can't be pressed isn't
        for (i, row) in before.iter().enumerate() {
            let letters = if i % 2 == 0 && row.len() == 5 { &row[..4] } else { &row[..] };
            assert!(letters.iter().all(|c| *c > 6.9), "{row:?}");
        }
        assert!(before[0][4] < 3.0 && before[2][4] < 3.0);
    }
}

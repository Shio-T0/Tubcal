//! For development only (debug builds): with `TUBCAL_DRIVE=<file>`, the app
//! follows commands appended to that file, one per line, and can take its own
//! screenshots. It lets a script walk the pages without touching the keyboard
//! or the pointer of the person at the computer.
//!
//!   go <route> · back · scroll <px> · key <text|esc|space|left|right|up|down|enter>
//!   type <words, \n for Enter>
//!   theme auto|light|dark · size <w> <h> · move <x> <y> · click <x> <y>
//!   drag <x> <y> <x> <y> … (pressed at the first place, let go at the last)
//!   play <item id> · open <video id> · seek <s> · pause · expand · minimize · close
//!   tab <about|chapters|comments|queue> · shot <file.png> · quit
//!   episode <anilist id> <n> · quality <auto|1080p|…> · probe (what mpv plays, to stderr)

use crate::{Act, Nav, Theme, ThemeChoice, keys, nav, player, shell, ui};
use slint::ComponentHandle;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use std::cell::Cell;
use std::time::Duration;

thread_local! {
    static DONE: Cell<usize> = const { Cell::new(0) };
    static TIMER: slint::Timer = slint::Timer::default();
}

/// For the modules' own tests: a window with only this module in it. The test
/// has set Slint's platform, one with no screen.
pub fn stage(module: Box<dyn shell::Module>) -> &'static crate::AppWindow {
    let app: &'static crate::AppWindow = Box::leak(Box::new(crate::AppWindow::new().unwrap()));
    crate::UI.with(|u| u.set(Some(app)));
    crate::toast::init();
    nav::init();
    shell::add(module);
    shell::arrange();
    app
}

/// How far the script got, for the Tubcal that starts in place of this one.
pub(crate) fn hand_over(again: &mut std::process::Command) {
    again.env("TUBCAL_DRIVE_FROM", DONE.with(Cell::get).to_string());
}

pub(crate) fn start() {
    let Ok(path) = std::env::var("TUBCAL_DRIVE") else { return };
    DONE.with(|d| d.set(std::env::var("TUBCAL_DRIVE_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(0)));
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_millis(200), move || {
            let Ok(text) = std::fs::read_to_string(&path) else { return };
            let lines: Vec<&str> = text.lines().collect();
            let from = DONE.with(Cell::get);
            DONE.with(|d| d.set(lines.len()));
            for line in lines.iter().skip(from) {
                run(line.trim());
            }
        })
    });
}

fn key_text(word: &str) -> String {
    let k = match word {
        "esc" => Key::Escape,
        "space" => return " ".into(),
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "enter" => Key::Return,
        "tab" => Key::Tab,
        "del" => Key::Delete,
        w => return w.to_string(),
    };
    let c: char = k.into();
    c.to_string()
}

fn run(line: &str) {
    if line.is_empty() || line.starts_with('#') {
        return;
    }
    let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
    let nums: Vec<f32> = arg.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let w = ui().window();
    match cmd {
        "go" => nav::go(arg),
        "back" => {
            nav::back();
        }
        "scroll" => ui().global::<Nav>().set_scroll_y(-nums.first().copied().unwrap_or(0.0)),
        "key" => {
            let t = key_text(arg);
            if !keys::handle(&t, false, t.chars().all(char::is_uppercase), false) {
                w.dispatch_event(WindowEvent::KeyPressed { text: t.clone().into() });
                w.dispatch_event(WindowEvent::KeyReleased { text: t.into() });
            }
        }
        // words into whatever has the focus, a letter at a time; "\n" is Enter
        // and "\s" a space (lines are trimmed, so a bare space never arrives)
        "type" => {
            for ch in arg.replace("\\n", "\n").replace("\\s", " ").chars() {
                let t: slint::SharedString = ch.to_string().into();
                w.dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
                w.dispatch_event(WindowEvent::KeyReleased { text: t });
            }
        }
        "theme" => ui().global::<Theme>().set_choice(match arg {
            "light" => ThemeChoice::Light,
            "dark" => ThemeChoice::Dark,
            _ => ThemeChoice::Auto,
        }),
        "size" if nums.len() == 2 => w.set_size(slint::LogicalSize::new(nums[0], nums[1])),
        "move" if nums.len() == 2 => {
            w.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(nums[0], nums[1]) })
        }
        // the wheel at x y, by dy (negative scrolls down)
        "wheel" if nums.len() == 3 => {
            let position = slint::LogicalPosition::new(nums[0], nums[1]);
            w.dispatch_event(WindowEvent::PointerMoved { position });
            w.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: nums[2] });
        }
        "hover" if nums.len() == 2 => {
            w.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(nums[0], nums[1]) });
        }
        "click" | "rclick" if nums.len() == 2 => {
            let position = slint::LogicalPosition::new(nums[0], nums[1]);
            let button = if cmd == "click" { PointerEventButton::Left } else { PointerEventButton::Right };
            w.dispatch_event(WindowEvent::PointerMoved { position });
            w.dispatch_event(WindowEvent::PointerPressed { position, button });
            w.dispatch_event(WindowEvent::PointerReleased { position, button });
        }
        "drag" | "rdrag" if nums.len() >= 4 && nums.len() % 2 == 0 => {
            let button = if cmd == "drag" { PointerEventButton::Left } else { PointerEventButton::Right };
            let at: Vec<_> = nums.chunks(2).map(|p| slint::LogicalPosition::new(p[0], p[1])).collect();
            w.dispatch_event(WindowEvent::PointerMoved { position: at[0] });
            w.dispatch_event(WindowEvent::PointerPressed { position: at[0], button });
            for p in at.windows(2) {
                for n in 1..=8 {
                    let share = n as f32 / 8.0;
                    let position = slint::LogicalPosition::new(p[0].x + (p[1].x - p[0].x) * share, p[0].y + (p[1].y - p[0].y) * share);
                    w.dispatch_event(WindowEvent::PointerMoved { position });
                }
            }
            w.dispatch_event(WindowEvent::PointerReleased { position: at[at.len() - 1], button });
        }
        "play" => ui().global::<Act>().invoke_play(arg.into()),
        "open" => player::open_video(arg, None),
        "minimize" => player::minimize(),
        "close" => player::close(),
        "shot" => match w.take_snapshot() {
            Ok(px) => {
                let (pw, ph) = (px.width(), px.height());
                match image::RgbaImage::from_raw(pw, ph, px.as_bytes().to_vec()) {
                    Some(img) => {
                        if let Err(e) = img.save(arg) {
                            eprintln!("drive: shot {arg}: {e}");
                        }
                    }
                    None => eprintln!("drive: shot {arg}: bad buffer"),
                }
            }
            Err(e) => eprintln!("drive: shot {arg}: {e}"),
        },
        "quit" => {
            let _ = slint::quit_event_loop();
        }
        // the rest belong to a module (its `drive`)
        _ if shell::all().iter().any(|m| m.drive(cmd, arg)) => {}
        _ => eprintln!("drive: what's \"{line}\"?"),
    }
}

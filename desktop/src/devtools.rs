//! For development only (debug builds): with `TUBCAL_DRIVE=<file>`, the app
//! follows commands appended to that file, one per line, and can take its own
//! screenshots. It lets a script walk the pages without touching the keyboard
//! or the pointer of the person at the computer.
//!
//!   go <route> · back · scroll <px> · key <text|esc|space|left|right|up|down|enter>
//!   type <words, \n for Enter>
//!   theme auto|light|dark · size <w> <h> · move <x> <y> · click <x> <y>
//!   play <item id> · open <video id> · seek <s> · pause · expand · minimize · close
//!   tab <about|chapters|comments|queue> · shot <file.png> · quit
//!   episode <anilist id> <n> · quality <auto|1080p|…> · probe (what mpv plays, to stderr)

use crate::{Act, Nav, Player, Theme, ThemeChoice, keys, nav, player, ui};
use slint::ComponentHandle;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use std::cell::Cell;
use std::time::Duration;

thread_local! {
    static DONE: Cell<usize> = const { Cell::new(0) };
    static TIMER: slint::Timer = slint::Timer::default();
}

/// A script is driving this copy: it looks at AniList but changes nothing
/// there by itself (opening the inbox leaves your notes unread).
pub fn driven() -> bool {
    cfg!(debug_assertions) && std::env::var_os("TUBCAL_DRIVE").is_some()
}

pub fn start() {
    let Ok(path) = std::env::var("TUBCAL_DRIVE") else { return };
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_millis(200), move || {
            let Ok(text) = std::fs::read_to_string(&path) else { return };
            let lines: Vec<&str> = text.lines().collect();
            let from = DONE.with(Cell::get);
            for line in lines.iter().skip(from) {
                run(line.trim());
            }
            DONE.with(|d| d.set(lines.len()));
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
        "click" if nums.len() == 2 => {
            let position = slint::LogicalPosition::new(nums[0], nums[1]);
            w.dispatch_event(WindowEvent::PointerMoved { position });
            w.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            w.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        }
        "play" => ui().global::<Act>().invoke_play(arg.into()),
        "open" => player::open_video(arg, None),
        "seek" => player::seek_to(nums.first().copied().unwrap_or(0.0) as f64),
        "pause" => player::toggle_pause(),
        "mute" => player::toggle_mute(),
        "expand" => ui().global::<Player>().set_expanded(true),
        "minimize" => player::minimize(),
        "close" => player::close(),
        "tab" => ui().global::<Player>().set_tab(arg.into()),
        "episode" => crate::anime::play_episode(nums.first().copied().unwrap_or(0.0) as i64, nums.get(1).copied().unwrap_or(1.0) as i64),
        "quality" => ui().global::<Player>().invoke_pick_quality(arg.into()),
        // podcast play <id> [seconds], podcast probe, podcast follow <address>
        "podcast" => {
            let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
            let n = |i: usize| rest.split_whitespace().nth(i).and_then(|n| n.parse::<f64>().ok());
            match what {
                "play" => crate::podcasts::sound::play(n(0).unwrap_or(0.0) as i64, n(1)),
                "seek" => crate::podcasts::sound::seek_to(n(0).unwrap_or(0.0)),
                "find" => ui().global::<crate::Podcasts>().invoke_find(rest.into(), true),
                "address" => ui().global::<crate::Podcasts>().invoke_open_address(),
                "panel" => ui().global::<crate::Podcasts>().invoke_open_panel(rest.into()),
                "volume" => crate::podcasts::sound::set_volume(n(0).unwrap_or(0.0)),
                _ => {
                    eprintln!("tubcal-drive: {}", crate::podcasts::sound::probe());
                    eprintln!("tubcal-drive: {}", crate::podcasts::sea::probe());
                }
            }
        }
        "probe" => eprintln!("tubcal-drive: {}", player::probe()),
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
        _ => eprintln!("drive: what's \"{line}\"?"),
    }
}

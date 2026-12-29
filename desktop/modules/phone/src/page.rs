//! Settings → Phone: the phones, what each may do, and the code for a new one.

use crate::{PhoneRow, Phones, keep, line, ui};
use qrcode::{Color, EcLevel, QrCode};
use slint::{ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tubcal_core::{actions, fmt, shell, toast};
use tubcal_link::code;

/// Where the app is.
const RELEASES: &str = "https://github.com/Shio-T0/Tubcal/releases";

thread_local! {
    static CLOCK: slint::Timer = slint::Timer::default();
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
    static LEAVING: RefCell<String> = const { RefCell::new(String::new()) };
}

fn g() -> Phones<'static> {
    ui().global::<Phones>()
}

pub fn init() {
    let g = g();
    g.on_link(link);
    g.on_done(stop);
    g.on_get(|| actions::open_web(RELEASES));
    g.on_put(|id, what, on| {
        keep::change(&id, |p| match what.as_str() {
            "step" => p.step = on,
            "asks" => p.asks = on,
            "bridge" => p.bridge = on,
            _ => {}
        });
        line::retell();
        draw();
    });
    g.on_unlink(|id| {
        // the first press asks
        if LEAVING.with(|l| l.replace(id.to_string())) != id.as_str() {
            draw();
            return;
        }
        LEAVING.with(|l| l.borrow_mut().clear());
        let name = keep::phone(&id).map(|p| p.name).unwrap_or_default();
        line::let_go(&id);
        toast::say(&format!("{name} was unlinked. What’s already on it stays there."));
        draw();
    });
    g.on_rename(|name| {
        keep::rename(&name);
        line::retell();
        draw();
    });
}

pub fn draw() {
    let g = g();
    let all = keep::phones();
    let leaving = LEAVING.with(|l| l.borrow().clone());
    let rows: Vec<PhoneRow> = all
        .iter()
        .map(|p| {
            let here = line::is_here(&p.id);
            PhoneRow {
                id: p.id.as_str().into(),
                name: p.name.as_str().into(),
                here,
                line: if here {
                    "Connected now".into()
                } else if p.seen > 0 {
                    format!("Last connected {}", fmt::ago(p.seen)).into()
                } else {
                    "Linked".into()
                },
                step: p.step,
                asks: p.asks,
                bridge: p.bridge,
                leaving: leaving == p.id,
            }
        })
        .collect();
    g.set_state(
        match &rows[..] {
            [] => "No phones linked".to_string(),
            [one] => one.name.to_string(),
            more => format!("{} phones", more.len()),
        }
        .into(),
    );
    g.set_phones(ModelRc::from(Rc::new(VecModel::from(rows))));
    g.set_name(keep::name().into());
    g.set_has_assistant(shell::has("assistant"));
}

/// A new code, and the door behind it.
fn link() {
    let code = code::new();
    let g = g();
    g.set_code(code.as_str().into());
    g.set_picture(picture(&code::picture(&code)));
    g.set_trouble("".into());
    g.set_linking(true);
    line::open_door(code);
    UNTIL.with(|u| u.set(Some(Instant::now() + line::DOOR_OPEN)));
    tick();
    CLOCK.with(|c| c.start(slint::TimerMode::Repeated, Duration::from_secs(1), tick));
}

fn tick() {
    let left = UNTIL.with(Cell::get).map_or(0, |u| u.saturating_duration_since(Instant::now()).as_secs());
    g().set_left(format!("{}:{:02}", left / 60, left % 60).into());
}

fn stop() {
    line::close_door();
    CLOCK.with(slint::Timer::stop);
    g().set_linking(false);
    g().set_code("".into());
    g().set_picture(Image::default());
}

pub fn linked(id: &str) {
    stop();
    draw();
    if let Some(p) = keep::phone(id) {
        toast::say(&format!("{} is linked", p.name));
    }
}

pub fn door_failed(why: &str) {
    stop();
    g().set_trouble(why.into());
}

/// The code as a picture, eight pixels to a square and with the rim it needs.
fn picture(words: &str) -> Image {
    const DOT: usize = 8;
    const RIM: usize = 3;
    let Ok(q) = QrCode::with_error_correction_level(words, EcLevel::M) else { return Image::default() };
    let n = q.width();
    let side = (n + 2 * RIM) * DOT;
    let mut b = SharedPixelBuffer::<Rgb8Pixel>::new(side as u32, side as u32);
    for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % side) / DOT, (i / side) / DOT);
        let dark = (RIM..RIM + n).contains(&x) && (RIM..RIM + n).contains(&y) && q[(x - RIM, y - RIM)] == Color::Dark;
        *p = if dark { Rgb8Pixel::new(0x1f, 0x1d, 0x1a) } else { Rgb8Pixel::new(0xfb, 0xf8, 0xf1) };
    }
    Image::from_rgb8(b)
}

/// For scripts: `phone link|done|say|put <what> on|unlink`.
#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    let (what, rest) = arg.split_once(' ').unwrap_or((arg, ""));
    let first = keep::phones().first().map(|p| p.id.clone()).unwrap_or_default();
    match what {
        "link" => {
            link();
            eprintln!("phone: code {}", g().get_code());
        }
        "done" => stop(),
        "say" => keep::phones().iter().for_each(|p| eprintln!("phone: {} here={} step={} asks={} bridge={}", p.name, line::is_here(&p.id), p.step, p.asks, p.bridge)),
        "put" => {
            let (k, v) = rest.split_once(' ').unwrap_or((rest, "on"));
            g().invoke_put(first.into(), k.into(), v == "on");
        }
        "unlink" => g().invoke_unlink(first.into()),
        _ => {}
    }
}

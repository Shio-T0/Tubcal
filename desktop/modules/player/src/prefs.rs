//! Settings → Playback and → Subtitles.

use crate::api::Get;
use crate::settings::{put, subtitle_style};
use crate::{Choice, Prefs, local, player, store, toast};
use serde_json::{Value, json};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::time::Duration;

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

thread_local! {
    static SUB_TIMER: slint::Timer = slint::Timer::default();
}

fn p() -> Prefs<'static> {
    crate::ui().global::<Prefs>()
}

pub fn init() {
    let pr = p();
    pr.set_sub_langs(ModelRc::new(VecModel::from(
        LANGS.iter().map(|(k, l)| Choice { key: (*k).into(), label: (*l).into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    pr.set_quality(local::get("max_height").as_i64().unwrap_or(1080) as i32);
    pr.on_set_quality(|h| {
        local::set("max_height", json!(h));
        p().set_quality(h);
    });
    show_sub(&Value::Null);
    pr.on_set_sub(|k, v| set_sub(&k, &v));
    pr.on_reset_sub(|| {
        changed_sub(subtitle_style(&Value::Null));
        toast::say("Subtitles are back to the defaults");
    });
}

pub fn loaded() {
    show_sub(store::settings().at("subtitle_style"));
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
    player::restyle_subtitles();
    // sliders and quick clicks go out as one
    SUB_TIMER.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(350), || {
            let st = subtitle_style(store::settings().at("subtitle_style"));
            put(json!({ "subtitle_style": st }));
        })
    });
}

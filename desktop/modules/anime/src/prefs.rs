//! Settings → Anime.

use crate::api::Get;
use crate::player::ladder::Want;
use crate::settings::put;
use crate::{Prefs, local, player, store, upscale};
use serde_json::json;
use slint::ComponentHandle;

fn p() -> Prefs<'static> {
    crate::ui().global::<Prefs>()
}

pub fn init() {
    let pr = p();
    pr.set_anime_quality(match Want::from_setting(&local::get("anime_quality")) {
        Want::Max(h) => format!("{h}").into(),
        Want::Auto => "auto".into(),
    });
    pr.on_set_audio(|a| {
        let a = if a == "dub" { "dub" } else { "sub" };
        p().set_audio(a.into());
        put(json!({ "anime_sub_pref": a }));
    });
    pr.on_set_anime_quality(|k| player::set_episode_quality(Want::from_setting(&json!(k.as_str()))));
    pr.on_set_anime_upscale(upscale::set);
    upscale::init();
    pr.on_set_auto_skip(|on| {
        p().set_auto_skip(on);
        put(json!({ "anime_auto_skip": on }));
    });
}

pub fn loaded() {
    let s = store::settings();
    let pr = p();
    pr.set_audio(if s.s("anime_sub_pref") == "dub" { "dub" } else { "sub" }.into());
    pr.set_auto_skip(s.b("anime_auto_skip"));
}

/// The page is on screen.
pub fn shown() {
    p().invoke_ask_anilist();
}

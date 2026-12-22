//! Settings → Videos: the YouTube session, backup playback, live alerts.

use crate::api::{Get, api};
use crate::settings::put;
use crate::{Prefs, local, modules, player, pool, store, toast};
use serde_json::{Value, json};
use slint::ComponentHandle;
use std::path::PathBuf;

fn p() -> Prefs<'static> {
    crate::ui().global::<Prefs>()
}

/// yt-dlp: it came with this module. A build from the repository uses the
/// system's when there's none beside it.
pub fn ytdlp() -> PathBuf {
    let name = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
    let ours = modules::folder("youtube-tools").into_iter().flat_map(|d| [d.join(name), d.join("bin").join(name)]).find(|p| p.is_file());
    ours.unwrap_or_else(|| PathBuf::from(name))
}

pub fn init() {
    let pr = p();
    // the live alerts go out through notify-send
    pr.set_alerts_here(cfg!(target_os = "linux"));
    pr.on_sign_in_youtube(|| account(true));
    pr.on_sign_out_youtube(|| account(false));
    pr.on_set_video_fallback(|enabled, address| {
        let address = address.trim();
        if let Err(error) = api().set_youtube_fallback(enabled, address) {
            toast::say(&error);
            return;
        }
        local::set("video_fallback", json!({"enabled":enabled, "invidious":address}));
        p().set_video_fallback(enabled);
        p().set_invidious_instance(address.into());
        if player::using_alternative() {
            player::close_youtube();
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
}

pub fn start() {
    p().set_youtube_connected(api().youtube_connected());
    let sources = local::get("video_fallback");
    let enabled = sources["enabled"].as_bool().unwrap_or(true);
    let instance = sources.s("invidious");
    p().set_invidious_instance(instance.into());
    if api().set_youtube_fallback(enabled, instance).is_ok() {
        p().set_video_fallback(enabled);
    }
    // a followed channel's stream is about to begin: notify-send
    #[cfg(target_os = "linux")]
    api().start_notifications();
}

pub fn loaded() {
    let s = store::settings();
    let pr = p();
    pr.set_alerts(s.get("notify_live").and_then(Value::as_bool).unwrap_or(true));
    let quiet: Vec<i64> = s.list("quiet_hours").iter().filter_map(Value::as_i64).collect();
    pr.set_quiet(quiet.len() == 2);
    if let [from, to] = quiet[..] {
        pr.set_quiet_from(from as i32);
        pr.set_quiet_to(to as i32);
    }
}

/// A private session doesn't go on with your YouTube account.
pub fn private_changed(on: bool) {
    if on && (api().youtube_connected() || player::using_alternative()) {
        player::close_youtube();
    }
}

fn account(connect: bool) {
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
                        player::close_youtube();
                    }
                    toast::say("Signed out of YouTube in Tubcal");
                }
                Err(error) => pr.set_youtube_error(error.into()),
            }
        },
    );
}

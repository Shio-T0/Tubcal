//! Upscaling: episodes enlarged by Anime4K (`anime4k/`, unmodified, v4.0.1), as
//! a shader the player hands to mpv. It's Anime4K's mode C with the M network.
//!
//! Measured on a source's own 720p and 360p against its 1080p: mode C comes
//! closest to the real picture. Modes A and B redraw lines first, which at 360p
//! melts small faces, and the VL network looks the same as M for four times the
//! work.
//!
//! Anime4K only works when the picture is shown larger than the video. Here the
//! first network always runs: an episode is doubled whatever its size and the
//! picture's, and mpv makes it fit. The player gives mpv a sharp filter for that:
//! with its usual one, 1080p on a 1080p screen came out softer than without
//! Anime4K. That filter also does better than Anime4K's AutoDownscalePre x2, which
//! is left out. The second network still waits for a picture more than twice as
//! large, where there's something left to enlarge.

use crate::{Prefs, local, player, toast};
use serde_json::json;
use slint::ComponentHandle;
use std::io;
use std::path::PathBuf;

/// The network that doubles the video.
const DOUBLES: &str = include_str!("anime4k/Anime4K_Upscale_Denoise_CNN_x2_M.glsl");
/// What comes after it: the size between, and a second doubling for a much larger picture.
const AFTER: [&str; 2] = [
    include_str!("anime4k/Anime4K_AutoDownscalePre_x4.glsl"),
    include_str!("anime4k/Anime4K_Upscale_CNN_x2_S.glsl"),
];

/// All of them in the order they run: mpv takes several shaders from one file.
/// Line by line, as git gives Windows other line ends.
fn shader() -> String {
    let always = DOUBLES.lines().filter(|l| !l.starts_with("//!WHEN"));
    let clamp = include_str!("anime4k/Anime4K_Clamp_Highlights.glsl").lines();
    let mut all = String::new();
    for line in clamp.chain(always).chain(AFTER.iter().flat_map(|s| s.lines())) {
        all.push_str(line);
        all.push('\n');
    }
    all
}

pub fn init() {
    if local::get("anime_upscale").as_bool() == Some(true) {
        turn(true);
    }
}

/// The switch, in Settings or in the player.
pub fn set(on: bool) {
    if turn(on) {
        local::set("anime_upscale", json!(on));
    }
}

/// Off for this run. What you chose stays: the graphics card may only be busy now.
pub fn too_slow() {
    turn(false);
    toast::bad("Upscaling is off for now. It was too slow on this computer.");
}

fn turn(on: bool) -> bool {
    let shader = match on.then(on_disk).transpose() {
        Ok(shader) => shader,
        Err(e) => {
            eprintln!("tubcal: the upscaling shader couldn't be written: {e}");
            toast::bad("Upscaling couldn't start. Tubcal can't write to its cache folder.");
            return false;
        }
    };
    crate::ui().global::<Prefs>().set_anime_upscale(on);
    player::upscale_episodes(shader);
    true
}

/// mpv reads shaders from files only.
fn on_disk() -> io::Result<PathBuf> {
    let path = local::cache_dir().join("upscaling").join("anime4k.glsl");
    let shader = shader();
    if std::fs::read(&path).ok().as_deref() != Some(shader.as_bytes()) {
        local::write_private(&path, shader.as_bytes(), false)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shaders_stay_whole_when_joined() {
        let shader = shader();
        let starts = |with: &str| shader.lines().filter(|l| l.starts_with(with)).count();
        assert_eq!(starts("//!HOOK"), 18);
        assert_eq!(starts("//!DESC"), 18);
        assert_eq!(starts("vec4 hook()"), 18);
    }

    #[test]
    fn an_episode_is_doubled_at_any_size() {
        let shader = shader();
        let (doubles, others): (Vec<_>, Vec<_>) = shader.split("//!DESC ").skip(1).partition(|p| p.starts_with("Anime4K-v3.2-Upscale-Denoise-CNN-x2"));
        assert_eq!(doubles.len(), 9);
        assert!(doubles.iter().all(|p| !p.contains("//!WHEN")));
        // the second doubling is only for a picture that's larger still
        let second = others.iter().filter(|p| p.starts_with("Anime4K-v3.2-Upscale-CNN-x2")).collect::<Vec<_>>();
        assert!(!second.is_empty() && second.iter().all(|p| p.contains("//!WHEN OUTPUT.w MAIN.w / 1.200 >")));
    }
}

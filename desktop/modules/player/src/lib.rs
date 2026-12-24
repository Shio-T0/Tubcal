//! The player: videos, episodes and films, over the window or along its foot.

slint::include_modules!();
use tubcal_core::*;

mod keys;
mod player;
mod prefs;

use slint::ComponentFactory;

use shell::{Control, Glance, Info, Module, Playing};

tubcal_core::host!("player");

static INFO: Info = Info {
    id: "player",
    pages: &[],
    tabs: &[],
    letters: &[],
    settings: &["playback", "subtitles"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        player::init();
        prefs::init();
        tubcal_core::player::set(&player::It);
        tubcal_core::player::paint_with(&player::Picture);
    }
    fn settings_changed(&self) {
        prefs::loaded();
        player::settings_changed();
    }
    fn shutdown(&self) {
        player::shutdown();
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn strip(&self) -> Option<ComponentFactory> {
        Some(view!(StripView))
    }
    fn settings(&self, section: &str) -> ComponentFactory {
        match section {
            "subtitles" => view!(SubtitlesView),
            _ => view!(PlaybackView),
        }
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn saved_changed(&self, id: &str) {
        player::saved_changed(id);
    }
    fn sound_started(&self, who: &str) {
        if who != "player" {
            player::hush();
        }
    }
    fn playing(&self) -> Option<Playing> {
        player::playing()
    }
    fn control(&self, what: &Control) -> Option<Result<String, String>> {
        player::control(what)
    }
    fn grab(&self, text: &str, ctrl: bool, _shift: bool) -> Option<bool> {
        keys::theatre(text, ctrl)
    }
    fn elsewhere(&self, text: &str) -> bool {
        keys::elsewhere(text)
    }
    #[cfg(debug_assertions)]
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        player::drive(cmd, arg)
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

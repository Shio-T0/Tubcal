//! Anime: the season, your list, titles and people (`anime`), and where episodes
//! come from (`backend`).

slint::include_modules!();
use tubcal_core::*;

mod anime;
mod backend;
mod prefs;
mod upscale;

use slint::ComponentFactory;

use shell::{Info, Module, Glance, Opener};

tubcal_core::host!("anime");

static INFO: Info = Info {
    id: "anime",
    pages: &["anime", "anime-week", "anime-season", "anime-list", "anime-browse", "anime-social", "title", "character", "person", "studio", "user"],
    tabs: &["anime", "anime-week", "anime-season", "anime-list", "anime-browse", "anime-social"],
    letters: &[
        ("a", "anime", "Anime"),
        ("w", "anime-week", "This week's episodes"),
        ("y", "anime-list", "Your AniList"),
        ("b", "anime-browse", "Browse all anime"),
        ("c", "anime-social", "Social"),
        ("p", "user:", "Your profile"),
    ],
    settings: &["anime"],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        anime::init();
        prefs::init();
        player::watch(&anime::watching::Watch);
    }
    fn opener(&self) -> Option<Opener> {
        Some(backend::open)
    }
    fn start(&self) {
        anime::start();
    }
    fn minute(&self) {
        anime::minute();
        anime::party::minute();
    }
    fn arranged(&self) {
        anime::give::arranged();
    }
    fn settings_changed(&self) {
        prefs::loaded();
    }
    fn account_changed(&self) {
        anime::account_changed();
    }
    fn page(&self) -> ComponentFactory {
        view!(PageView)
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn strip(&self) -> Option<ComponentFactory> {
        Some(view!(StripView))
    }
    fn strip_height(&self) -> f32 {
        48.0
    }
    fn grab(&self, text: &str, _ctrl: bool, _shift: bool) -> Option<bool> {
        anime::give::shown().then(|| {
            if keys::is(text, slint::platform::Key::Escape) {
                anime::give::close();
            }
            true
        })
    }
    fn side(&self) -> ComponentFactory {
        view!(SideView)
    }
    fn settings(&self, _section: &str) -> ComponentFactory {
        view!(SettingsView)
    }
    fn shares(&self) -> Option<&'static share::Shared> {
        Some(&anime::SHARED)
    }
    fn knows(&self) -> Option<&'static dyn ask::Source> {
        Some(&anime::knows::Knows)
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn show(&self, route: &str, again: bool) {
        anime::show(route, again);
    }
    fn key(&self, text: &str, _shift: bool) -> bool {
        anime::key(text)
    }
    fn saved_changed(&self, id: &str) {
        anime::saved_changed(id);
    }
    fn open_saved(&self, item: &serde_json::Value) -> bool {
        anime::open_saved(item)
    }
    fn settings_shown(&self, _section: &str) {
        prefs::shown();
    }
    fn back(&self) -> bool {
        anime::back()
    }
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        #[cfg(debug_assertions)]
        match cmd {
            "party" => {
                anime::party::drive(arg);
                return true;
            }
            "give" => {
                anime::give::drive(arg);
                return true;
            }
            _ => {}
        }
        cmd == "episode" && {
            let mut n = arg.split_whitespace().filter_map(|n| n.parse::<i64>().ok());
            anime::play_episode(n.next().unwrap_or(0), n.next().unwrap_or(1));
            true
        }
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

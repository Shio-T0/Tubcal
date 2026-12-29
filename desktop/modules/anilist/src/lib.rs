//! Your AniList account: signing in, and what the backend asks AniList. The Anime
//! and Read rooms use it.
use tubcal_core::*;

mod backend;
mod link;

use shell::{Info, Module, Opener};

/// The backend with AniList in it.
pub mod api {
    use crate::backend::AniList;
    use std::sync::OnceLock;
    pub use tubcal_core::api::*;

    static API: OnceLock<AniList> = OnceLock::new();

    pub fn api() -> &'static AniList {
        API.get().expect("the database is open")
    }

    pub(crate) fn open(app: &'static tubcal_core::backend::Backend) -> Result<(), String> {
        let _ = API.set(AniList::add(app)?);
        Ok(())
    }
}

static INFO: Info = Info {
    id: "anilist",
    pages: &[],
    tabs: &[],
    letters: &[],
    settings: &[],
};

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        link::init();
    }
    fn opener(&self) -> Option<Opener> {
        Some(api::open)
    }
    fn start(&self) {
        link::status();
    }
    fn lend(&self, what: &str) -> Option<serde_json::Value> {
        (what == "anilist").then(|| api::api().lend()).flatten()
    }
    fn settings_shown(&self, _section: &str) {
        link::status();
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

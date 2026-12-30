//! P2P streams: films and series shared between computers with BitTorrent. The Films
//! room finds them; without this module they aren't offered, and nothing on this
//! computer can connect to a swarm.
use tubcal_core::*;

mod storage;
mod torrent;

use shell::{Info, Module, Opener};

static INFO: Info = Info {
    id: "p2p",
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
    fn opener(&self) -> Option<Opener> {
        Some(|_| {
            let films = torrent::Films::new(local::cache_dir().join("p2p"));
            backend::movie::set_peers(Some(std::sync::Arc::new(films)));
            Ok(())
        })
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

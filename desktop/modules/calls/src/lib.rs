//! Calls: what's needed to be in one. Chat finds them and holds their keys
//! (`tubcal_core::calls`); here are the microphone, the camera, the screen, the
//! connection to the server that carries it all, and the window you see it in.

slint::include_modules!();
use tubcal_core::*;

mod camera;
mod engine;
mod frames;
mod layout;
mod room;
mod screen;
mod sound;

use shell::{Glance, Info, Module};
use slint::ComponentFactory;

tubcal_core::host!("calls");

static INFO: Info = Info { id: "calls", pages: &[], tabs: &[], letters: &[], settings: &[] };

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        room::init();
    }
    fn shutdown(&self) {
        room::leave();
    }
    fn over(&self) -> Option<ComponentFactory> {
        Some(view!(OverView))
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn back(&self) -> bool {
        room::back()
    }
    #[cfg(debug_assertions)]
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        room::drive(cmd, arg)
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

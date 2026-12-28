//! Phone: Tubcal on your phone, linked to this computer. The two keep your things in
//! step, and the phone can ask the Assistant here. `keep` is which phones there are,
//! `line` what they ask and what they're told, `page` its part of Settings. The link
//! itself is a crate both sides are built from (desktop/link).

slint::include_modules!();

mod keep;
mod line;
mod net;
mod page;

use slint::ComponentFactory;
use tubcal_core::shell::{Glance, Info, Module};
use tubcal_core::*;

tubcal_core::host!("phone");

static INFO: Info = Info { id: "phone", pages: &[], tabs: &[], letters: &[], settings: &["phone"] };

struct It;

impl Module for It {
    fn info(&self) -> &'static Info {
        &INFO
    }
    fn init(&self) {
        open_host();
        page::init();
    }
    fn start(&self) {
        line::settle();
        page::draw();
    }
    fn minute(&self) {
        line::look();
        page::draw();
    }
    fn shutdown(&self) {
        net::shutdown();
    }
    fn forget(&self) {
        net::shutdown();
    }
    fn settings(&self, _section: &str) -> ComponentFactory {
        view!(SettingsView)
    }
    fn settings_shown(&self, _section: &str) {
        page::draw();
    }
    fn glance(&self) -> Glance {
        glance()
    }
    fn saved_changed(&self, _id: &str) {
        line::look_soon();
    }
    #[cfg(debug_assertions)]
    fn drive(&self, cmd: &str, arg: &str) -> bool {
        cmd == "phone" && {
            page::drive(arg);
            true
        }
    }
}

#[unsafe(no_mangle)]
pub fn tubcal_module() -> Box<dyn Module> {
    Box::new(It)
}

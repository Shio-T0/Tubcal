//! The page of your add-ons, and Stremio's list of other people's.

use super::addons::{self, Offer};
use crate::{FilmAddon, FilmAddons, FilmOffer, actions, pool, toast, ui};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;

/// How many of Stremio's list are shown until you filter it.
const SHOWN: usize = 40;

thread_local! {
    static OFFERS: RefCell<Vec<Offer>> = const { RefCell::new(Vec::new()) };
}

fn v() -> FilmAddons<'static> {
    ui().global::<FilmAddons>()
}

pub fn init() {
    let p = v();
    p.on_add(|link| add(&link, true));
    p.on_switch(|key, on| {
        addons::switch(&key, on);
        changed();
    });
    p.on_remove(|key| {
        let Some(gone) = addons::remove(&key) else { return };
        changed();
        toast::offer("Add-on removed", "Undo", move || {
            addons::restore(gone);
            changed();
        });
    });
    p.on_move(|key, by| {
        addons::move_by(&key, by);
        changed();
    });
    p.on_open_page(|key| {
        if let Some(page) = addons::page_of(&key) {
            actions::open_web(&page);
        }
    });
    p.on_add_offer(|url| {
        let setup = OFFERS.with(|o| o.borrow().iter().find(|x| x.url == url.as_str()).map(|x| x.setup.clone())).unwrap_or_default();
        if setup.is_empty() {
            add(&url, false);
        } else {
            actions::open_web(&setup);
            toast::say("Set it up in your browser, then paste its link here.");
        }
    });
    p.on_filtered(|_| offers());
}

pub fn show() {
    v().set_fixed(addons::from_environment());
    mine();
    pool::bg(addons::learn, |()| mine());
    if OFFERS.with(|o| o.borrow().is_empty()) {
        list();
    }
}

fn list() {
    v().set_offers_loading(true);
    v().set_offers_error("".into());
    pool::bg(addons::community, |got| {
        v().set_offers_loading(false);
        match got {
            Ok(all) => {
                OFFERS.with(|o| *o.borrow_mut() = all);
                offers();
            }
            Err(e) => v().set_offers_error(e.into()),
        }
    });
}

/// `typed`: from the field, which empties once it's in.
fn add(link: &str, typed: bool) {
    let link = link.trim().to_string();
    if link.is_empty() || v().get_adding() || addons::from_environment() {
        return;
    }
    v().set_adding(true);
    pool::interactive(
        move || (addons::add(&link), link),
        move |(added, link)| {
            v().set_adding(false);
            match added {
                Err(e) => toast::bad(&e),
                Ok(name) => {
                    if typed {
                        v().set_link("".into());
                    }
                    OFFERS.with(|o| o.borrow_mut().retain(|x| x.url != link));
                    offers();
                    changed();
                    toast::say(&format!("{name} added"));
                }
            }
        },
    );
}

fn changed() {
    mine();
    super::prefs::state();
    super::addons_changed();
}

fn mine() {
    let row = |a: addons::Line| FilmAddon { key: a.key.into(), name: a.name.into(), what: a.what.into(), words: a.words.into(), went: a.went.into(), on: a.on, own: a.own, page: a.page };
    let rows: Vec<FilmAddon> = if addons::from_environment() { Vec::new() } else { addons::lines().into_iter().map(row).collect() };
    // the same rows stay, so a switch glides
    let now = v().get_mine();
    if now.row_count() == rows.len() && now.iter().zip(&rows).all(|(a, b)| a.key == b.key) {
        rows.into_iter().enumerate().for_each(|(i, r)| now.set_row_data(i, r));
    } else {
        v().set_mine(ModelRc::new(VecModel::from(rows)));
    }
}

fn offers() {
    let want = v().get_filter().trim().to_lowercase();
    let row = |o: &Offer| FilmOffer { url: o.url.as_str().into(), name: o.name.as_str().into(), what: o.what.as_str().into(), words: o.words.as_str().into(), setup: !o.setup.is_empty() };
    let rows: Vec<FilmOffer> =
        OFFERS.with(|o| o.borrow().iter().filter(|o| want.is_empty() || [&o.name, &o.what, &o.words].iter().any(|s| s.to_lowercase().contains(&want))).take(if want.is_empty() { SHOWN } else { usize::MAX }).map(row).collect());
    v().set_offers(ModelRc::new(VecModel::from(rows)));
}

//! Settings → Films & Series.

use super::store;
use crate::backend::movie;
use crate::regions::{self, REGIONS, capital, region_name};
use crate::{Choice, FilmPrefs, fmt, toast, ui};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

fn fp() -> FilmPrefs<'static> {
    ui().global::<FilmPrefs>()
}

pub fn init() {
    regions::choose(&store::read(|d| d.region.clone()));
    let p = fp();
    p.on_set_p2p(|on| {
        if let Some(peers) = movie::peers() {
            peers.set_off(!on);
        }
        if !on {
            crate::player::close_p2p();
        }
        if store::set_p2p_disabled(!on).is_err() {
            toast::bad("Couldn’t save that. It holds until Tubcal closes.");
        }
        fp().set_p2p_on(on);
        ways_changed();
    });
    p.on_set_follow_on(|on| {
        store::change(|d| d.follow_on = on);
        fp().set_follow_on(on);
    });
    p.on_set_off_list(|on| {
        store::change(|d| d.off_watchlist = on);
        fp().set_off_list(on);
    });
    p.on_set_archive(|on| {
        store::change(|d| d.archive = on);
        fp().set_archive(on);
        super::home::forget();
        ways_changed();
    });
    p.on_add_folder(|t| add_folder(&t));
    p.on_remove_folder(|i| {
        store::change(|d| {
            if (i as usize) < d.folders.len() {
                d.folders.remove(i as usize);
            }
        });
        folders_shown();
        super::scan_folders(false);
    });
    p.on_scan(|| super::scan_folders(true));
    p.on_set_region(|code| {
        store::change(|d| d.region = code.to_string());
        regions::choose(&code);
        super::home::forget();
        ways_changed();
        regions_shown();
    });
    settings_shown();
}

fn ways_changed() {
    super::find::forget();
    super::title::ways_changed();
    super::watch::ways_changed();
}

/// The P2P module is here, or isn't: what you chose goes to it.
pub fn p2p_here() {
    let peers = movie::peers();
    if let Some(p) = &peers {
        p.set_off(store::p2p_turned_off());
    }
    if fp().get_p2p_here() != peers.is_some() {
        fp().set_p2p_here(peers.is_some());
        ways_changed();
    }
}

pub fn settings_shown() {
    let p = fp();
    let (archive, off, follow) = store::read(|d| (d.archive, d.off_watchlist, d.follow_on));
    p.set_p2p_on(!store::p2p_turned_off());
    p.set_archive(archive);
    p.set_off_list(off);
    p.set_follow_on(follow);
    state();
    folders_shown();
    regions_shown();
}

/// What the list of settings says of the room.
pub fn state() {
    let on = super::addons::lines().iter().filter(|a| a.on).count();
    fp().set_state(fmt::plural_of(on, "add-on", "add-ons").into());
}

fn regions_shown() {
    let p = fp();
    let chosen = store::read(|d| d.region.clone());
    let same = format!("Same as this computer ({})", region_name(&regions::of_locale()));
    let mut rows = vec![Choice { label: same.as_str().into(), ..Default::default() }];
    rows.extend(REGIONS.iter().map(|(c, n, _)| Choice { key: (*c).into(), label: capital(n).into(), ..Default::default() }));
    p.set_regions(ModelRc::new(VecModel::from(rows)));
    p.set_region_label(if chosen.is_empty() { same } else { capital(&region_name(&chosen)) }.into());
    p.set_region(chosen.into());
}

pub fn folders_shown() {
    let p = fp();
    let (folders, files) = store::read(|d| (d.folders.clone(), d.files.clone()));
    p.set_folders(ModelRc::new(VecModel::from(folders.iter().map(|f| SharedString::from(f.as_str())).collect::<Vec<_>>())));
    let unknown = files.iter().filter(|f| f.unknown).count();
    let found = fmt::plural_of(files.len(), "file", "files");
    p.set_folder_note(
        if folders.is_empty() {
            String::new()
        } else if files.is_empty() {
            "No films or episodes found in them.".to_string()
        } else if unknown > 0 {
            format!("{found}, {unknown} not recognised by name.")
        } else {
            format!("{found}.")
        }
        .into(),
    );
}

pub fn scanning(on: bool) {
    fp().set_scanning(on);
}

fn add_folder(text: &str) {
    let t = text.trim();
    if t.is_empty() {
        return;
    }
    let path = super::library::expand(t);
    if !path.is_dir() {
        toast::bad("There’s no folder there.");
        return;
    }
    // kept as you wrote it, with ~ for your home
    let home = crate::local::home();
    let shown = match path.strip_prefix(&home) {
        Ok(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.to_string_lossy()),
        _ => path.to_string_lossy().to_string(),
    };
    let added = store::change(|d| {
        if d.folders.contains(&shown) {
            false
        } else {
            d.folders.push(shown.clone());
            true
        }
    });
    if !added {
        toast::say("That folder is already added");
        return;
    }
    fp().set_folder_text("".into());
    folders_shown();
    super::scan_folders(true);
}

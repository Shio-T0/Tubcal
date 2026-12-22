//! Settings → Films: your folders, what plays here, and where you are (for
//! release dates and certificates).

use crate::backend::movie;
use super::{movie_api, movie_api::stremio, store};
use crate::regions::{self, REGIONS, capital, region_name};
use crate::{Choice, FilmPrefs, pool, toast, ui};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

fn fp() -> FilmPrefs<'static> {
    ui().global::<FilmPrefs>()
}

pub fn init() {
    regions::choose(&store::read(|d| d.region.clone()));
    let p = fp();
    p.on_set_disable_p2p(|disabled| {
        if let Some(peers) = movie::peers() {
            peers.set_off(disabled);
        }
        if disabled {
            crate::player::close_p2p();
        }
        if store::set_p2p_disabled(disabled).is_err() {
            toast::bad("Couldn’t save the P2P setting. It applies for this session only.");
        }
        fp().set_disable_p2p(disabled);
        super::title::p2p_changed();
    });
    p.on_save_stremio(|s| {
        if fp().get_checking_stremio() || stremio::from_environment() {
            return;
        }
        let value = s.trim().to_owned();
        fp().set_checking_stremio(true);
        pool::bg(
            move || (stremio::check(&value), value),
            |(result, value)| {
                fp().set_checking_stremio(false);
                if let Err(e) = result {
                    toast::bad(&e);
                    return;
                }
                store::set_view("stremio", &value);
                super::title::catalogue_changed();
                toast::say(if value.is_empty() { "Public Domain Movies restored" } else { "Stremio add-on connected" });
            },
        );
    });
    p.on_save_catalogue(|s| {
        if fp().get_checking_catalogue() || movie_api::from_environment() {
            return;
        }
        let value = s.trim().to_owned();
        fp().set_checking_catalogue(true);
        pool::bg(
            move || (movie_api::check(&value), value),
            |(result, value)| {
                fp().set_checking_catalogue(false);
                if let Err(e) = result {
                    toast::bad(&e);
                    return;
                }
                store::set_view("catalogue", &value);
                super::with(|d| {
                    d.tonight_at = 0;
                    d.tonight_token += 1;
                    d.trending.clear();
                    d.known.retain(|id, _| *id > 0);
                });
                super::lists::catalogue_changed();
                super::title::catalogue_changed();
                toast::say(if value.is_empty() { "Automatic catalogue discovery restored" } else { "Movie catalogue connected" });
            },
        );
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
    p.on_set_archive(|on| {
        store::change(|d| d.archive = on);
        super::with(|d| {
            d.free_asked = false;
            if !on {
                d.free.clear();
                d.archive.clear();
            }
        });
        fp().set_archive(on);
        super::marks_changed();
    });
    p.on_set_off_watchlist(|on| {
        store::change(|d| d.off_watchlist = on);
        fp().set_off_watchlist(on);
    });
    p.on_set_region(|code| {
        store::change(|d| d.region = code.to_string());
        regions::choose(&code);
        super::with(|d| d.tonight_at = 0);
        regions_shown();
    });
    regions_shown();
    settings_shown();
}

/// The P2P module is here, or isn't: what you chose goes to it.
pub fn p2p_here() {
    let peers = movie::peers();
    if let Some(p) = &peers {
        p.set_off(store::p2p_turned_off());
    }
    let had = fp().get_p2p_here();
    fp().set_p2p_here(peers.is_some());
    if had != peers.is_some() {
        super::title::p2p_changed();
    }
}

/// Settings → Films opened: what's true now.
pub fn settings_shown() {
    let p = fp();
    p.set_disable_p2p(store::p2p_turned_off());
    p.set_catalogue_override(movie_api::from_environment());
    p.set_catalogue(store::view("catalogue").into());
    p.set_stremio_override(stremio::from_environment());
    p.set_stremio_addon(store::view("stremio").into());
    let (archive, off) = store::read(|d| (d.archive, d.off_watchlist));
    p.set_archive(archive);
    p.set_off_watchlist(off);
    folders_shown();
    regions_shown();
}

fn regions_shown() {
    let p = fp();
    let chosen = store::read(|d| d.region.clone());
    let auto = super::region();
    let mut rows = vec![Choice { key: "".into(), label: format!("As this computer says ({})", region_name(&auto)).into(), ..Default::default() }];
    rows.extend(REGIONS.iter().map(|(c, n, _)| Choice { key: (*c).into(), label: capital(n).into(), ..Default::default() }));
    p.set_regions(ModelRc::new(VecModel::from(rows)));
    p.set_region(chosen.clone().into());
    p.set_region_label(if chosen.is_empty() { format!("As this computer says ({})", region_name(&auto)) } else { capital(&region_name(&chosen)) }.into());
}


pub fn folders_shown() {
    let p = fp();
    let (folders, files) = store::read(|d| (d.folders.clone(), d.files.clone()));
    p.set_folders(ModelRc::new(VecModel::from(folders.iter().map(|f| SharedString::from(f.as_str())).collect::<Vec<_>>())));
    let found = files.iter().filter(|f| f.id > 0).count();
    let unknown = files.len() - found;
    p.set_folder_note(
        if folders.is_empty() {
            String::new()
        } else if files.is_empty() {
            "No films found in them yet. A file counts when it's a video of 150 MB or more.".to_string()
        } else if unknown > 0 {
            format!("{} found; Wikipedia couldn't tell which film {unknown} of them are. Their names need a title and a year, like \"Detour (1945).mkv\".", files.len())
        } else {
            format!("{} found, each matched to its film.", files.len())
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
        toast::bad("There's no folder there.");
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
        toast::say("That folder is there already");
        return;
    }
    fp().set_folder_text("".into());
    folders_shown();
    super::scan_folders(true);
}

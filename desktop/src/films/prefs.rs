//! Settings → Films: your TMDB key and account, your folders, what plays
//! here, and where you are (for release dates and where films stream).

use super::{fl, store, tmdb};
use crate::api::Get;
use crate::{Choice, FilmPrefs, pool, toast, ui};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::Cell;

/// The countries offered, by their ISO codes, with their names.
const REGIONS: &[(&str, &str)] = &[
    ("AR", "Argentina"),
    ("AU", "Australia"),
    ("AT", "Austria"),
    ("BE", "Belgium"),
    ("BR", "Brazil"),
    ("CA", "Canada"),
    ("CL", "Chile"),
    ("CN", "China"),
    ("CO", "Colombia"),
    ("CZ", "Czechia"),
    ("DK", "Denmark"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("DE", "Germany"),
    ("GR", "Greece"),
    ("HK", "Hong Kong"),
    ("HU", "Hungary"),
    ("IS", "Iceland"),
    ("IN", "India"),
    ("ID", "Indonesia"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IT", "Italy"),
    ("JP", "Japan"),
    ("KR", "South Korea"),
    ("MX", "Mexico"),
    ("NL", "the Netherlands"),
    ("NZ", "New Zealand"),
    ("NO", "Norway"),
    ("PH", "the Philippines"),
    ("PL", "Poland"),
    ("PT", "Portugal"),
    ("RO", "Romania"),
    ("SG", "Singapore"),
    ("ZA", "South Africa"),
    ("ES", "Spain"),
    ("SE", "Sweden"),
    ("CH", "Switzerland"),
    ("TW", "Taiwan"),
    ("TH", "Thailand"),
    ("TR", "Turkey"),
    ("UA", "Ukraine"),
    ("GB", "the United Kingdom"),
    ("US", "the United States"),
];

/// "GB" → "the United Kingdom". A code not listed is said as it is.
pub fn region_name(code: &str) -> String {
    REGIONS.iter().find(|(c, _)| c.eq_ignore_ascii_case(code)).map(|(_, n)| n.to_string()).unwrap_or_else(|| code.to_uppercase())
}

thread_local! {
    // the sign-in being waited for: its turn, so Cancel stops the asking
    static WAITING: Cell<u64> = const { Cell::new(0) };
}

fn fp() -> FilmPrefs<'static> {
    ui().global::<FilmPrefs>()
}

pub fn init() {
    let p = fp();
    p.on_save_key(|t| save_key(&t));
    p.on_forget_key(|| {
        let session = store::account().session;
        if !session.is_empty() {
            pool::spawn(move || tmdb::end_session(&session));
        }
        store::set_account(|a| *a = Default::default());
        fp().set_key_text("".into());
        super::key_changed();
        settings_shown();
        toast::say("The key is forgotten");
    });
    p.on_get_key(|| crate::actions::open_web("https://www.themoviedb.org/settings/api"));
    p.on_sign_in(sign_in);
    p.on_cancel_sign_in(|| {
        WAITING.with(|w| w.set(w.get() + 1));
        settings_shown();
    });
    p.on_sign_out(sign_out);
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
        super::keys_from_store();
        regions_shown();
    });
    regions_shown();
    settings_shown();
}

/// Settings → Films opened: what's true now.
pub fn settings_shown() {
    let p = fp();
    let a = store::account();
    p.set_has_key(!a.token.trim().is_empty());
    if p.get_key_state() != "checking" {
        p.set_key_state(if a.token.trim().is_empty() { "" } else { "good" }.into());
        p.set_key_note(if a.token.trim().is_empty() { "".into() } else { "TMDB took the key. It's kept on this computer only.".into() });
    }
    let waiting = p.get_account() == "waiting";
    if !waiting {
        p.set_account(if a.session.is_empty() { "" } else { "signed-in" }.into());
    }
    p.set_account_name(if a.name.is_empty() { a.username.clone() } else { format!("{} ({})", a.name, a.username) }.into());
    if !waiting {
        p.set_account_note("".into());
    }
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
    rows.extend(REGIONS.iter().map(|(c, n)| Choice { key: (*c).into(), label: capital(n).into(), ..Default::default() }));
    p.set_regions(ModelRc::new(VecModel::from(rows)));
    p.set_region(chosen.clone().into());
    p.set_region_label(if chosen.is_empty() { format!("As this computer says ({})", region_name(&auto)) } else { capital(&region_name(&chosen)) }.into());
}

/// "the United Kingdom" → "The United Kingdom", for a list.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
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
            format!("{} found; TMDB couldn't tell which film {unknown} of them are. Their names need a title and a year, like \"Detour (1945).mkv\".", files.len())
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

// ── the key ─────────────────────────────────────────────────────────────────

fn save_key(text: &str) {
    let token: String = text.trim().chars().filter(|c| !c.is_whitespace()).collect();
    let p = fp();
    if token.is_empty() {
        p.set_key_state("bad".into());
        p.set_key_note("Paste the key first.".into());
        return;
    }
    p.set_key_state("checking".into());
    p.set_key_note("Asking TMDB…".into());
    let t = token.clone();
    pool::bg(
        move || tmdb::check_key(&t),
        move |res| {
            let p = fp();
            match res {
                Ok(()) => {
                    let changed = store::account().token != token;
                    store::set_account(|a| {
                        if a.token != token {
                            // another key is another account's
                            a.session.clear();
                            a.account = 0;
                        }
                        a.token = token.clone();
                    });
                    p.set_key_state("good".into());
                    p.set_key_note("TMDB took the key. It's kept on this computer only.".into());
                    p.set_key_text("".into());
                    if changed {
                        super::key_changed();
                    }
                    settings_shown();
                    if crate::nav::current().starts_with("film") {
                        let r = crate::nav::current();
                        super::show(&r, true);
                    }
                }
                Err(e) => {
                    p.set_key_state("bad".into());
                    p.set_key_note(e.into());
                }
            }
        },
    );
}

// ── your account ────────────────────────────────────────────────────────────

fn sign_in() {
    let p = fp();
    if !tmdb::has_key() {
        p.set_account_note("Add your key first.".into());
        return;
    }
    let turn = WAITING.with(|w| {
        w.set(w.get() + 1);
        w.get()
    });
    p.set_account("waiting".into());
    p.set_account_note("Asking TMDB…".into());
    pool::bg(tmdb::request_token, move |res| {
        if WAITING.with(Cell::get) != turn {
            return;
        }
        match res {
            Ok((token, url)) => {
                crate::actions::open_web(&url);
                fp().set_account_note("Your browser has TMDB's page open: approve Tubcal there. This page notices by itself.".into());
                poll(token, turn, 0);
            }
            Err(e) => {
                let p = fp();
                p.set_account("".into());
                p.set_account_note(e.into());
            }
        }
    });
}

/// Ask every three seconds, for ten minutes, whether you've approved it.
fn poll(token: String, turn: u64, n: u32) {
    if n > 200 {
        let p = fp();
        p.set_account("".into());
        p.set_account_note("TMDB wasn't approved in time. Try again when you're ready.".into());
        return;
    }
    slint::Timer::single_shot(std::time::Duration::from_secs(3), move || {
        if WAITING.with(Cell::get) != turn {
            return;
        }
        let t = token.clone();
        pool::bg(
            move || -> Result<Option<(String, serde_json::Value)>, String> {
                match tmdb::session_for(&t)? {
                    Some(session) => {
                        let acc = tmdb::account(&session)?;
                        Ok(Some((session, acc)))
                    }
                    None => Ok(None),
                }
            },
            move |res| {
                if WAITING.with(Cell::get) != turn {
                    return;
                }
                match res {
                    Ok(Some((session, acc))) => {
                        let avatar = acc.at("avatar").at("tmdb").s("avatar_path").to_string();
                        store::set_account(|a| {
                            a.session = session;
                            a.account = acc.i("id").unwrap_or(0);
                            a.username = acc.s("username").to_string();
                            a.name = acc.s("name").to_string();
                            a.avatar = if avatar.is_empty() { String::new() } else { tmdb::image(&avatar, "w185") };
                        });
                        super::keys_from_store();
                        let p = fp();
                        p.set_account("signed-in".into());
                        p.set_account_note("".into());
                        settings_shown();
                        super::load_account(true);
                        toast::say("Signed in to TMDB");
                    }
                    Ok(None) => poll(token, turn, n + 1),
                    Err(e) => {
                        let p = fp();
                        p.set_account("".into());
                        p.set_account_note(e.into());
                    }
                }
            },
        );
    });
}

fn sign_out() {
    let session = store::account().session;
    if !session.is_empty() {
        pool::spawn(move || tmdb::end_session(&session));
    }
    store::set_account(|a| {
        a.session.clear();
        a.account = 0;
        a.username.clear();
        a.name.clear();
        a.avatar.clear();
    });
    super::keys_from_store();
    let f = fl();
    f.set_signed_in(false);
    f.set_face(Default::default());
    super::load_account(true);
    super::lists::account_changed();
    super::marks_changed();
    settings_shown();
    toast::say("Signed out of TMDB");
}

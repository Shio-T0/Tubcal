//! Tubcal's core: the window, the sidebar, Settings, Saved, the keys, pictures,
//! and the embedded backend's shared part. The program (`desktop/app`) is a few
//! lines that call `run`; the rooms are modules (`desktop/modules`), libraries
//! this one loads (`modules`) and talks to through `shell`.

slint::include_modules!();

pub mod actions;
pub mod agenda;
pub mod api;
#[cfg(target_os = "linux")]
mod appimage;
pub mod ask;
pub mod blocks;
pub mod calls;
pub mod catalogue;
pub mod desk;
#[cfg(debug_assertions)]
pub mod devtools;
pub mod far;
pub mod fmt;
pub mod fonts;
pub mod images;
pub mod keys;
pub mod local;
#[cfg(target_os = "macos")]
mod mac;
pub mod mdedit;
pub mod modules;
pub mod nav;
pub mod player;
pub mod pool;
pub mod post;
pub mod regions;
pub mod rich;
mod saved;
pub mod season;
pub mod secrets;
pub mod settings;
pub mod share;
pub mod shell;
pub mod sidebar;
pub mod store;
pub mod toast;
mod update;
pub mod web;
#[cfg(windows)]
mod win;

pub use tubcal_backend as backend;
// in this DLL, beside the encoding_rs it points into (Cargo.toml)
#[cfg(windows)]
use chardetng as _;

use slint::ComponentHandle;
use std::cell::Cell;
use std::time::Duration;

thread_local! {
    static UI: Cell<Option<&'static AppWindow>> = const { Cell::new(None) };
}

/// The window. It lives as long as the app does.
pub fn ui() -> &'static AppWindow {
    UI.with(|u| u.get()).expect("the window exists")
}

/// The keyboard goes back to the window, from a field or a sheet that closed.
pub fn take_keys() {
    ui().invoke_take_keys();
}

/// A script is driving this copy (devtools.rs): it looks at AniList but changes
/// nothing there by itself.
pub fn driven() -> bool {
    cfg!(debug_assertions) && std::env::var_os("TUBCAL_DRIVE").is_some()
}

fn start_backend() {
    let st = ui().global::<AppState>();
    st.set_start_error("".into());
    st.set_starting_note("Starting Tubcal…".into());
    let private = local::private();
    let openers: Vec<shell::Opener> = shell::all().iter().filter_map(|m| m.opener()).collect();
    std::thread::spawn(move || {
        let res = api::init(private).and_then(|()| openers.iter().try_for_each(|open| open(api::api())));
        let _ = slint::invoke_from_event_loop(move || {
            let st = ui().global::<AppState>();
            match res {
                Ok(()) => {
                    st.set_ready(true);
                    load_shared();
                    for m in shell::all() {
                        m.start();
                    }
                    nav::arrived();
                    modules::start();
                    take_keys();
                    update::start();
                }
                Err(e) => st.set_start_error(e.into()),
            }
        });
    });
}

/// What every room reads: the settings, your places, what you saved.
fn load_shared() {
    use api::{Get, api};
    pool::bg(|| api().get("/settings"), |res| {
        if let Ok(s) = res {
            settings::loaded(s);
        }
    });
    pool::bg(|| api().get("/progress"), |res| {
        if let Ok(p) = res {
            store::set_all_progress(p.at("progress"));
            store::refresh();
            for m in shell::all() {
                m.progress_loaded();
            }
        }
    });
    pool::bg(|| api().get("/saved"), |res| {
        if let Ok(s) = res {
            store::set_saved_ids(s.list("items").iter().map(|i| i.s("id").to_string()));
            store::refresh();
        }
    });
}

/// The day and the hour, for the headings.
fn tell_the_time() {
    let st = ui().global::<AppState>();
    st.set_weekday(fmt::weekday().into());
    st.set_date_line(fmt::day_month().into());
    st.set_part_of_day(fmt::part_of_day().into());
}

/// `--check-backend <empty folder>`: release staging checks the actual program
/// without a window, real profile, media downloads, updater or background tasks.
/// Every module beside it is opened too.
fn check_backend(dir: Option<std::ffi::OsString>) -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(dir.ok_or_else(|| anyhow::anyhow!("Expected an empty test directory."))?);
    anyhow::ensure!(dir.read_dir()?.next().is_none(), "Expected an empty test directory.");
    let backend: &'static backend::Backend = Box::leak(Box::new(backend::Backend::open(&dir, true).map_err(anyhow::Error::msg)?));
    for request in ["/settings", "/saved", "/progress", "/data"] {
        backend.get(request).map_err(anyhow::Error::msg)?;
    }
    for (id, module) in modules::open_all()? {
        if let Some(open) = module.opener() {
            open(backend).map_err(|e| anyhow::anyhow!("{id}: {e}"))?;
        }
        println!("{id}");
    }
    Ok(())
}

/// The program, from the first line of `main` to the last.
pub fn run() -> anyhow::Result<()> {
    // two libraries for encrypted connections are built in (the Sumidoku server in Read
    // brings the second), and whoever doesn't say which gets this one
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|a| a.to_str()) {
        Some("--check-backend") => return check_backend(args.next()),
        // `--modules videos,news`: choose from a script, with nothing on screen
        Some("--modules") => return modules::from_script(args.next()),
        _ => {}
    }
    // Windows' installer hooks (install, update, uninstall) run here and end the
    // process; on every system, a downloaded update goes in here if closing didn't
    // put it in
    velopack::VelopackApp::build().run();
    #[cfg(windows)]
    if win::another_instance() {
        return Ok(());
    }
    // a Linux AppImage: in the app menu, as an installer would put it
    #[cfg(target_os = "linux")]
    appimage::menu_entry();
    // what you took off last time goes before anything is loaded
    modules::clear_removed();
    let window: &'static AppWindow = Box::leak(Box::new(AppWindow::new()?));
    UI.with(|u| u.set(Some(window)));
    #[cfg(windows)]
    win::fonts(window);
    #[cfg(target_os = "macos")]
    mac::fonts(window);
    let theme = window.global::<Theme>();
    fonts::init(&theme.get_sans());
    theme.set_choice(match local::get("theme").as_str() {
        Some("light") => ThemeChoice::Light,
        Some("dark") => ThemeChoice::Dark,
        _ => ThemeChoice::Auto,
    });
    theme.set_evening(fmt::is_evening());
    tell_the_time();
    let clock = slint::Timer::default();
    clock.start(slint::TimerMode::Repeated, Duration::from_secs(60), || {
        ui().global::<Theme>().set_evening(fmt::is_evening());
        tell_the_time();
        for m in shell::all() {
            m.minute();
        }
    });

    toast::init();
    nav::init();
    settings::init();
    sidebar::init();
    saved::init();
    actions::init();
    player::hook(window);
    modules::init();
    nav::go_home();

    window.global::<Util>().on_initial(|name| {
        let first = name.trim().chars().find(|c| c.is_alphanumeric()).unwrap_or('·');
        first.to_uppercase().collect::<String>().into()
    });

    let st = window.global::<AppState>();
    st.on_retry_start(start_backend);
    st.on_theme_cycle(keys::cycle_theme);
    window.on_key(|t, c, s, a| keys::handle(&t, c, s, a));

    images::prune_disk();
    #[cfg(debug_assertions)]
    devtools::start();
    start_backend();
    window.run()?;
    for m in shell::all() {
        m.shutdown();
    }
    if modules::restarting() {
        return modules::restart_now();
    }
    update::on_exit(false);
    Ok(())
}

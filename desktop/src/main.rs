//! Tubcal desktop with its embedded Rust backend and libmpv player.

// a window program on Windows: no console window behind it (debug builds keep
// theirs, for the log)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

slint::include_modules!();

mod actions;
mod anime;
mod api;
#[cfg(target_os = "linux")]
mod appimage;
#[cfg(debug_assertions)]
mod devtools;
mod films;
mod fmt;
mod images;
mod keys;
mod local;
#[cfg(target_os = "macos")]
mod mac;
mod mail;
mod nav;
mod news;
mod player;
mod podcasts;
mod pool;
mod read;
mod rich;
mod saved;
mod settings;
mod store;
mod toast;
mod update;
mod videos;
#[cfg(windows)]
mod win;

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

fn start_backend() {
    let st = ui().global::<AppState>();
    st.set_start_error("".into());
    st.set_starting_note("Starting Tubcal…".into());
    let private = local::private();
    std::thread::spawn(move || {
        let res = api::init(private);
        let _ = slint::invoke_from_event_loop(move || {
            let st = ui().global::<AppState>();
            match res {
                Ok(()) => {
                    st.set_ready(true);
                    videos::start();
                    anime::start();
                    settings::start();
                    news::start();
                    films::start();
                    read::start();
                    podcasts::start();
                    mail::start();
                    ui().invoke_take_keys();
                    update::start();
                }
                Err(e) => st.set_start_error(e.into()),
            }
        });
    });
}

/// The day and the hour, for the headings.
fn tell_the_time() {
    let st = ui().global::<AppState>();
    st.set_weekday(fmt::weekday().into());
    st.set_date_line(fmt::day_month().into());
    st.set_part_of_day(fmt::part_of_day().into());
}

fn main() -> anyhow::Result<()> {
    // Release staging checks the actual executable without a window, real
    // profile, media downloads, updater or background tasks.
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--check-backend")) {
        let dir = std::path::PathBuf::from(args.next().ok_or_else(|| anyhow::anyhow!("Expected an empty test directory."))?);
        anyhow::ensure!(dir.read_dir()?.next().is_none(), "Expected an empty test directory.");
        let backend = tubcal_backend::Backend::open(&dir, Default::default(), true).map_err(anyhow::Error::msg)?;
        for request in ["/settings", "/saved", "/subscriptions", "/progress", "/oauth/status", "/data"] {
            backend.get(request).map_err(anyhow::Error::msg)?;
        }
        return Ok(());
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
    let window: &'static AppWindow = Box::leak(Box::new(AppWindow::new()?));
    UI.with(|u| u.set(Some(window)));
    #[cfg(windows)]
    win::fonts(window);
    #[cfg(target_os = "macos")]
    mac::fonts(window);

    let theme = window.global::<Theme>();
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
        anime::minute();
        films::minute();
        read::minute();
        podcasts::minute();
        mail::minute();
    });

    toast::init();
    nav::init();
    videos::init();
    anime::init();
    player::init(window);
    settings::init();
    saved::init();
    news::init();
    films::init();
    read::init();
    podcasts::init();
    mail::init();

    let act = window.global::<Act>();
    act.on_play(|id| match store::item(&id) {
        Some(item) => player::play(item, None),
        None => {
            if let Some(v) = id.strip_prefix("yt:") {
                player::open_video(v, None);
            }
        }
    });
    act.on_queue(|id| {
        if let Some(item) = store::item(&id) {
            player::enqueue(item);
        }
    });
    act.on_toggle_save(|id| actions::toggle_save(&id));
    act.on_open_channel(|id| {
        if id.is_empty() {
            return;
        }
        if player::is_active() {
            player::minimize();
        }
        nav::go(&format!("channel:{id}"));
    });
    act.on_open_playlist(|id| nav::go(&format!("playlist:{id}")));
    act.on_copy(|t| {
        actions::copy(&t);
        toast::say("Copied");
    });
    act.on_open_web(|u| actions::open_web(&u));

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
    player::shutdown();
    podcasts::shutdown();
    update::on_exit();
    Ok(())
}

//! Tubcal for the desktop: the videos and the anime of Tubcal in a window of
//! their own. It's a client of the local Tubcal server, like the web pages and
//! the terminal interface; it plays with an mpv drawn inside the window.

slint::include_modules!();

mod actions;
mod anime;
mod api;
#[cfg(debug_assertions)]
mod devtools;
mod fmt;
mod images;
mod keys;
mod local;
mod nav;
mod player;
mod pool;
mod rich;
mod server;
mod store;
mod toast;
mod videos;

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

fn start_server() {
    let st = ui().global::<AppState>();
    st.set_start_error("".into());
    st.set_starting_note("Starting Tubcal…".into());
    std::thread::spawn(|| {
        let note = |n: &str| {
            let n = n.to_string();
            let _ = slint::invoke_from_event_loop(move || ui().global::<AppState>().set_starting_note(n.into()));
        };
        let res = server::ensure(&note);
        let _ = slint::invoke_from_event_loop(move || {
            let st = ui().global::<AppState>();
            match res {
                Ok(()) => {
                    st.set_ready(true);
                    videos::start();
                    anime::start();
                    ui().invoke_take_keys();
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
    api::init(server::port());
    let window: &'static AppWindow = Box::leak(Box::new(AppWindow::new()?));
    UI.with(|u| u.set(Some(window)));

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
    });

    toast::init();
    nav::init();
    videos::init();
    anime::init();
    player::init(window);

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
    st.on_retry_start(start_server);
    st.on_theme_cycle(keys::cycle_theme);
    window.on_key(|t, c, s, a| keys::handle(&t, c, s, a));

    images::prune_disk();
    #[cfg(debug_assertions)]
    devtools::start();
    start_server();
    window.run()?;
    player::shutdown();
    server::stop();
    Ok(())
}
